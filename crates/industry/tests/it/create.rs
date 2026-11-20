//! `industry factory create` on incus, against a fake runner: which
//! commands it runs, what it skips on a second run and where it stops.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::common;

use decision::Priority;
use industry::backend::Output;
use industry::create::{
    Boot, From, Ids, InstancePush, LEVEL_TOOLS, Machine, RELEASE_DIR, RELEASE_KEY, Runner, SHARED,
    Setup, Sources, Step, boot_state, check_step, create, endpoint, factory_tokens, factory_trees,
    forget_steps, gateway_models, install_steps, instance_env, instance_on_machine,
    instance_push_steps, keep_steps, machine_extra_steps, machine_steps, memory_bytes,
    merge_tokens, providers, refused_tokens, release_files, release_steps, restore_steps,
    run_steps, slice_check, tokens, upgrade_files, with_mcp,
};

const TOKEN: &str = "ghp_not_a_real_token_0123456789";
/// What tehas requires of an instance, as a factory's instance.env sets it.
const ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
/// What an instance.env named for the factory's own app, before the industry
/// had one app of its own.
const OLD_APP_ENV: &str = "TEHAS_GITHUB_APP_ID=77\nTEHAS_GITHUB_APP_INSTALLATION=174742089\n\
TEHAS_BOT_LOGIN=tehas-app-bot[bot]\nTEHAS_MILLWRIGHT_LOGIN=acme-millwright[bot]\n";
/// `[github].app_id` of the settings these tests use.
const APP_ID: u64 = 5452597;
/// A key made for these tests alone.
const APP_KEY: &str = include_str!("../../../github-app/tests/fixtures/test-app-key.pem");
const APP_TOKEN: &str = common::MINTED;
/// How industry asks GitHub for a token of the app's installation.
const MINT: &str = "POST /app/installations/174742089/access_tokens";
/// How industry looks up the app's installation on the release repository's owner.
const LOOKUP: &str = "GET /repos/";
/// How industry asks GitHub who the app is.
const APP_LOGIN: &str = "GET /app";
const MODELS: &str = r#"{"providers":{"local":{"api":"openai-completions","baseUrl":"https://models.example/v1","apiKey":"$TEHAS_MODEL_KEY_LOCAL","models":[{"id":"small-model"}]}}}"#;

/// The end of the line that asks the console of the machine's release for
/// its settings rules.
const RULES_ASKED: &str = "/home/tehas/tehas/current/libexec/console settings rules --json";

/// What answers an `input` call from what it was given.
type Responder = fn(&[u8]) -> Output;

/// Answers by the command line's start; anything else exits 0.
#[derive(Default)]
struct Fake {
    answers: RefCell<BTreeMap<String, Output>>,
    /// Answers that change once a command has run: (that command's
    /// start, the answer's start, the answer).
    after: RefCell<Vec<(String, String, Output)>>,
    calls: RefCell<Vec<String>>,
    /// The environment each `run_env` call was given, by its line.
    envs: RefCell<BTreeMap<String, Vec<(String, String)>>>,
    /// What each `input` call was given on stdin, by its line.
    inputs: RefCell<BTreeMap<String, String>>,
    /// Answers to `input` calls made from what they were given: (the line's
    /// end, the answer).
    responders: RefCell<Vec<(String, Responder)>>,
    /// What each single-file push carried, by where it went on the machine.
    pushed: RefCell<BTreeMap<String, String>>,
    /// The machine's files by path, a directory as None: what the pushes
    /// and the factory user's file commands leave there.
    files: RefCell<BTreeMap<String, Option<String>>>,
    github: common::GitHub,
}

impl Fake {
    fn answer_err(&self, starts: &str, status: i32, stderr: &str) {
        self.answers.borrow_mut().insert(
            starts.to_owned(),
            Output {
                status: Some(status),
                stdout: Vec::new(),
                stderr: stderr.to_owned(),
            },
        );
    }

    /// Put a file on the machine, as an earlier create left it.
    fn file(&self, path: &str, text: &str) {
        self.files
            .borrow_mut()
            .insert(path.to_owned(), Some(text.to_owned()));
    }

    /// The machine's files under `dir`, as (path, text).
    fn files_under(&self, dir: &str) -> Vec<(String, String)> {
        let prefix = format!("{dir}/");
        self.files
            .borrow()
            .iter()
            .filter(|(p, _)| p.starts_with(&prefix))
            .filter_map(|(p, t)| t.clone().map(|t| (p.clone(), t)))
            .collect()
    }

    /// The factory user's file commands on the machine, run on `files`.
    fn as_user(&self, cmd: &[String]) -> Option<Output> {
        let mut files = self.files.borrow_mut();
        let under = |files: &BTreeMap<String, Option<String>>, p: &str| -> Vec<String> {
            let prefix = format!("{p}/");
            files
                .keys()
                .filter(|k| k.as_str() == p || k.starts_with(&prefix))
                .cloned()
                .collect()
        };
        let base = |p: &str| p.rsplit('/').next().unwrap().to_owned();
        let done = |status: i32, stdout: String| {
            Some(Output {
                status: Some(status),
                stdout: stdout.into_bytes(),
                stderr: String::new(),
            })
        };
        let rest: Vec<&str> = cmd[1..]
            .iter()
            .map(String::as_str)
            .filter(|a| *a != "--")
            .collect();
        match cmd[0].as_str() {
            "find" => {
                let dir = rest[0];
                let mut seen = std::collections::BTreeSet::new();
                for k in files.keys() {
                    let Some(rel) = k.strip_prefix(&format!("{dir}/")) else {
                        continue;
                    };
                    let parts: Vec<&str> = rel.split('/').collect();
                    for n in 1..=parts.len().min(2) {
                        seen.insert(parts[..n].join("/"));
                    }
                }
                done(0, seen.into_iter().map(|l| format!("{l}\n")).collect())
            }
            "mkdir" => {
                let dir = *rest.last().unwrap();
                if !under(&files, dir).is_empty() {
                    return done(1, String::new());
                }
                files.insert(dir.to_owned(), None);
                done(0, String::new())
            }
            "cp" => {
                let (to, from) = rest[1..].split_last().unwrap();
                for f in from {
                    for k in under(&files, f) {
                        let v = files[&k].clone();
                        let rel = &k[f.len()..];
                        files.insert(format!("{to}{}{rel}", base(f)), v);
                    }
                }
                done(0, String::new())
            }
            "mv" => {
                let to = rest[1];
                for f in &rest[2..] {
                    for k in under(&files, f) {
                        let v = files.remove(&k).unwrap();
                        let rel = &k[f.len()..];
                        files.insert(format!("{to}/{}{rel}", base(f)), v);
                    }
                }
                done(0, String::new())
            }
            "rm" => {
                for f in &rest[1..] {
                    for k in under(&files, f) {
                        files.remove(&k);
                    }
                }
                done(0, String::new())
            }
            "rmdir" => {
                let dir = rest[0];
                if under(&files, dir).len() > 1 {
                    return done(1, String::new());
                }
                files.remove(dir);
                done(0, String::new())
            }
            _ => None,
        }
    }

    fn answer(&self, starts: &str, status: i32, stdout: &str) {
        self.answers.borrow_mut().insert(
            starts.to_owned(),
            Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: String::new(),
            },
        );
    }

    fn answer_after(&self, ran: &str, starts: &str, status: i32, stdout: &str) {
        self.after.borrow_mut().push((
            ran.to_owned(),
            starts.to_owned(),
            Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: String::new(),
            },
        ));
    }

    fn line(program: &str, args: &[String]) -> String {
        format!("{program} {}", args.join(" "))
    }

    fn reply(&self, line: &str, args: &[String]) -> io::Result<Output> {
        // The clone makes the checkout, as git would.
        if line.starts_with("git clone") {
            std::fs::create_dir_all(args.last().unwrap())?;
        }
        // A file pushed is read now: the scratch directory is gone after.
        if line.starts_with("incus file push /") {
            let text = std::fs::read_to_string(&args[2]).unwrap_or_default();
            self.pushed
                .borrow_mut()
                .insert(args[3].clone(), text.clone());
            let path = args[3].strip_prefix("acme-web").unwrap_or(&args[3]);
            self.files.borrow_mut().insert(path.to_owned(), Some(text));
        }
        let now: Vec<(String, Output)> = self
            .after
            .borrow()
            .iter()
            .filter(|(ran, _, _)| line.starts_with(ran.as_str()))
            .map(|(_, starts, out)| (starts.clone(), out.clone()))
            .collect();
        let reply = match self.answered(line) {
            Some(out) => Ok(out),
            None => {
                // The factory user's own commands, as the machine would
                // answer them.
                let user = args.iter().position(|a| a == "runuser");
                match user.and_then(|i| self.as_user(&args[i + 4..])) {
                    Some(out) => Ok(out),
                    None => self.lookup(line),
                }
            }
        };
        for (starts, out) in now {
            self.answers.borrow_mut().insert(starts, out);
        }
        reply
    }

    fn answered(&self, line: &str) -> Option<Output> {
        let answers = self.answers.borrow();
        answers
            .iter()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len())
            .map(|(_, o)| o.clone())
    }

    fn lookup(&self, line: &str) -> io::Result<Output> {
        // The machine is at its size, 4 CPUs and 8 GiB, and its systemd
        // sees it, unless a test answers otherwise.
        let sized = [
            ("ask: incus config get acme-web limits.cpu", "4\n"),
            ("ask: incus config get acme-web limits.memory", "8GiB\n"),
            (
                "ask: incus exec acme-web -- systemctl show tehas.slice",
                "6442450944\n",
            ),
        ];
        // The release prints its settings rules, unless a test answers
        // otherwise.
        if line.ends_with(RULES_ASKED) {
            return Ok(Output {
                status: Some(0),
                stdout: RULES.as_bytes().to_vec(),
                ..Output::default()
            });
        }
        let minted = format!(r#"{{"token":"{APP_TOKEN}","expires_at":"2030-01-01T00:00:00Z"}}"#);
        let stdout = sized
            .iter()
            .find(|(starts, _)| line.starts_with(starts))
            .map(|(_, out)| (*out).to_owned())
            // The app's installation and its token, unless a test answers otherwise.
            .or_else(|| {
                line.starts_with(LOOKUP)
                    .then(|| r#"{"id":174742089}"#.to_owned())
            })
            .or_else(|| line.starts_with(MINT).then_some(minted))
            .or_else(|| {
                (line == APP_LOGIN).then(|| r#"{"slug":"acme-industry","id":5452597}"#.to_owned())
            })
            .map(String::into_bytes)
            .unwrap_or_default();
        Ok(self.answered(line).unwrap_or(Output {
            status: Some(0),
            stdout,
            ..Output::default()
        }))
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl Runner for Fake {
    fn github_api(&self) -> String {
        self.github.url()
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let line = format!("ask: {}", Fake::line(program, args));
        self.calls.borrow_mut().push(line.clone());
        self.reply(&line, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let line = Fake::line(program, args);
        self.calls.borrow_mut().push(line.clone());
        self.reply(&line, args)
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.envs
            .borrow_mut()
            .insert(Fake::line(program, args), env.to_vec());
        self.run(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let line = format!("input: {}", Fake::line(program, args));
        self.calls.borrow_mut().push(line.clone());
        self.inputs
            .borrow_mut()
            .insert(line.clone(), String::from_utf8_lossy(stdin).into_owned());
        let responder = self
            .responders
            .borrow()
            .iter()
            .find(|(end, _)| line.ends_with(end.as_str()))
            .map(|(_, f)| *f);
        match responder {
            Some(f) => Ok(f(stdin)),
            // The release takes every value, unless a test answers
            // otherwise.
            None if line.ends_with(VALID_ASKED) && self.answered(&line).is_none() => {
                Ok(takes_all(stdin))
            }
            None => self.reply(&line, args),
        }
    }
}

const PATH: &str = "PATH=/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

fn machine() -> Machine<'static> {
    Machine {
        name: "acme-web",
        user: "tehas",
        image: "images:ubuntu/26.04",
        cpus: 4,
        memory_gib: 8,
    }
}

/// The bound a question gets, as `create` sets it: the test reads the same
/// number so a change there shows up here. The slack is how much longer the
/// wait may take before the test calls it too long.
const ASK_BOUND: Duration = Duration::from_secs(25);
const ASK_SLOP: Duration = Duration::from_secs(30);
/// The environment of one `ask_env`: a value the command reads, never one of
/// its arguments.
const ANSWER: (&str, &str) = ("ANSWER", "the answer");

/// `String` arguments of a command line.
fn line(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

fn args(step: &Step) -> String {
    step.args.join(" ")
}

#[test]
fn the_container_is_a_nested_system_container_of_the_factorys_size() {
    let steps = machine_steps(&machine());
    assert_eq!(
        args(&steps[0]),
        "launch images:ubuntu/26.04 acme-web -c security.nesting=true \
         -c security.syscalls.intercept.mknod=true -c security.syscalls.intercept.setxattr=true \
         -c limits.cpu=4 -c limits.memory=8GiB --device eth0,security.port_isolation=true"
    );
    assert_eq!(steps[0].unless.as_ref().unwrap().join(" "), "info acme-web");
    assert_eq!(
        args(&steps[3]),
        "exec acme-web -- useradd --create-home --shell /bin/bash tehas"
    );
    assert_eq!(
        steps[3].unless.as_ref().unwrap().join(" "),
        "exec acme-web -- id -u tehas"
    );
    assert_eq!(steps[2].boot_of.as_deref(), Some("acme-web"));
}

#[test]
fn every_machine_is_isolated_from_the_others() {
    let steps = machine_steps(&machine());
    let find = |what: &str| steps.iter().find(|s| s.what == what).unwrap();
    let own = find("give the machine its own network device");
    assert_eq!(
        args(own),
        "config device override acme-web eth0 security.port_isolation=true"
    );
    assert_eq!(
        own.unless.as_ref().unwrap().join(" "),
        "config device get acme-web eth0 security.port_isolation",
        "only a device from the profile is overridden; a second override fails"
    );
    let set = find("isolate it from the other machines");
    assert_eq!(
        args(set),
        "config device set acme-web eth0 security.port_isolation=true"
    );
    assert!(set.unless.is_none(), "applied on every run");
}

fn sources<'a>(files: &'a [String], from: From<'a>) -> Sources<'a> {
    Sources {
        from,
        instance: Path::new("/repo/factories/acme-web"),
        instance_files: files,
        instance_env: Path::new("/tmp/x/instance.env"),
        models: None,
        instance_dir: Path::new("/tmp/x/instance-dir"),
        env: Path::new("/secrets/acme-web.env"),
        app_key: None,
        mcp: false,
    }
}

fn checkout<'a>() -> From<'a> {
    From::Checkout {
        platform: Path::new("/tmp/x/platform"),
        replace: false,
    }
}

/// The machine's container-side instance directory.
fn instance_dir() -> String {
    instance_on_machine("tehas")
}

#[test]
fn the_upgrade_pushes_what_the_install_pushes_and_nothing_else() {
    // Both lists come from settings' FACTORY_FILES, so a fifth factory file
    // reaches the machine on the upgrade as it does on the install: the bug
    // issue 133 was opened for is a factory that built its image on files
    // industry never pushed.
    let d = Dirs::new();
    let dir = d.repo.join("factories/acme-web");
    std::fs::write(dir.join("settings.json"), "{}").unwrap();
    std::fs::write(
        dir.join("sandbox.Dockerfile"),
        "ARG TEHAS_BASE\nFROM $TEHAS_BASE\n",
    )
    .unwrap();
    let f = settings::Factory {
        models: Default::default(),
        name: "acme-web".to_owned(),
        dir: dir.clone(),
        tag: "v0.8.0".to_owned(),
        pool: "main".to_owned(),
        size: "small".to_owned(),
        priority: Priority::Normal,
        wip: None,
        machine: settings::FactoryMachine::default(),
        budget: settings::Budget::default(),
        tickets: None,
        wizard: None,
        obeya: None,
        milestones: None,
        release: None,
        alerts: settings::Alerts::default(),
        repo: "acme/web".to_owned(),
        domain: None,
        remanufacture: settings::Remanufacture::default(),
        patrol_product: false,
        retract_links: None,
        app: None,
    };
    let size = settings::Size {
        cpus: 4,
        memory_gib: 8,
        concurrency: 3,
    };
    let src = upgrade_files(
        &f,
        &size,
        APP_ID,
        None,
        Some(&old_tehas()),
        "TEHAS_X=1\n",
        &[],
    )
    .unwrap();
    let steps = src.push_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
    );
    let what: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        what,
        [
            "push instance.env",
            "push models.json",
            "push settings.json",
            "push sandbox.Dockerfile",
            "push the tokens"
        ],
        "FACTORY_FILES less factory.toml, the four tehas reads, then the tokens"
    );
    // The tokens go to the factory's env, from a file only the owner reads,
    // in the directory the guard owns (issue 972).
    let tokens = steps.last().unwrap();
    assert_eq!(
        tokens.args[3],
        "acme-web/home/tehas/.config/tehas/env",
        "{}",
        tokens.args.join(" ")
    );
    assert_eq!(
        std::fs::read_to_string(&tokens.args[2]).unwrap(),
        "TEHAS_X=1\n"
    );
    assert_eq!(
        std::fs::metadata(&tokens.args[2])
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        tokens.args[4..],
        ["--uid", "1001", "--gid", "1002", "--mode", "0600"]
    );
    // The copy with the size's concurrency, in the directory the guard owns:
    // the steps name it only while `src` is alive. The prefix is the temp
    // directory the code under test writes into, which is what `create` uses
    // (crates/industry/src/create.rs:3008): a host with TMPDIR set elsewhere,
    // as a factory's sandbox has, puts the copy there, and naming `/tmp` here
    // fails on where the file was rather than on what it holds.
    let owned = format!(
        "{}/industry-create-acme-web-",
        std::env::temp_dir().display()
    );
    assert!(
        steps[0].args[2].starts_with(&owned),
        "{}",
        steps[0].args.join(" ")
    );
    let sized = std::fs::read_to_string(&steps[0].args[2]).unwrap();
    assert!(
        sized.ends_with("TEHAS_TICKET_CONCURRENCY=3\n") && sized.starts_with(ENV),
        "the factory's file with the size's line: {sized:?}"
    );
    // An upgrade from a tehas older than v0.27.0 keeps what the machine's
    // old-tag tehas reads while it runs `tehas update`.
    assert!(sized.contains(&format!("{OLD_LINES}{ID_LINES}")), "{sized}");
    // A file the factory does not have is not pushed, and a symlink out of
    // its directory is not followed into the instance.
    std::fs::remove_file(dir.join("settings.json")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", dir.join("settings.json")).unwrap();
    let what: Vec<String> = upgrade_files(
        &f,
        &size,
        APP_ID,
        None,
        Some(&old_tehas()),
        "TEHAS_X=1\n",
        &[],
    )
    .unwrap()
    .push_steps(&machine(), Ids { uid: 1, gid: 1 })
    .iter()
    .map(|s| s.what.clone())
    .collect();
    assert_eq!(
        what,
        [
            "push instance.env",
            "push models.json",
            "push sandbox.Dockerfile",
            "push the tokens"
        ],
        "a symlink is not a file of the factory's"
    );
}

#[test]
fn an_upgrade_refuses_an_instance_env_it_cannot_account_for() {
    // The copy goes to the factory before `tehas update`, which builds its
    // image on it and sources it as shell. Whatever industry did not write
    // there must stop the upgrade rather than reach the machine first.
    let d = Dirs::new();
    let dir = d.repo.join("factories/acme-web");
    let f = settings::Factory {
        models: Default::default(),
        name: "acme-web".to_owned(),
        dir: dir.clone(),
        tag: "v0.8.0".to_owned(),
        pool: "main".to_owned(),
        size: "small".to_owned(),
        priority: Priority::Normal,
        wip: None,
        machine: settings::FactoryMachine::default(),
        budget: settings::Budget::default(),
        tickets: None,
        wizard: None,
        obeya: None,
        milestones: None,
        release: None,
        alerts: settings::Alerts::default(),
        repo: "acme/web".to_owned(),
        domain: None,
        remanufacture: settings::Remanufacture::default(),
        patrol_product: false,
        retract_links: None,
        app: None,
    };
    let size = settings::Size {
        cpus: 4,
        memory_gib: 8,
        concurrency: 3,
    };
    // The one line industry appends is allowed, and is the whole of what it
    // adds.
    upgrade_files(
        &f,
        &size,
        APP_ID,
        None,
        Some(&old_tehas()),
        "TEHAS_X=1\n",
        &[],
    )
    .expect("the plain case");
    // A file that sets the variable itself: the size sets it, so settings
    // would refuse the factory in the end, but the copy reaches the machine
    // first and tehas sources it as shell.
    std::fs::write(
        dir.join("instance.env"),
        format!("{ENV}TEHAS_TICKET_CONCURRENCY=99\n"),
    )
    .unwrap();
    let e = match upgrade_files(
        &f,
        &size,
        APP_ID,
        None,
        Some(&old_tehas()),
        "TEHAS_X=1\n",
        &[],
    ) {
        Ok(_) => panic!("a file that sets the size's own variable is refused"),
        Err(e) => e,
    };
    assert!(
        e.contains("TEHAS_TICKET_CONCURRENCY") && e.contains("take it out"),
        "named as the size's variable: {e}"
    );
    // The copy itself is checked too, from the file that would be pushed:
    // whatever the reader, the last line of the copy must be the size's.
    let sized = instance_env(&format!("{ENV}TEHAS_TICKET_CONCURRENCY=99\n"), 3, "v0.30.0").unwrap();
    assert!(
        sized.ends_with("TEHAS_TICKET_CONCURRENCY=3\n"),
        "the last line wins for the shell: {sized:?}"
    );
}

#[test]
fn the_push_targets_the_instance_with_the_sized_copy_of_instance_env() {
    let files: Vec<String> = ["instance.env", "models.json", "settings.json"]
        .iter()
        .map(|f| (*f).to_owned())
        .collect();
    let steps = instance_push_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &InstancePush {
            dir: Path::new("/repo/factories/acme-web"),
            files: &files,
            instance_env: Path::new("/tmp/x/instance.env"),
            models: None,
        },
    );
    let what: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        what,
        [
            "push instance.env",
            "push models.json",
            "push settings.json"
        ]
    );
    let instance = instance_dir();
    for (step, file) in steps.iter().zip(files.iter()) {
        assert_eq!(step.program, "incus");
        let at = step.args.iter().position(|a| a == "push").unwrap();
        assert!(
            step.args[at + 2] == format!("acme-web{instance}/{file}"),
            "the instance directory tehas reads: {}",
            step.args.join(" ")
        );
        assert!(
            step.args[at + 3..] == ["--uid", "1001", "--gid", "1002", "--mode", "0600"],
            "the factory's own user and mode: {}",
            step.args.join(" ")
        );
    }
    // The pushed source of each: the sized copy for instance.env, the
    // factory's own file for the rest.
    assert_eq!(
        steps[0].args[2], "/tmp/x/instance.env",
        "the copy with the size's concurrency, not the repository's"
    );
    assert_eq!(steps[1].args[2], "/repo/factories/acme-web/models.json");
    assert_eq!(steps[2].args[2], "/repo/factories/acme-web/settings.json");
}

#[test]
fn a_name_that_is_not_an_instance_file_is_never_pushed() {
    // The names reach an `incus file push` destination, so an absolute path
    // or a `../` would write outside the instance. The function keeps its
    // own list, whatever a caller passes.
    let files: Vec<String> = [
        "instance.env",
        "env",
        "instance-dir",
        "../../secrets/a.env",
        "/home/tehas/.config/tehas/env",
        "--target=other",
        "millwright.env",
        "factory.toml",
    ]
    .iter()
    .map(|f| (*f).to_owned())
    .collect();
    let steps = instance_push_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &InstancePush {
            dir: Path::new("/repo/factories/acme-web"),
            files: &files,
            instance_env: Path::new("/tmp/x/instance.env"),
            models: None,
        },
    );
    let what: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        what,
        ["push instance.env"],
        "only the names the instance reads: {}",
        steps
            .iter()
            .map(|s| s.args.join(" "))
            .collect::<Vec<_>>()
            .join(" | ")
    );
}

fn setup() -> Setup {
    Setup {
        instance: settings::Instance {
            repo: "acme/web".to_owned(),
            control: "1".to_owned(),
            labellers: vec!["alice".to_owned(), "bob".to_owned()],
            provider: "local".to_owned(),
            model: "small-model".to_owned(),
        },
        endpoint: "https://models.example/v1".to_owned(),
        app_key: None,
        app_id: None,
        labelers_option: "--labellers",
    }
}

#[test]
fn the_install_puts_files_in_place_then_runs_tehas_own_commands() {
    let files = ["instance.env".to_owned(), "models.json".to_owned()];
    let steps = install_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &sources(&files, checkout()),
    );
    let lines: Vec<String> = steps.iter().map(args).collect();
    let find = |what: &str| {
        lines[steps
            .iter()
            .position(|s| s.what == what)
            .unwrap_or_else(|| panic!("{what}"))]
        .clone()
    };

    assert_eq!(
        find("push the tokens"),
        "file push /secrets/acme-web.env acme-web/home/tehas/.config/tehas/env \
         --uid 1001 --gid 1002 --mode 0600"
    );
    assert_eq!(
        find("push instance.env"),
        "file push /tmp/x/instance.env \
         acme-web/home/tehas/.config/tehas/instance/instance.env --uid 1001 --gid 1002 --mode 0600",
        "the copy with the size's concurrency, not the repository's"
    );
    assert_eq!(
        find("push models.json"),
        "file push /repo/factories/acme-web/models.json \
         acme-web/home/tehas/.config/tehas/instance/models.json --uid 1001 --gid 1002 --mode 0600"
    );
    assert_eq!(
        find("point tehas at the instance"),
        "file push /tmp/x/instance-dir acme-web/home/tehas/.config/tehas/instance-dir \
         --uid 1001 --gid 1002 --mode 0600"
    );
    assert_eq!(
        find("push the platform checkout"),
        "file push --recursive /tmp/x/platform acme-web/home/tehas/tehas/"
    );
    assert_eq!(
        find("bootstrap.sh root"),
        "exec acme-web --cwd /home/tehas/tehas/platform -- ./bootstrap.sh root tehas"
    );
    assert_eq!(
        find("install.sh --check"),
        format!(
            "exec acme-web --cwd /home/tehas/tehas/platform \
             --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
             -- runuser -u tehas -- ./install.sh --check"
        )
    );
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    let tail = &order[order.len() - 8..];
    assert_eq!(
        tail,
        [
            "bootstrap.sh user",
            "bootstrap.sh check",
            "install.sh",
            "enable the cleaner's timer",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            "install.sh --check",
            "restart a running MCP server on the new env"
        ],
        "tehas's order"
    );
    assert!(order.iter().all(|w| !w.contains("factory.toml")));
}

#[test]
fn from_a_release_the_install_puts_files_in_place_then_runs_tehas_setup() {
    let files = ["instance.env".to_owned(), "models.json".to_owned()];
    let setup = setup();
    let steps = install_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &sources(&files, From::Release { setup: &setup }),
    );
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        order,
        [
            "make ~/.config/tehas",
            "push instance.env",
            "push models.json",
            "point tehas at the instance",
            "push the tokens",
            "tehas setup",
            "enable the cleaner's timer",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            LEVEL_TOOLS,
            "install.sh --check",
            "restart a running MCP server on the new env",
        ],
        "no checkout; bootstrap.sh user only when the check does not pass"
    );
    let setup_step = steps.iter().find(|s| s.what == "tehas setup").unwrap();
    assert_eq!(
        args(setup_step),
        format!(
            "exec acme-web --cwd /home/tehas --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
             -- runuser -u tehas -- /home/tehas/tehas/current/bin/tehas setup \
             --repo acme/web --labellers alice bob --control-issue 1 \
             --provider local --model small-model --endpoint https://models.example/v1"
        ),
        "the release's own command, as a person would run it, with the token already in ~/.config/tehas/env"
    );
    assert_eq!(
        args(&steps[steps.len() - 2]),
        format!(
            "exec acme-web --cwd /home/tehas/tehas/current --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
             -- runuser -u tehas -- ./install.sh --check"
        )
    );
}

#[test]
fn the_installer_is_checked_against_the_pinned_key() {
    let step = check_step(
        Path::new("/tmp/x/tehas-release"),
        Path::new("/tmp/x/minisign.pub"),
    );
    assert_eq!(step.program, "minisign");
    assert_eq!(
        args(&step),
        "-q -V -p /tmp/x/minisign.pub -m /tmp/x/tehas-release/install \
         -x /tmp/x/tehas-release/install.minisig"
    );
    assert!(step.env.is_empty());
}

/// The key comes from the pull step, so a pull that brings another key fails
/// here: a new signing key is a person's decision, never a side effect of
/// moving the pinned tag.
#[test]
fn the_release_key_from_the_pull_step_is_pinned() {
    assert_eq!(
        RELEASE_KEY,
        "untrusted comment: minisign public key FE1F47199BDF1A8A\n\
         RWSKGt+bGUcf/pFFK6N3AH4IsoKXMavxd+h5Es5pIZiM9H87h949SG12\n",
        "tehas's release key"
    );
}

#[test]
fn the_release_is_pushed_in_and_its_installer_run_as_root() {
    let steps = release_steps(&machine(), Path::new("/tmp/x/tehas-release"), "v0.10.0");
    let lines: Vec<String> = steps.iter().map(args).collect();
    assert_eq!(
        lines,
        [
            format!("exec acme-web -- rm -rf -- {RELEASE_DIR}"),
            "exec acme-web -- apt-get update -q".to_owned(),
            "file push --recursive /tmp/x/tehas-release acme-web/var/tmp/".to_owned(),
            format!(
                "exec acme-web -- sh {RELEASE_DIR}/install --version v0.10.0 --from {RELEASE_DIR} tehas"
            ),
        ]
    );
    assert_eq!(RELEASE_DIR, "/var/tmp/tehas-release");
}

#[test]
fn steps_already_done_are_skipped_and_the_first_failure_stops() {
    let fake = Fake::default();
    fake.answer("ask: incus info acme-web", 0, "");
    fake.answer("ask: incus exec acme-web -- id -u", 1, "");
    fake.answer("incus exec acme-web -- useradd", 9, "");
    let mut said = Vec::new();
    let e = run_steps(&fake, &machine_steps(&machine()), &mut |l: &str| {
        said.push(l.to_owned());
    })
    .unwrap_err();
    assert_eq!(e, "make the factory user: exit 9");
    assert_eq!(said[0], "make the container: already done");
    assert!(!fake.calls().iter().any(|c| c.starts_with("incus launch")));
}

// --- The whole create -------------------------------------------------------

struct Dirs {
    // Held so the directory lives as long as the paths in it.
    _root: testing::TestDir,
    repo: PathBuf,
    secrets: PathBuf,
}

/// A factory's own tokens file: industry's key is all it holds.
fn own_layer() -> String {
    format!("INDUSTRY_GITHUB_APP_KEY={}\n", b64(APP_KEY))
}

impl Dirs {
    fn new() -> Dirs {
        let root = testing::TestDir::new("industry-create-test");
        let repo = root.join("repo");
        let secrets = root.join("secrets");
        let dir = repo.join("factories/acme-web");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        std::fs::write(dir.join("factory.toml"), "").unwrap();
        std::fs::write(dir.join("instance.env"), ENV).unwrap();
        std::fs::write(dir.join("models.json"), MODELS).unwrap();
        let env = secrets.join("acme-web.env");
        // A secret the command reads, never runs: the 0600 is the rule being
        // checked, so it is set here rather than staged by `write_exe`.
        std::fs::write(&env, own_layer()).unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
        Dirs {
            _root: root,
            repo,
            secrets,
        }
    }

    fn settings(&self) -> settings::Settings {
        self.with(settings::Source::Checkout {
            platform: "git@github.com:janit/tehas.git".to_owned(),
        })
    }

    fn release(&self) -> settings::Settings {
        self.with(settings::Source::Release {
            repo: "tehas-app/tehas".to_owned(),
        })
    }

    fn with(&self, source: settings::Source) -> settings::Settings {
        settings::Settings {
            models: Default::default(),
            refused: Default::default(),
            backend: settings::Backend::Incus {
                user: "tehas".to_owned(),
                image: settings::IMAGE_DEFAULT.to_owned(),
                source,
            },
            pools: BTreeMap::from([(
                "main".to_owned(),
                settings::Pool {
                    ceiling: 2,
                    max_wait: 86_400,
                    stuck_after: settings::STUCK_AFTER_DEFAULT,
                    budget: settings::Budget::default(),
                },
            )]),
            sizes: BTreeMap::from([(
                "small".to_owned(),
                settings::Size {
                    cpus: 4,
                    memory_gib: 8,
                    concurrency: 1,
                },
            )]),
            factories: BTreeMap::from([(
                "acme-web".to_owned(),
                settings::Factory {
                    models: Default::default(),
                    name: "acme-web".to_owned(),
                    dir: self.repo.join("factories/acme-web"),
                    tag: "v0.27.0".to_owned(),
                    pool: "main".to_owned(),
                    size: "small".to_owned(),
                    priority: Priority::Normal,
                    wip: None,
                    machine: settings::FactoryMachine::default(),
                    budget: settings::Budget::default(),
                    tickets: None,
                    wizard: None,
                    obeya: None,
                    milestones: None,
                    release: None,
                    alerts: settings::Alerts::default(),
                    repo: "acme/web".to_owned(),
                    domain: None,
                    remanufacture: settings::Remanufacture::default(),
                    patrol_product: false,
                    retract_links: None,
                    app: None,
                },
            )]),
            gateway: None,
            millwright: None,
            workshop: None,
            notes: Vec::new(),
            obsolete: Vec::new(),
            github: Some(settings::Github { app_id: APP_ID }),
            concierge: None,
            wizard: None,
            obeya: None,
            mcp: None,
            archive: None,
            warehouse: None,
            fleet: None,
            disk: Default::default(),
            developers: Default::default(),
            skills: Default::default(),
            apps: Default::default(),
            patrol: None,
            engineer: None,
        }
    }
}

fn fresh_machine() -> Fake {
    let fake = Fake::default();
    // Nothing exists yet.
    fake.answer("ask: incus info", 1, "");
    fake.answer("ask: incus exec acme-web -- true", 1, "");
    fake.answer("ask: incus exec acme-web -- id -u", 1, "");
    fake.answer("ask: incus exec acme-web -- test", 1, "");
    // useradd makes the user.
    for flag in ["-u", "-g"] {
        fake.answer_after(
            "incus exec acme-web -- useradd",
            &format!("ask: incus exec acme-web -- id {flag} tehas"),
            0,
            "1001\n",
        );
    }
    fake
}

#[test]
fn a_fresh_factory_is_cloned_made_and_installed() {
    let d = Dirs::new();
    let fake = fresh_machine();
    let mut ran = Vec::new();
    create(
        &fake,
        &d.settings(),
        &d.repo,
        &d.secrets,
        "acme-web",
        &mut |l: &str| ran.push(l.to_owned()),
    )
    .unwrap();
    let calls = fake.calls();
    assert!(
        calls[0]
            .starts_with("git clone --quiet --branch v0.27.0 -- git@github.com:janit/tehas.git "),
        "{}",
        calls[0]
    );
    let last = calls.iter().rev().nth(1).unwrap();
    assert!(
        last.ends_with("runuser -u tehas -- ./install.sh --check"),
        "{last}"
    );
    assert!(calls.iter().any(|c| c.starts_with("incus launch")));
    assert!(
        !calls.iter().any(|c| c.contains("factory.toml")),
        "industry's own file stays here"
    );
    assert!(
        !calls.iter().any(|c| c.contains(TOKEN)),
        "the token is pushed as a file, never on a command line"
    );
    assert_eq!(ran[ran.len() - 2], "install.sh --check");
}

#[test]
fn a_failing_install_check_fails_the_create() {
    let d = Dirs::new();
    let fake = fresh_machine();
    let check = format!(
        "incus exec acme-web --cwd /home/tehas/tehas/platform --env \
         XDG_RUNTIME_DIR=/run/user/1001 --env \
         DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} -- runuser -u tehas -- \
         ./install.sh --check"
    );
    fake.answer(&check, 1, "");
    let e = create(
        &fake,
        &d.settings(),
        &d.repo,
        &d.secrets,
        "acme-web",
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert_eq!(e, "install.sh --check: exit 1");
}

#[test]
fn a_failed_clone_touches_no_machine() {
    let d = Dirs::new();
    let fake = Fake::default();
    fake.answer("git clone", 128, "");
    let e = create(
        &fake,
        &d.settings(),
        &d.repo,
        &d.secrets,
        "acme-web",
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert_eq!(e, "clone the platform: exit 128");
    assert_eq!(fake.calls().len(), 1);
}

#[test]
fn an_unknown_factory_touches_nothing() {
    let d = Dirs::new();
    let fake = Fake::default();
    let e = create(
        &fake,
        &d.settings(),
        &d.repo,
        &d.secrets,
        "nope",
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(e.starts_with("no factory nope"), "{e}");
    assert!(fake.calls().is_empty());
}

// --- The tokens file --------------------------------------------------------

#[test]
fn shared_tokens_with_the_factorys_own_over_them() {
    assert_eq!(
        merge_tokens(
            "# every factory\nGH_TOKEN=shared\nexport TEHAS_MODEL_KEY_MAIN=m\n",
            "GH_TOKEN=own"
        ),
        "# every factory\nexport TEHAS_MODEL_KEY_MAIN=m\nGH_TOKEN=own\n"
    );
    assert_eq!(merge_tokens("A=1\n", ""), "A=1\n");
    assert_eq!(merge_tokens("", "B=2\n"), "B=2\n");
}

#[test]
fn the_tokens_come_from_the_shared_file_the_factorys_or_both() {
    let d = Dirs::new();
    assert_eq!(
        tokens(&d.secrets, &d.repo, "acme-web").unwrap(),
        own_layer(),
        "the factory's own alone"
    );
    let shared = d.secrets.join(SHARED);
    std::fs::write(
        &shared,
        "INDUSTRY_GITHUB_APP_KEY=shared\nTEHAS_MODEL_KEY_MAIN=m\n",
    )
    .unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        tokens(&d.secrets, &d.repo, "acme-web").unwrap(),
        format!("TEHAS_MODEL_KEY_MAIN=m\n{}", own_layer()),
        "the factory's own over the shared"
    );
    assert_eq!(
        tokens(&d.secrets, &d.repo, "other").unwrap(),
        "INDUSTRY_GITHUB_APP_KEY=shared\nTEHAS_MODEL_KEY_MAIN=m\n",
        "the shared alone"
    );
}

#[test]
fn the_tokens_files_are_private_and_outside_the_repository() {
    // None of these files are `write_exe` material: the command reads them and
    // never runs what it wrote, so no fork can hold one open, and the modes
    // below are the thing the assertions read back.
    let d = Dirs::new();
    let e = tokens(&d.secrets, &d.repo, "other").unwrap_err();
    assert!(e.contains("industry.env") && e.contains("other.env"), "{e}");

    let env = d.secrets.join("acme-web.env");
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o640)).unwrap();
    let e = tokens(&d.secrets, &d.repo, "acme-web").unwrap_err();
    assert!(e.contains("chmod 600"), "{e}");
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();

    let shared = d.secrets.join(SHARED);
    std::fs::write(&shared, "").unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o644)).unwrap();
    let e = tokens(&d.secrets, &d.repo, "acme-web").unwrap_err();
    assert!(
        e.contains("industry.env") && e.contains("chmod 600"),
        "a bad shared file counts too: {e}"
    );
    std::fs::remove_file(&shared).unwrap();

    let inside = d.repo.join("secrets");
    std::fs::create_dir_all(&inside).unwrap();
    let env = inside.join("acme-web.env");
    std::fs::write(&env, "").unwrap();
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
    let e = tokens(&inside, &d.repo, "acme-web").unwrap_err();
    assert!(e.contains("inside the repository"), "{e}");

    let fake = Fake::default();
    let e = create(
        &fake,
        &d.settings(),
        &d.repo,
        &inside,
        "acme-web",
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(e.contains("inside the repository"), "{e}");
    assert!(fake.calls().is_empty(), "checked before the clone");
}

/// The factory's `instance.env` with the size's concurrency appended: what
/// the instance gets, and what the upgrade pushes before `tehas update`.
#[test]
fn instance_env_gets_the_size_concurrency_last() {
    assert_eq!(
        instance_env("TEHAS_REPO=acme/web", 3, "v0.30.0").unwrap(),
        "TEHAS_REPO=acme/web\n# Set by industry from the factory's size.\n\
         TEHAS_TICKET_CONCURRENCY=3\n"
    );
    assert_eq!(
        instance_env("", 1, "v1.0.0-beta.1").unwrap(),
        "# Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n"
    );
}

/// tehas v0.31.0 renamed the setting and refuses the old name with exit 78;
/// v0.30.x ignores the new one. So the tag picks it, a prerelease as its
/// release, and a tag that places no release stops before any machine.
#[test]
fn the_size_setting_is_named_for_the_factorys_tehas() {
    use industry::create::cycles_setting;
    for tag in ["v0.29.0", "v0.30.0", "v0.30.6", "v0.30.99-rc.1"] {
        assert_eq!(cycles_setting(tag), Ok("TEHAS_TICKET_CONCURRENCY"), "{tag}");
    }
    for tag in [
        "v0.31.0",
        "v0.31.0-rc.1",
        "v0.32.0",
        "v1.0.0-beta.1",
        "v1.0.0-rc.2",
        "v1.0.0",
        "v2.3.4",
    ] {
        assert_eq!(cycles_setting(tag), Ok("TEHAS_MAX_CYCLES"), "{tag}");
    }
    for tag in ["main", "0.31.0", "v1.0", ""] {
        let e = cycles_setting(tag).unwrap_err();
        assert!(e.contains("no release tag"), "{tag}: {e}");
        assert!(instance_env("", 1, tag).is_err(), "{tag}");
    }
}

/// tehas v0.31.0 renamed `tehas setup --labellers` to `--labelers` with the
/// setting, and answers the old spelling with exit 64; v0.30.x does not know
/// the new one. So the tag picks it, as it picks the size's setting.
#[test]
fn the_labelers_option_is_spelled_for_the_factorys_tehas() {
    use industry::create::labelers_option;
    for tag in ["v0.29.0", "v0.30.6", "v0.30.99-rc.1"] {
        assert_eq!(labelers_option(tag), Ok("--labellers"), "{tag}");
    }
    for tag in [
        "v0.31.0",
        "v0.31.0-rc.1",
        "v0.32.0",
        "v1.0.0-beta.4",
        "v1.0.0",
    ] {
        assert_eq!(labelers_option(tag), Ok("--labelers"), "{tag}");
    }
    for tag in ["main", "v1.0", ""] {
        assert!(
            labelers_option(tag).unwrap_err().contains("no release tag"),
            "{tag}"
        );
    }
    let mut s = setup();
    s.labelers_option = "--labelers";
    assert_eq!(&s.args()[3..5], ["--labelers", "alice bob"]);
}

#[test]
fn a_second_run_keeps_the_machine_and_applies_the_rest_again() {
    let d = Dirs::new();
    let fake = Fake::default();
    // Everything is there: each check exits 0.
    fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
    fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
    create(
        &fake,
        &d.settings(),
        &d.repo,
        &d.secrets,
        "acme-web",
        &mut |_: &str| {},
    )
    .unwrap();
    let calls = fake.calls();
    let ran = |start: &str| calls.iter().any(|c| c.starts_with(start));
    assert!(!ran("incus launch") && !ran("incus start"));
    assert!(!ran("incus exec acme-web -- useradd"));
    assert!(!ran("incus file push --recursive"), "the checkout is kept");
    let pushed = calls
        .iter()
        .find(|c| c.contains("instance/instance.env"))
        .unwrap();
    assert!(
        !pushed.contains("factories/acme-web/instance.env"),
        "the copy with the size's concurrency: {pushed}"
    );
    assert!(calls.iter().any(|c| c.contains(".config/tehas/env --uid")));
    assert!(
        calls
            .iter()
            .rev()
            .nth(1)
            .unwrap()
            .ends_with("./install.sh --check")
    );
}

#[test]
fn create_again_keeps_adopted_state() {
    let d = Dirs::new();
    let fake = Fake::default();
    fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
    fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
    for settings in [d.settings(), d.release()] {
        create(
            &fake,
            &settings,
            &d.repo,
            &d.secrets,
            "acme-web",
            &mut |_: &str| {},
        )
        .unwrap();
    }
    for call in fake.calls() {
        // The settings check names the work repository to the console
        // (#1035); naming it does not touch it.
        let call: String = call
            .split(' ')
            .filter(|w| !w.starts_with("TEHAS_WORK_REPO="))
            .collect::<Vec<_>>()
            .join(" ");
        for kept in ["tehas/state", "tehas/repos"] {
            assert!(!call.contains(kept), "{kept} is adopted state: {call}");
        }
    }
}

#[test]
fn create_puts_what_the_machine_table_names_on_the_machine_from_either_source() {
    let d = Dirs::new();
    let with_extra = |mut s: settings::Settings| {
        s.factories.get_mut("acme-web").unwrap().machine = settings::FactoryMachine {
            packages: vec!["sqlite3".into()],
            ssh_keys: vec!["ssh-ed25519 AAAA millwright".into()],
        };
        s
    };
    for settings in [with_extra(d.settings()), with_extra(d.release())] {
        let fake = Fake::default();
        fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
        fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
        fake.answer("ask: incus exec acme-web -- dpkg -s", 1, "");
        create(
            &fake,
            &settings,
            &d.repo,
            &d.secrets,
            "acme-web",
            &mut |_: &str| {},
        )
        .unwrap();
        let calls = fake.calls();
        let at = |text: &str| {
            calls
                .iter()
                .position(|c| c.contains(text))
                .unwrap_or_else(|| panic!("{text} in {calls:#?}"))
        };
        assert!(
            at("apt-get install -y -q -- sqlite3 openssh-server") < at("systemctl restart ssh")
        );
        assert!(at("systemctl restart ssh") < at("install.sh --check"));
    }
}

// --- Through the model gateway ----------------------------------------------

const GATEWAY_KEY: &str = "gk-0123456789abcdef0123456789abcdef";

#[test]
fn a_factory_never_gets_industrys_own_tokens() {
    let tokens = format!(
        "GH_TOKEN=gh\nINDUSTRY_MODEL_TOKEN_MAIN=real\nINDUSTRY_GATEWAY_KEY_ACME_WEB={GATEWAY_KEY}\n\
         INDUSTRY_GATEWAY_KEY_OTHER={GATEWAY_KEY}x\nTEHAS_MODEL_KEY_MAIN=direct\n"
    );
    let via = ["fleet".to_owned(), "example-1".to_owned()];
    assert_eq!(
        factory_tokens(&tokens, "acme-web", Some(&via)).unwrap(),
        format!(
            "GH_TOKEN=gh\nTEHAS_MODEL_KEY_FLEET={GATEWAY_KEY}\nTEHAS_MODEL_KEY_EXAMPLE_1={GATEWAY_KEY}\n"
        ),
        "through the gateway: its own key under each provider's name, as tehas reads a provider's key; no model token, no other factory's key"
    );
    assert_eq!(
        factory_tokens(&tokens, "acme-web", None).unwrap(),
        "GH_TOKEN=gh\nTEHAS_MODEL_KEY_MAIN=direct\n",
        "with its own models: its model tokens, still nothing of industry's"
    );
}

/// A line the secrets file's grammar does not take is refused, never kept as
/// written: the filter cannot keep a line it cannot name off a factory
/// (#1106). The refusal says the line, never the value.
#[test]
fn a_malformed_tokens_line_stops_the_tokens_rather_than_reach_a_factory() {
    const REAL: &str = "sk-real-model-token-0123456789";
    let via = ["fleet".to_owned()];
    for line in [
        format!("INDUSTRY_MCP_KEY_ACME WEB={REAL}"),
        format!("INDUSTRY-GATEWAY-KEY-ACME-WEB={REAL}"),
        format!("INDUSTRY_MODEL_TOKEN_MAIN ={REAL}"),
        format!("TEHAS_MODEL_KEY_OPEN AI={REAL}"),
        format!("INDUSTRY_MODEL_TOKEN_MAIN={REAL} trailing"),
        format!("INDUSTRY_MODEL_TOKEN_MAIN=\"$X{REAL}\""),
        REAL.to_owned(),
    ] {
        let tokens = format!("GH_TOKEN=gh\nINDUSTRY_GATEWAY_KEY_ACME_WEB={GATEWAY_KEY}\n{line}\n");
        for gateway in [None, Some(&via[..])] {
            let e = factory_tokens(&tokens, "acme-web", gateway).unwrap_err();
            assert!(e.contains("line 3: "), "{line:?}: {e}");
            assert!(!e.contains(REAL), "the value is never said: {e}");
        }
    }
    // The tab after export is the shell's too: the line is named, and so
    // dropped (#1084).
    let tokens = format!("GH_TOKEN=gh\nexport\tINDUSTRY_MODEL_TOKEN_MAIN={REAL}\n");
    assert_eq!(
        factory_tokens(&tokens, "acme-web", None).unwrap(),
        "GH_TOKEN=gh\n"
    );
}

/// A name that holds `INDUSTRY_` in another spelling is industry's own all
/// the same, and stays home.
#[test]
fn a_misspelt_industry_name_is_kept_back_from_a_factory() {
    let tokens = "GH_TOKEN=gh\nexportINDUSTRY_MODEL_TOKEN_MAIN=glued\n\
                  industry_gateway_key_acme_web=lower\nX_INDUSTRY_Y=inside\n";
    let out = factory_tokens(tokens, "acme-web", None).unwrap();
    assert_eq!(out, "GH_TOKEN=gh\n");
}

/// A factory under a name of industry's own, or one whose key is another
/// caller's, is given nothing: the name it would look its key up by is that
/// caller's (#1169).
#[test]
fn a_factory_with_a_reserved_name_gets_no_tokens() {
    let tokens = format!(
        "GH_TOKEN=gh\nINDUSTRY_GATEWAY_KEY_MILLWRIGHT={GATEWAY_KEY}\n\
         INDUSTRY_GATEWAY_KEY_MCP_CALLER={GATEWAY_KEY}\nINDUSTRY_GATEWAY_KEY_CONCIERGE={GATEWAY_KEY}\n"
    );
    let via = ["fleet".to_owned()];
    for name in ["millwright", "mcp-caller", "concierge", "engineer"] {
        let e = factory_tokens(&tokens, name, Some(&via)).unwrap_err();
        assert!(e.contains(&format!("factories/{name}: ")), "{e}");
        assert!(!e.contains(GATEWAY_KEY), "{e}");
    }
    for name in ["MILLWRIGHT", "mcp_caller", "Acme-Web"] {
        let e = factory_tokens(&tokens, name, Some(&via)).unwrap_err();
        assert!(e.contains("not a project name"), "{name}: {e}");
    }
}

/// Each tokens file is read through the grammar, and every refused line of
/// both is listed with its file, so `create` exits 78 having said them all.
#[test]
fn the_tokens_files_are_read_through_the_grammar() {
    let d = Dirs::new();
    let shared = d.secrets.join(SHARED);
    std::fs::write(&shared, "GH_TOKEN=x\nA =1\nB=two words\n").unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    let e = tokens(&d.secrets, &d.repo, "acme-web").unwrap_err();
    assert!(
        e.contains("industry.env: line 2: ") && e.contains("industry.env: line 3: B: "),
        "{e}"
    );
    let own = d.secrets.join("acme-web.env");
    std::fs::write(&own, format!("{}C=\"$D\"\n", own_layer())).unwrap();
    let refused = refused_tokens(&d.secrets, &d.repo, "acme-web");
    assert_eq!(refused.len(), 4, "{refused:#?}");
    assert!(
        refused[0].contains("industry.env: line 2: "),
        "{refused:#?}"
    );
    assert!(
        refused[1].contains("industry.env: line 3: "),
        "{refused:#?}"
    );
    assert!(
        refused[2].contains("industry.env: GH_TOKEN is refused"),
        "{refused:#?}"
    );
    assert!(
        refused[3].contains("acme-web.env: line 2: C: "),
        "{refused:#?}"
    );
    std::fs::write(&shared, "GH2=x\n").unwrap();
    std::fs::write(&own, own_layer()).unwrap();
    assert!(refused_tokens(&d.secrets, &d.repo, "acme-web").is_empty());
    assert!(tokens(&d.secrets, &d.repo, "acme-web").is_ok());
}

/// tehas from v0.27.0 refuses GH_CYCLE_TOKEN in its tokens, and a host can
/// still hold it in industry.env from before the one app.
#[test]
fn a_factory_is_not_given_the_old_cycle_token() {
    assert_eq!(
        factory_tokens(
            "GH_CYCLE_TOKEN=ghp_x\nTEHAS_MODEL_KEY_MAIN=direct\n",
            "acme-web",
            None
        )
        .unwrap(),
        "TEHAS_MODEL_KEY_MAIN=direct\n"
    );
}

#[test]
fn a_factory_through_the_gateway_needs_a_good_key() {
    let via = ["fleet".to_owned()];
    let e = factory_tokens("GH_TOKEN=gh\n", "acme-web", Some(&via)).unwrap_err();
    assert!(e.contains("INDUSTRY_GATEWAY_KEY_ACME_WEB"), "{e}");
    let e = factory_tokens(
        "INDUSTRY_GATEWAY_KEY_ACME_WEB=short\n",
        "acme-web",
        Some(&via),
    )
    .unwrap_err();
    assert!(e.contains("at least 32"), "{e}");
}

#[test]
fn industrys_models_point_at_the_gateway_for_the_pool() {
    let models = r#"{"providers":{"fleet":{"api":"openai-completions","baseUrl":"https://llm.example/v1",
        "apiKey":"$TEHAS_MODEL_KEY_MAIN","backupBaseUrl":"https://b/v1","backupApiKey":"$TEHAS_MODEL_KEY_B",
        "models":[{"id":"m"}]}}}"#;
    let out: serde_json::Value =
        serde_json::from_str(&gateway_models(models, "http://192.0.2.1:8480", "main").unwrap())
            .unwrap();
    let fleet = &out["providers"]["fleet"];
    assert_eq!(fleet["baseUrl"], "http://192.0.2.1:8480/main/v1");
    assert_eq!(
        fleet["apiKey"], "$TEHAS_MODEL_KEY_FLEET",
        "the provider's own name: tehas setup reads the key by it"
    );
    assert_eq!(providers(models).unwrap(), ["fleet"]);
    assert_eq!(
        endpoint(&out.to_string(), "fleet").unwrap(),
        "http://192.0.2.1:8480/main/v1"
    );
    assert!(endpoint(models, "nope").unwrap_err().contains("nope"));
    assert!(fleet.get("backupBaseUrl").is_none() && fleet.get("backupApiKey").is_none());
    assert_eq!(
        fleet["models"][0]["id"], "m",
        "the models as industry lists them"
    );
}

#[test]
fn create_pushes_industrys_models_when_the_factory_has_none() {
    let d = Dirs::new();
    std::fs::remove_file(d.repo.join("factories/acme-web/models.json")).unwrap();
    let shared = d.secrets.join(SHARED);
    std::fs::write(
        &shared,
        format!("INDUSTRY_GATEWAY_KEY_ACME_WEB={GATEWAY_KEY}\n"),
    )
    .unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut s = d.settings();
    s.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: Some("/tmp/r.jsonl".into()),
        servers: main_served(),
        models: r#"{"providers":{"fleet":{"models":[]}}}"#.to_owned(),
        catalog: None,
    });
    let fake = fresh_machine();
    create(
        &fake,
        &s,
        &d.repo,
        &d.secrets,
        "acme-web",
        &mut |_: &str| {},
    )
    .unwrap();
    let calls = fake.calls();
    let pushed = calls
        .iter()
        .find(|c| c.contains("instance/models.json"))
        .expect("models.json pushed");
    assert!(
        !pushed.contains("factories/acme-web"),
        "industry's, written for the factory: {pushed}"
    );
    assert!(
        !calls.iter().any(|c| c.contains(GATEWAY_KEY)),
        "the key is in a file, never a command line"
    );

    // Without a gateway, a factory without models.json is refused first.
    let fake = fresh_machine();
    let e = create(
        &fake,
        &d.settings(),
        &d.repo,
        &d.secrets,
        "acme-web",
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(e.contains("no [gateway]"), "{e}");
    assert!(fake.calls().is_empty());
}

/// Pool main with a model server, as the gateway needs it for `create`.
fn main_served() -> BTreeMap<String, Vec<settings::Server>> {
    BTreeMap::from([(
        "main".to_owned(),
        vec![settings::Server {
            models: Default::default(),
            url: "http://192.0.2.9/v1".to_owned(),
            token_env: None,
        }],
    )])
}

#[test]
fn a_factory_on_industrys_models_needs_a_server_in_its_pool() {
    let d = Dirs::new();
    std::fs::remove_file(d.repo.join("factories/acme-web/models.json")).unwrap();
    let shared = d.secrets.join(SHARED);
    std::fs::write(
        &shared,
        format!("INDUSTRY_GATEWAY_KEY_ACME_WEB={GATEWAY_KEY}\n"),
    )
    .unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut s = d.release();
    s.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: Some("/tmp/r.jsonl".into()),
        servers: BTreeMap::from([("main".to_owned(), Vec::new())]),
        models: r#"{"providers":{"local":{"models":[{"id":"small-model"}]}}}"#.to_owned(),
        catalog: None,
    });
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("[pool.main] servers"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn a_factory_with_its_own_models_does_not_need_a_server_in_its_pool() {
    let d = Dirs::new();
    let mut s = d.settings();
    s.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: Some("/tmp/r.jsonl".into()),
        servers: BTreeMap::from([("main".to_owned(), Vec::new())]),
        models: r#"{"providers":{"fleet":{"models":[]}}}"#.to_owned(),
        catalog: None,
    });
    let fake = fresh_machine();
    run_create(&fake, &d, &s).unwrap();
}

// --- From a release ---------------------------------------------------------

/// A machine that is not there, and tehas not installed: the release path's
/// fresh machine.
fn fresh_release_machine() -> Fake {
    let fake = fresh_machine();
    fake.answer("ask: incus exec acme-web -- sh -c test", 1, "");
    publish(&fake, &release_files("v0.27.0"));
    fake
}

/// The release v0.27.0 of tehas-app/tehas on the fake GitHub, carrying
/// `files`, each holding its own name.
fn publish(fake: &Fake, files: &[String]) {
    let files: Vec<(&str, &str)> = files.iter().map(|f| (f.as_str(), f.as_str())).collect();
    fake.github.release("tehas-app/tehas", "v0.27.0", &files);
}

/// The requests for the release's files, which the API answers with a
/// redirect to the storage.
fn downloads(fake: &Fake) -> Vec<testing::fake_http::Seen> {
    fake.github
        .seen()
        .into_iter()
        .filter(|s| {
            s.path
                .starts_with("/repos/tehas-app/tehas/releases/assets/")
        })
        .collect()
}

fn run_create(fake: &Fake, d: &Dirs, s: &settings::Settings) -> Result<Vec<String>, String> {
    let mut said = Vec::new();
    create(fake, s, &d.repo, &d.secrets, "acme-web", &mut |l: &str| {
        said.push(l.to_owned());
    })
    .map(|()| said)
}

#[test]
fn a_fresh_factory_from_a_release_is_downloaded_checked_installed_and_set_up() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    let said = run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let find = |start: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(start))
            .unwrap_or_else(|| panic!("{start} not in {calls:#?}"))
    };
    let check = find("minisign -q -V -p ");
    let launch = find("incus launch");
    let push = find("incus file push --recursive ");
    let install = find(&format!(
        "incus exec acme-web -- sh {RELEASE_DIR}/install --version v0.27.0 --from {RELEASE_DIR} tehas"
    ));
    let setup = calls
        .iter()
        .position(|c| {
            c.contains(
                "runuser -u tehas -- /home/tehas/tehas/current/bin/tehas setup --repo acme/web \
                 --labellers alice --control-issue 1 --provider local --model small-model \
                 --endpoint https://models.example/v1",
            )
        })
        .expect("tehas setup with the instance's values");
    assert!(
        check < launch && launch < push && push < install && install < setup,
        "check here, then the machine, then the release and the installer on it, then setup: {calls:#?}"
    );
    let download = said
        .iter()
        .position(|l| l == "download tehas v0.27.0 from tehas-app/tehas")
        .expect("the download said");
    assert!(
        said.iter()
            .position(|l| l == "check the installer's signature")
            .is_some_and(|c| download < c)
    );
    assert!(
        calls[check].contains("/minisign.pub -m ")
            && calls[check].ends_with("/tehas-release/install.minisig")
    );
    assert!(
        calls[push].ends_with("/tehas-release acme-web/var/tmp/"),
        "{}",
        calls[push]
    );
    let got = downloads(&fake);
    assert_eq!(got.len(), release_files("v0.27.0").len(), "every file once");
    for s in &got {
        assert_eq!(
            s.header("authorization"),
            Some(format!("Bearer {APP_TOKEN}").as_str()),
            "the app's token goes to the API in a header"
        );
    }
    assert!(
        fake.github
            .stored()
            .iter()
            .all(|s| s.header("authorization").is_none()),
        "and never to the storage"
    );
    assert!(
        !calls.iter().any(|c| c.contains(TOKEN)),
        "never on a command line"
    );
    assert!(!calls.iter().any(|c| c.starts_with("gh ")), "{calls:#?}");
    assert!(!calls.iter().any(|c| c.starts_with("git clone")));
    assert!(
        !calls.iter().any(|c| c.contains("bootstrap.sh")),
        "the installer runs it"
    );
    let check = calls.iter().rev().nth(1).unwrap();
    assert!(
        check.ends_with("runuser -u tehas -- ./install.sh --check"),
        "{check}"
    );
    assert_eq!(said[said.len() - 2], "install.sh --check");
}

#[test]
fn a_machine_already_at_the_tag_is_neither_downloaded_nor_installed_again() {
    let d = Dirs::new();
    let fake = Fake::default();
    // Everything is there, tehas at the tag among it: each check exits 0.
    fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
    fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
    let said = run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("gh ") || c.starts_with("minisign "))
    );
    assert!(!calls.iter().any(|c| c.contains("/install --version")));
    assert!(!calls.iter().any(|c| c.starts_with("incus launch")));
    assert!(
        said.contains(&"tehas v0.27.0 is installed".to_owned()),
        "{said:?}"
    );
    assert!(
        calls.iter().any(|c| c.contains("instance/instance.env")),
        "the files are applied again"
    );
    assert!(
        calls.iter().any(|c| c.contains("/bin/tehas setup ")),
        "and setup, which changes nothing that is right"
    );
    assert!(
        calls
            .iter()
            .rev()
            .nth(1)
            .unwrap()
            .ends_with("./install.sh --check")
    );
}

// --- The factory's own check of instance.env (#809) ------------------------

/// The end of the line that hands the console of the machine's release the
/// values to check.
const VALID_ASKED: &str = "/home/tehas/tehas/current/libexec/console settings valid";

/// The rules a release from tehas v0.29.0 prints, cut to what these tests
/// use: the shape is host/docs/api.md's "Settings rules".
const RULES: &str = r#"{"api":1,"required":["TEHAS_REPO","TEHAS_CONTROL_ISSUE"],"roles":["DEVELOPER"],"settings":[
{"name":"TEHAS_REPO","rule":"repo","when":"required","default":null,"reason":"expected owner/name"},
{"name":"TEHAS_INDEXING","rule":"one-of","when":"always","default":"0","words":["0","1"],"reason":"expected 0 or 1"}]}"#;

/// A machine already at the tag, whose release answers `rules` for its
/// settings rules.
fn machine_with_rules(rules: &str) -> Fake {
    let fake = Fake::default();
    fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
    fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
    let line = format!("ask: {}", Fake::line("incus", &rules_step().args));
    fake.answer(&line, 0, rules);
    fake
}

/// How the create asks the machine's console for its rules.
fn rules_step() -> Step {
    industry::create::as_user(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1001,
        },
        "/home/tehas",
        "ask tehas for its settings rules",
        &[
            "/home/tehas/tehas/current/libexec/console",
            "settings",
            "rules",
            "--json",
        ],
    )
}

/// The pairs of a `settings valid` input.
fn pairs_of(stdin: &[u8]) -> Vec<(String, String)> {
    let words: Vec<String> = stdin
        .strip_suffix(b"\0")
        .unwrap_or(stdin)
        .split(|b| *b == 0)
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    words
        .chunks(2)
        .map(|p| (p[0].clone(), p[1].clone()))
        .collect()
}

fn answered(stdout: Vec<u8>) -> Output {
    Output {
        status: Some(0),
        stdout,
        stderr: String::new(),
    }
}

/// The console takes every value.
fn takes_all(stdin: &[u8]) -> Output {
    answered(pairs_of(stdin).iter().flat_map(|_| *b"0\0\0").collect())
}

/// The console refuses the value of `TEHAS_REPO`, as tehas words it.
fn refuses_repo(stdin: &[u8]) -> Output {
    let mut out = Vec::new();
    for (name, _) in pairs_of(stdin) {
        if name == "TEHAS_REPO" {
            out.extend_from_slice(b"1\0expected owner/name\0");
        } else {
            out.extend_from_slice(b"0\0\0");
        }
    }
    answered(out)
}

/// The console answers one value fewer than it was asked.
fn answers_short(stdin: &[u8]) -> Output {
    let n = pairs_of(stdin).len().saturating_sub(1);
    answered((0..n).flat_map(|_| *b"0\0\0").collect())
}

fn the_instance_env_was_pushed(fake: &Fake) -> bool {
    fake.calls()
        .iter()
        .any(|c| c.contains("incus file push") && c.contains("instance/instance.env"))
}

#[test]
fn a_release_with_settings_rules_checks_the_pushed_instance_env_with_its_console_first() {
    let d = Dirs::new();
    let fake = machine_with_rules(RULES);
    fake.responders
        .borrow_mut()
        .push((VALID_ASKED.to_owned(), takes_all));
    let said = run_create(&fake, &d, &d.release()).unwrap();
    assert!(
        said.contains(&"tehas v0.27.0 takes instance.env".to_owned()),
        "{said:?}"
    );
    let calls = fake.calls();
    let valid = calls
        .iter()
        .position(|c| c.starts_with("input: ") && c.ends_with(VALID_ASKED))
        .expect("the console is asked");
    let push = calls
        .iter()
        .position(|c| c.contains("incus file push") && c.contains("instance/instance.env"))
        .expect("the file is pushed");
    assert!(valid < push, "checked before it is pushed: {calls:#?}");
    assert!(
        calls[valid].contains("runuser -u tehas -- "),
        "as the factory's user: {}",
        calls[valid]
    );
    let inputs = fake.inputs.borrow();
    let pairs = pairs_of(inputs[&calls[valid]].as_bytes());
    // The values of the file as pushed: the factory's own and the lines
    // industry adds, each once.
    for want in [
        ("TEHAS_REPO", "acme/web"),
        ("TEHAS_ALLOWED_LABELERS", "alice"),
        ("TEHAS_TICKET_CONCURRENCY", "1"),
    ] {
        assert!(
            pairs.contains(&(want.0.to_owned(), want.1.to_owned())),
            "{want:?} in {pairs:?}"
        );
    }
}

#[test]
fn a_value_the_factorys_rules_refuse_stops_the_create_with_its_reason_before_the_push() {
    let d = Dirs::new();
    let fake = machine_with_rules(RULES);
    fake.responders
        .borrow_mut()
        .push((VALID_ASKED.to_owned(), refuses_repo));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.ends_with("instance.env: tehas v0.27.0 refuses: TEHAS_REPO: expected owner/name"),
        "{e}"
    );
    assert!(!the_instance_env_was_pushed(&fake), "{:#?}", fake.calls());
    assert!(!fake.calls().iter().any(|c| c.contains("/bin/tehas setup ")));
}

#[test]
fn a_setting_the_factorys_rules_require_and_the_file_leaves_out_stops_the_create() {
    let d = Dirs::new();
    let rules = RULES.replace(
        r#""required":["TEHAS_REPO","TEHAS_CONTROL_ISSUE"]"#,
        r#""required":["TEHAS_REPO","TEHAS_NEW_REQUIRED"]"#,
    );
    let fake = machine_with_rules(&rules);
    fake.responders
        .borrow_mut()
        .push((VALID_ASKED.to_owned(), takes_all));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.ends_with("tehas v0.27.0 refuses: TEHAS_NEW_REQUIRED is not set"),
        "{e}"
    );
    assert!(!the_instance_env_was_pushed(&fake));
}

#[test]
fn rules_that_do_not_read_stop_the_create_before_the_push() {
    for rules in [
        "",
        "not json",
        r#"{"api":2,"required":[],"roles":[],"settings":[]}"#,
        r#"{"api":1,"required":[],"roles":[],"settings":[]}"#,
    ] {
        let d = Dirs::new();
        let fake = machine_with_rules(rules);
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(
            e.contains("ask tehas for its settings rules: "),
            "{rules:?}: {e}"
        );
        assert!(!the_instance_env_was_pushed(&fake), "{rules:?}");
        assert!(
            !fake.calls().iter().any(|c| c.ends_with(VALID_ASKED)),
            "{rules:?}: nothing is checked against rules that do not read"
        );
    }
}

/// The factory's trees as industry places them on the machine.
const TREES: [(&str, &str); 3] = [
    ("TEHAS_HOME", "/home/tehas/tehas"),
    ("TEHAS_INSTANCE_DIR", "/home/tehas/.config/tehas/instance"),
    ("TEHAS_WORK_REPO", "/home/tehas/tehas/repos/web"),
];

/// The console refuses a `TEHAS_LOW_GATE` under one of the factory's trees,
/// as tehas words it. The trees it is told on its environment are checked
/// on the command line by the test.
fn refuses_a_gate_in_a_tree(stdin: &[u8]) -> Output {
    let mut out = Vec::new();
    for (name, value) in pairs_of(stdin) {
        let under = TREES
            .iter()
            .any(|(_, tree)| value.starts_with(&format!("{tree}/")));
        if name == "TEHAS_LOW_GATE" && under {
            out.extend_from_slice(b"1\0expected a command outside the tehas home, the instance directory and the work repository\0");
        } else {
            out.extend_from_slice(b"0\0\0");
        }
    }
    answered(out)
}

fn with_instance_lines(d: &Dirs, lines: &str) {
    let file = d.repo.join("factories/acme-web/instance.env");
    std::fs::write(&file, format!("{ENV}{lines}")).unwrap();
}

#[test]
fn a_low_gate_under_a_factory_tree_stops_the_create_with_the_factorys_reason_before_the_push() {
    for (_, tree) in TREES {
        let d = Dirs::new();
        with_instance_lines(&d, &format!("TEHAS_LOW_GATE={tree}/gate.sh\n"));
        let fake = machine_with_rules(RULES);
        fake.responders
            .borrow_mut()
            .push((VALID_ASKED.to_owned(), refuses_a_gate_in_a_tree));
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(
            e.ends_with(
                "tehas v0.27.0 refuses: TEHAS_LOW_GATE: expected a command outside the tehas home, the instance directory and the work repository"
            ),
            "{tree}: {e}"
        );
        assert!(!the_instance_env_was_pushed(&fake), "{tree}");
        let calls = fake.calls();
        let valid = calls
            .iter()
            .find(|c| c.starts_with("input: ") && c.ends_with(VALID_ASKED))
            .expect("the console is asked");
        let (options, _) = valid.split_once(" -- runuser ").unwrap();
        for (name, path) in TREES {
            assert!(
                options.contains(&format!(" --env {name}={path}")),
                "{name} on the console's environment: {valid}"
            );
        }
    }
}

#[test]
fn the_factorys_own_trees_in_instance_env_are_the_ones_the_console_is_told() {
    let d = Dirs::new();
    with_instance_lines(&d, "TEHAS_WORK_REPO=/srv/web\n");
    let fake = machine_with_rules(RULES);
    fake.responders
        .borrow_mut()
        .push((VALID_ASKED.to_owned(), takes_all));
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let valid = calls
        .iter()
        .find(|c| c.starts_with("input: ") && c.ends_with(VALID_ASKED))
        .expect("the console is asked");
    assert!(
        valid.contains(" --env TEHAS_WORK_REPO=/srv/web "),
        "{valid}"
    );
    assert!(
        valid.contains(" --env TEHAS_HOME=/home/tehas/tehas "),
        "{valid}"
    );
}

#[test]
fn a_home_of_its_own_carries_into_the_work_repository_and_the_instance_dir_is_its_own() {
    let d = Dirs::new();
    with_instance_lines(&d, "TEHAS_HOME=/srv/tehas\nTEHAS_INSTANCE_DIR=/srv/inst/\n");
    let fake = machine_with_rules(RULES);
    fake.responders
        .borrow_mut()
        .push((VALID_ASKED.to_owned(), takes_all));
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let valid = calls
        .iter()
        .find(|c| c.starts_with("input: ") && c.ends_with(VALID_ASKED))
        .expect("the console is asked");
    for want in [
        " --env TEHAS_HOME=/srv/tehas ",
        " --env TEHAS_INSTANCE_DIR=/srv/inst ",
        " --env TEHAS_WORK_REPO=/srv/tehas/repos/web ",
    ] {
        assert!(valid.contains(want), "{want:?} in {valid}");
    }
}

#[test]
fn a_tree_industry_cannot_name_stops_the_create_before_the_console_is_asked() {
    let d = Dirs::new();
    with_instance_lines(&d, "TEHAS_WORK_REPO=$HOME/repos/web\n");
    let fake = machine_with_rules(RULES);
    fake.responders
        .borrow_mut()
        .push((VALID_ASKED.to_owned(), takes_all));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("TEHAS_WORK_REPO is \"$HOME/repos/web\""), "{e}");
    assert!(!fake.calls().iter().any(|c| c.ends_with(VALID_ASKED)));
    assert!(!the_instance_env_was_pushed(&fake));
}

/// The settings check refuses a missing or malformed `TEHAS_REPO` first, so
/// the create stops before the console either way; the trees check refuses
/// it again on its own, as it would for any caller.
#[test]
fn a_work_repository_no_tehas_repo_names_stops_the_create_before_the_console_is_asked() {
    for repo in ["", "TEHAS_REPO=acme\n"] {
        let d = Dirs::new();
        let env = ENV.replace("TEHAS_REPO=acme/web\n", repo);
        std::fs::write(d.repo.join("factories/acme-web/instance.env"), &env).unwrap();
        let fake = machine_with_rules(RULES);
        fake.responders
            .borrow_mut()
            .push((VALID_ASKED.to_owned(), takes_all));
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(e.contains("TEHAS_REPO"), "{repo:?}: {e}");
        assert!(!fake.calls().iter().any(|c| c.ends_with(VALID_ASKED)));
        assert!(!the_instance_env_was_pushed(&fake));

        let e = factory_trees(&machine(), &settings::envfile::parse(&env)).unwrap_err();
        assert!(
            e.contains("no TEHAS_REPO names the work repository"),
            "{repo:?}: {e}"
        );
    }
}

#[test]
fn the_factory_trees_trim_a_trailing_slash_and_refuse_the_root() {
    let env = |extra: &str| settings::envfile::parse(&format!("{ENV}{extra}"));
    let trees = factory_trees(&machine(), &env("TEHAS_HOME=/srv/a/\n")).unwrap();
    assert_eq!(trees[0], ("TEHAS_HOME", "/srv/a".to_owned()));
    assert_eq!(trees[2], ("TEHAS_WORK_REPO", "/srv/a/repos/web".to_owned()));
    for bad in [
        "TEHAS_HOME=/\n",
        "TEHAS_INSTANCE_DIR=//\n",
        "TEHAS_WORK_REPO=\"/srv/a b\"\n",
    ] {
        let e = factory_trees(&machine(), &env(bad)).unwrap_err();
        assert!(e.contains("cannot name as a path"), "{bad:?}: {e}");
    }
}

#[test]
fn the_root_as_a_tree_stops_the_create_before_the_console_is_asked() {
    for line in ["TEHAS_HOME=/\n", "TEHAS_INSTANCE_DIR=//\n"] {
        let d = Dirs::new();
        with_instance_lines(&d, line);
        let fake = machine_with_rules(RULES);
        fake.responders
            .borrow_mut()
            .push((VALID_ASKED.to_owned(), takes_all));
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(
            e.contains("which industry cannot name as a path for the check"),
            "{line:?}: {e}"
        );
        assert!(!fake.calls().iter().any(|c| c.ends_with(VALID_ASKED)));
        assert!(!the_instance_env_was_pushed(&fake));
    }
}

#[test]
fn a_console_that_fails_or_answers_short_stops_the_create_before_the_push() {
    let d = Dirs::new();
    let fake = machine_with_rules(RULES);
    fake.responders
        .borrow_mut()
        .push((VALID_ASKED.to_owned(), answers_short));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("check instance.env with tehas's rules: "), "{e}");
    assert!(!the_instance_env_was_pushed(&fake));

    let d = Dirs::new();
    let fake = machine_with_rules(RULES);
    fake.answer_err("input: incus exec acme-web", 1, "console: broken");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("check instance.env with tehas's rules: "), "{e}");
    assert!(!the_instance_env_was_pushed(&fake));
}

#[test]
fn a_release_without_settings_rules_stops_the_create_before_the_push() {
    let d = Dirs::new();
    let fake = Fake::default();
    fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
    fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
    let line = format!("ask: {}", Fake::line("incus", &rules_step().args));
    fake.answer(&line, 64, "");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains(
            "tehas v0.27.0 has no feature \"settings-rules\", so it cannot check instance.env"
        ),
        "{e}"
    );
    assert!(!fake.calls().iter().any(|c| c.ends_with(VALID_ASKED)));
    assert!(!the_instance_env_was_pushed(&fake));
    assert!(!fake.calls().iter().any(|c| c.contains("/bin/tehas setup ")));
}

#[test]
fn a_console_that_will_not_say_its_rules_stops_the_create() {
    let d = Dirs::new();
    let fake = Fake::default();
    fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
    fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
    let line = format!("ask: {}", Fake::line("incus", &rules_step().args));
    fake.answer_err(&line, 1, "console: cannot read");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("ask tehas for its settings rules: "), "{e}");
    assert!(!the_instance_env_was_pushed(&fake));
}

#[test]
fn a_release_without_an_installer_touches_no_machine() {
    let d = Dirs::new();
    let fake = fresh_machine();
    fake.answer("ask: incus exec acme-web -- sh -c test", 1, "");
    let without: Vec<String> = release_files("v0.27.0")
        .into_iter()
        .filter(|f| !f.starts_with("install"))
        .collect();
    publish(&fake, &without);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains("lacks install, install.minisig") && e.contains("v0.10.0"),
        "{e}"
    );
    let calls = fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("minisign") || c.starts_with("incus launch")),
        "{calls:#?}"
    );
}

#[test]
fn a_failed_signature_check_touches_no_machine() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.answer("minisign", 1, "");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert_eq!(e, "check the installer's signature: exit 1");
    assert!(!fake.calls().iter().any(|c| c.starts_with("incus launch")));
}

#[test]
fn an_instance_env_short_of_what_tehas_requires_stops_before_anything() {
    let d = Dirs::new();
    std::fs::write(
        d.repo.join("factories/acme-web/instance.env"),
        "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\n",
    )
    .unwrap();
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains("TEHAS_ALLOWED_LABELERS") && e.contains("PI_ENSEMBLE_SUBAGENT_MODEL"),
        "{e}"
    );
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn through_the_gateway_setup_is_pointed_at_the_pools_endpoint() {
    let d = Dirs::new();
    std::fs::remove_file(d.repo.join("factories/acme-web/models.json")).unwrap();
    let shared = d.secrets.join(SHARED);
    std::fs::write(
        &shared,
        format!("INDUSTRY_GATEWAY_KEY_ACME_WEB={GATEWAY_KEY}\n"),
    )
    .unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut s = d.release();
    s.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: Some("/tmp/r.jsonl".into()),
        servers: main_served(),
        models: r#"{"providers":{"local":{"models":[{"id":"small-model"}]}}}"#.to_owned(),
        catalog: None,
    });
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    assert!(
        calls.iter().any(|c| c.contains(
            "tehas setup --repo acme/web --labellers alice --control-issue 1 --provider local \
             --model small-model --endpoint http://192.0.2.1:8480/main/v1"
        )),
        "{calls:#?}"
    );
    assert!(!calls.iter().any(|c| c.contains(GATEWAY_KEY)));
}

#[test]
fn secrets_dir_prefers_flag_then_credentials() {
    let creds = |v: &str| (v == "CREDENTIALS_DIRECTORY").then(|| "/run/credentials/x".to_owned());
    assert_eq!(
        industry::secrets_dir(Some(PathBuf::from("/flag")), creds),
        Some(PathBuf::from("/flag"))
    );
    assert_eq!(
        industry::secrets_dir(None, creds),
        Some(PathBuf::from("/run/credentials/x"))
    );
    assert_eq!(industry::secrets_dir(None, |_| None), None);
}

#[test]
fn a_tokens_file_readable_by_root_alone_is_private() {
    use industry::create::readable_by_others;
    assert!(!readable_by_others(0o600, 1000));
    assert!(!readable_by_others(0o400, 1000));
    assert!(
        !readable_by_others(0o440, 0),
        "systemd's credentials: root's group, the unit's user by an ACL"
    );
    assert!(readable_by_others(0o640, 1000), "a group of people");
    assert!(readable_by_others(0o604, 0));
    assert!(readable_by_others(0o644, 0));
}

// --- A factory that acts as a GitHub App -----------------------------------

fn b64(text: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(text)
}

impl Dirs {
    /// The factory's own tokens hold `key` as industry's app key.
    fn with_key(&self, key: &str) {
        let own = self.secrets.join("acme-web.env");
        std::fs::write(&own, format!("{}={key}\n", github_app::KEY)).unwrap();
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// Put `text` in a secrets layer, 0600.
    fn layer(&self, file: &str, text: &str) {
        let path = self.secrets.join(file);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// The `instance.env` the machine was given.
    fn instance_env_pushed(fake: &Fake) -> String {
        fake.pushed
            .borrow()
            .iter()
            .find(|(k, _)| k.ends_with("/instance/instance.env"))
            .map(|(_, v)| v.clone())
            .expect("instance.env pushed")
    }
}

#[test]
fn setup_is_given_the_app_and_where_its_key_is() {
    let mut s = setup();
    s.app_id = Some(APP_ID);
    s.app_key = Some("/home/tehas/.config/tehas/github-app.pem.setup".to_owned());
    let args = s.args().join(" ");
    assert!(
        args.ends_with(
            "--endpoint https://models.example/v1 --app-id 5452597 \
             --app-key-file /home/tehas/.config/tehas/github-app.pem.setup"
        ),
        "{args}"
    );
    assert!(!args.contains("--app-installation"), "{args}");
    assert!(!setup().args().iter().any(|a| a.starts_with("--app")));
}

#[test]
fn from_a_release_the_apps_key_is_pushed_for_setup_and_removed_after() {
    let files = ["instance.env".to_owned()];
    let mut setup = setup();
    setup.app_id = Some(APP_ID);
    setup.app_key = Some(industry::create::app_key_for_setup("tehas"));
    let mut src = sources(&files, From::Release { setup: &setup });
    src.app_key = Some(Path::new("/tmp/x/github-app.pem"));
    let steps = install_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &src,
    );
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        order,
        [
            "make ~/.config/tehas",
            "push instance.env",
            "point tehas at the instance",
            "push the tokens",
            "push the app's key",
            "tehas setup",
            "remove the app key setup was given",
            "enable the cleaner's timer",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            LEVEL_TOOLS,
            "install.sh --check",
            "restart a running MCP server on the new env",
        ]
    );
    let push = steps
        .iter()
        .find(|s| s.what == "push the app's key")
        .unwrap();
    assert_eq!(
        args(push),
        "file push /tmp/x/github-app.pem acme-web/home/tehas/.config/tehas/github-app.pem.setup \
         --uid 1001 --gid 1002 --mode 0600"
    );
    let rm = steps
        .iter()
        .find(|s| s.what == "remove the app key setup was given")
        .unwrap();
    assert_eq!(
        args(rm),
        "exec acme-web -- rm -f -- /home/tehas/.config/tehas/github-app.pem.setup"
    );
}

#[test]
fn from_a_checkout_the_apps_key_goes_where_tehas_reads_it() {
    let files = ["instance.env".to_owned()];
    let mut src = sources(&files, checkout());
    src.app_key = Some(Path::new("/tmp/x/github-app.pem"));
    let steps = install_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &src,
    );
    let push = steps
        .iter()
        .find(|s| s.what == "push the app's key")
        .unwrap();
    assert_eq!(
        args(push),
        "file push /tmp/x/github-app.pem acme-web/home/tehas/.config/tehas/github-app.pem \
         --uid 1001 --gid 1002 --mode 0600"
    );
    assert!(
        !steps
            .iter()
            .any(|s| s.what.starts_with("remove the app key"))
    );
}

#[test]
fn the_apps_key_is_never_pushed_to_a_factory_as_a_variable() {
    assert!(settings::is_industry_env(github_app::KEY));
}

/// What an old-tag tehas reads beside the ID: the installation the fake's
/// lookup answers and the app's login.
fn old_tehas() -> industry::create::OldTehas {
    industry::create::OldTehas {
        installation: 174_742_089,
        login: "acme-industry[bot]".to_owned(),
    }
}

/// The lines `with_app_id` writes after the factory's own for a tehas older
/// than v0.27.0, before the ID's.
const OLD_LINES: &str = "# Set by industry for a tehas older than v0.27.0.\n\
                         TEHAS_GITHUB_APP_INSTALLATION=174742089\n\
                         TEHAS_BOT_LOGIN=acme-industry[bot]\n";

/// The lines `with_app_id` writes last: the app industry acts as.
const ID_LINES: &str = "# Set by industry: the app it acts as.\n\
                        TEHAS_GITHUB_APP_ID=5452597\n";

#[test]
fn the_instance_env_names_only_the_industrys_app() {
    // The factory's own app lines go, and only the industry's app is
    // written: tehas from v0.27.0 warns of the installation and the login on
    // every command.
    let text = format!("{ENV}{OLD_APP_ENV}");
    let got = industry::create::with_app_id(&text, APP_ID, None, None);
    assert_eq!(got, format!("{ENV}{ID_LINES}"));
    for gone in [
        "TEHAS_GITHUB_APP_INSTALLATION",
        "TEHAS_BOT_LOGIN",
        "TEHAS_MILLWRIGHT_LOGIN",
    ] {
        assert!(!got.contains(gone), "{gone} in {got}");
    }
    // A tehas older than v0.27.0 still reads the installation and login
    // while it runs `tehas update` to the new tag.
    let got = industry::create::with_app_id(&text, APP_ID, None, Some(&old_tehas()));
    assert_eq!(got, format!("{ENV}{OLD_LINES}{ID_LINES}"));
    assert!(!got.contains("TEHAS_MILLWRIGHT_LOGIN"), "{got}");
}

#[test]
fn only_a_tehas_older_than_v0_27_0_reads_the_installation_and_login() {
    use industry::create::reads_old_app_lines;
    for old in ["v0.25.1", "v0.26.9", "v0.27.0-rc.1"] {
        assert!(reads_old_app_lines(Some(old)), "{old}");
    }
    for new in ["v0.27.0", "v0.27.1", "v0.28.0", "v1.0.0"] {
        assert!(!reads_old_app_lines(Some(new)), "{new}");
    }
    // A tag that is no release, or an untagged checkout, cannot be placed:
    // an older tehas would refuse to run without them, a newer one warns.
    assert!(reads_old_app_lines(Some("main")));
    assert!(reads_old_app_lines(None));
}

#[test]
fn create_writes_only_the_app_id() {
    let d = Dirs::new();
    // The factory's own copy still has the lines an earlier create wrote.
    std::fs::write(
        d.repo.join("factories/acme-web/instance.env"),
        format!("{ENV}{OLD_APP_ENV}"),
    )
    .unwrap();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    let ids: Vec<&str> = env
        .lines()
        .filter(|l| l.starts_with("TEHAS_GITHUB_APP_ID="))
        .collect();
    assert_eq!(ids, ["TEHAS_GITHUB_APP_ID=5452597"], "{env}");
    // The factory's tag is v0.27.0: the copy pushed in place of the
    // machine's names neither the installation nor the login, and neither is
    // looked up.
    assert!(env.contains(ID_LINES), "{env}");
    for gone in [
        "TEHAS_GITHUB_APP_INSTALLATION",
        "TEHAS_BOT_LOGIN",
        "TEHAS_MILLWRIGHT_LOGIN",
        "GH_TOKEN",
        "older than v0.27.0",
    ] {
        assert!(!env.contains(gone), "{gone} in {env}");
    }
    let asked = fake.github.lines();
    assert!(
        !asked
            .iter()
            .any(|c| c == &format!("{LOOKUP}acme/web/installation")),
        "nothing is looked up for a tehas that ignores it: {asked:#?}"
    );
    assert!(!asked.iter().any(|c| c == APP_LOGIN), "{asked:#?}");
    let pushed = fake.pushed.borrow();
    let (_, tokens) = pushed
        .iter()
        .find(|(k, _)| k.ends_with(".config/tehas/env"))
        .expect("the tokens");
    assert!(!tokens.contains("GH_TOKEN"), "{tokens}");
    let calls = fake.calls();
    let key = calls
        .iter()
        .find(|c| c.starts_with("incus file push /") && c.contains("github-app.pem.setup"))
        .expect("the key is pushed");
    assert!(key.ends_with("--mode 0600"), "{key}");
}

#[test]
fn create_passes_app_id_and_key_to_setup() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    assert!(
        calls.iter().any(|c| c.contains(
            "tehas setup --repo acme/web --labellers alice --control-issue 1 --provider local \
             --model small-model --endpoint https://models.example/v1 --app-id 5452597 \
             --app-key-file /home/tehas/.config/tehas/github-app.pem.setup"
        )),
        "{calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("--app-installation")),
        "{calls:#?}"
    );
}

#[test]
fn a_factory_is_downloaded_with_a_minted_token_and_set_up_as_the_app() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let seen = fake.github.seen();
    let mint = seen.iter().find(|s| s.line() == MINT).expect("a mint");
    assert!(
        mint.header("authorization")
            .is_some_and(|a| a.starts_with("Bearer ")),
        "the app's JSON Web Token goes as a bearer"
    );
    let calls = fake.calls();
    let lookups = fake.github.lines();
    assert!(
        lookups
            .iter()
            .any(|c| c == &format!("{LOOKUP}tehas-app/tehas/installation")),
        "the installation is looked up on the release repository: {lookups:#?}"
    );
    let got = downloads(&fake);
    assert!(!got.is_empty());
    for s in &got {
        assert_eq!(
            s.header("authorization"),
            Some(format!("Bearer {APP_TOKEN}").as_str()),
            "the app's token"
        );
    }
    assert!(
        !calls
            .iter()
            .any(|c| c.contains(APP_TOKEN) || c.contains(TOKEN)),
        "no token on a command line"
    );
}

#[test]
fn a_factory_without_a_good_key_touches_nothing() {
    let d = Dirs::new();
    d.layer("acme-web.env", "TEHAS_MODEL_KEY_MAIN=m\n");
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("INDUSTRY_GITHUB_APP_KEY"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());

    d.with_key(&b64("not a key"));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("not an RSA private key"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn an_industry_without_github_creates_nothing() {
    let d = Dirs::new();
    let mut s = d.release();
    s.github = None;
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("industry github setup"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn without_github_the_old_app_id_secret_is_the_app() {
    let d = Dirs::new();
    d.layer(
        SHARED,
        &format!("INDUSTRY_GITHUB_APP_ID={APP_ID}\n{}", own_layer()),
    );
    let mut s = d.release();
    s.github = None;
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    assert!(
        Dirs::instance_env_pushed(&fake).contains("TEHAS_GITHUB_APP_ID=5452597\n"),
        "the secret's ID, written for tehas"
    );
}

#[test]
fn the_old_workshop_key_name_still_gives_the_key_and_is_warned_of_once() {
    let d = Dirs::new();
    d.layer(
        "acme-web.env",
        &format!("INDUSTRY_WORKSHOP_APP_KEY={}\n", b64(APP_KEY)),
    );
    d.layer(
        SHARED,
        &format!("INDUSTRY_WORKSHOP_APP_KEY={}\n", b64(APP_KEY)),
    );
    let fake = fresh_release_machine();
    let said = run_create(&fake, &d, &d.release()).unwrap();
    // It stands in for INDUSTRY_GITHUB_APP_KEY, which is not set: the line
    // says to set that first.
    let line = "INDUSTRY_WORKSHOP_APP_KEY is no longer used: industry acts as the app in [github]; \
                read as INDUSTRY_GITHUB_APP_KEY until INDUSTRY_GITHUB_APP_KEY is set, then remove \
                it with industry secrets unset INDUSTRY_WORKSHOP_APP_KEY";
    assert_eq!(said.iter().filter(|l| *l == line).count(), 1, "{said:#?}");
    assert_eq!(said.first().map(String::as_str), Some(line), "at the start");
}

#[test]
fn a_user_token_stops_the_create_before_any_command() {
    for (file, name) in [
        ("acme-web.env", "GH_TOKEN"),
        (SHARED, "GH_TOKEN"),
        (SHARED, "INDUSTRY_MILLWRIGHT_TOKEN"),
    ] {
        let d = Dirs::new();
        let text = format!("{}{name}=ghp_x\n", own_layer());
        d.layer(file, &text);
        let fake = fresh_release_machine();
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(e.contains(&format!("{name} is refused")), "{e}");
        assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
    }
}

#[test]
fn a_tehas_older_than_the_minimum_is_refused_naming_both() {
    use industry::create::{MIN_TEHAS, check_min_tehas};
    assert_eq!(MIN_TEHAS, "v0.27.0");
    assert!(check_min_tehas("v0.27.0").is_ok());
    assert!(check_min_tehas("v0.27.1").is_ok());
    assert!(check_min_tehas("v0.100.0").is_ok());
    assert!(check_min_tehas("v1.0.0").is_ok());
    // v0.26.0 was released without the app work: it is older too.
    for old in ["v0.26.0", "v0.26.9", "v0.8.0", "v0.27.0-rc.1"] {
        let e = check_min_tehas(old).unwrap_err();
        assert!(e.contains(old) && e.contains("v0.27.0"), "{e}");
    }
    // A branch of a checkout is no release; it is the owner's to place.
    assert!(check_min_tehas("main").is_ok());

    let d = Dirs::new();
    let mut s = d.release();
    s.factories.get_mut("acme-web").unwrap().tag = "v0.26.9".to_owned();
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("v0.26.9") && e.contains("v0.27.0"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn a_mint_that_fails_touches_no_machine() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.github
        .set(MINT, 401, r#"{"message":"Bad credentials"}"#);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains("installation on tehas-app/tehas") && e.contains("401"),
        "{e}"
    );
    assert!(
        !fake.calls().iter().any(|c| c.starts_with("incus")),
        "{:#?}",
        fake.calls()
    );
}

// --- The MCP server of a factory in [workshop] -----------------------------------

const MCP_KEY: &str = "mcpkey0123456789abcdefghijklmnopqrstuv";

fn chat_of(factories: &[&str]) -> settings::Workshop {
    settings::Workshop {
        listen: "127.0.0.1:8490".parse().unwrap(),
        factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        pass_minutes: 10,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        model: "m".to_owned(),
        pool: "main".to_owned(),
        vision_model: None,
        url: None,
        host_label: None,
        tickets: settings::Tickets::Labels,
        wizard: false,
        obeya: false,
        terminal_chat: false,
        senders: Default::default(),
    }
}

impl Dirs {
    /// Industry's secrets with acme-web's MCP key, as init generates it.
    fn mcp_key(&self, key: &str) {
        let shared = self.secrets.join(SHARED);
        std::fs::write(&shared, format!("INDUSTRY_MCP_KEY_ACME_WEB={key}\n")).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

const ENV_AT: &str = "acme-web/home/tehas/.config/tehas/env";
const ENABLE: &str = "runuser -u tehas -- systemctl --user enable tehas-mcp.service";
const RESTART: &str = "runuser -u tehas -- systemctl --user restart tehas-mcp.service";
const TRY_RESTART: &str = "runuser -u tehas -- sh -c systemctl --user is-active --quiet \
                           tehas-mcp.service || exit 0; exec systemctl --user try-restart \
                           tehas-mcp.service";

#[test]
fn a_chat_factory_gets_the_switch_and_industrys_key_in_its_tokens() {
    let all = format!("GH_TOKEN=gh\nINDUSTRY_MCP_KEY_ACME_WEB={MCP_KEY}\n");
    assert_eq!(
        with_mcp(
            "GH_TOKEN=gh\nTEHAS_MCP=0\nexport TEHAS_MCP_KEYS=\"old\"\n",
            &all,
            "acme-web",
            true,
            false
        )
        .unwrap(),
        format!(
            "GH_TOKEN=gh\n# Set by industry: the chat reads this factory through its MCP server.\n\
             TEHAS_MCP=1\nTEHAS_MCP_KEYS={MCP_KEY}\n"
        ),
        "industry's lines alone, whatever the secrets set"
    );
}

#[test]
fn a_chat_factory_needs_a_good_mcp_key() {
    let e = with_mcp("GH_TOKEN=gh\n", "GH_TOKEN=gh\n", "acme-web", true, false).unwrap_err();
    assert!(
        e.contains("INDUSTRY_MCP_KEY_ACME_WEB") && e.contains("init"),
        "{e}"
    );
    for bad in [
        "short",
        "has a space 0123456789abcdefghijklmnop",
        "quote\"0123456789abcdefghijklmnopqrstu",
    ] {
        // Quoted, as the secrets file's grammar takes a value with a space.
        let all = format!("INDUSTRY_MCP_KEY_ACME_WEB='{bad}'\n");
        let e = with_mcp("", &all, "acme-web", true, false).unwrap_err();
        assert!(
            e.contains("INDUSTRY_MCP_KEY_ACME_WEB") && e.contains("at least 32"),
            "{bad:?}: {e}"
        );
        assert!(!e.contains(bad), "the key is never shown: {e}");
    }
}

#[test]
fn the_install_switches_the_mcp_server_on_last_when_asked() {
    let files = ["instance.env".to_owned()];
    let setup = setup();
    for from in [checkout(), From::Release { setup: &setup }] {
        let src = Sources {
            mcp: true,
            ..sources(&files, from)
        };
        let steps = install_steps(
            &machine(),
            Ids {
                uid: 1001,
                gid: 1002,
            },
            &src,
        );
        let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
        assert_eq!(
            order[order.len() - 3..],
            [
                "install.sh --check",
                "switch the MCP server on",
                "start the MCP server with the key"
            ],
            "after tehas has installed its unit"
        );
        assert_eq!(
            args(&steps[steps.len() - 2]),
            format!(
                "exec acme-web --cwd /home/tehas --env XDG_RUNTIME_DIR=/run/user/1001 \
                 --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
                 -- {ENABLE}"
            )
        );
        assert!(args(steps.last().unwrap()).ends_with(RESTART));
        assert!(
            steps
                .iter()
                .all(|s| s.unless.is_none() || !s.what.contains("MCP"))
        );
    }
    let steps = install_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &sources(&files, checkout()),
    );
    assert!(!steps.iter().any(|s| s.what.contains("switch the MCP")));
    assert!(!steps.iter().any(|s| s.what.contains("start the MCP")));
}

/// A factory that left `[workshop]` and `[concierge]` has an env with no keys, and
/// tehas's server stays stopped on that, but only once something restarts it.
#[test]
fn an_install_with_no_mcp_ends_a_running_server_and_its_old_keys() {
    let files = ["instance.env".to_owned()];
    let setup = setup();
    for from in [checkout(), From::Release { setup: &setup }] {
        let steps = install_steps(
            &machine(),
            Ids {
                uid: 1001,
                gid: 1002,
            },
            &sources(&files, from),
        );
        let last = steps.last().unwrap();
        assert_eq!(last.what, "restart a running MCP server on the new env");
        assert!(
            args(last).ends_with(TRY_RESTART),
            "it starts nothing that is off: {}",
            args(last)
        );
        let at = |what: &str| steps.iter().position(|s| s.what == what).unwrap();
        assert!(at("install.sh --check") < at(&last.what));
    }
}

#[test]
fn create_switches_a_chat_factorys_mcp_server_on() {
    let d = Dirs::new();
    d.mcp_key(MCP_KEY);
    let mut s = d.release();
    s.workshop = Some(chat_of(&["acme-web"]));
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    let env = fake.pushed.borrow()[ENV_AT].clone();
    assert!(
        env.contains(&format!("TEHAS_MCP=1\nTEHAS_MCP_KEYS={MCP_KEY}\n")),
        "{env}"
    );
    assert!(!env.lines().any(|l| l.starts_with("INDUSTRY_")), "{env}");
    assert!(
        !calls.iter().any(|c| c.contains(MCP_KEY)),
        "the key is in the tokens file, never a command line"
    );
    let at = |end: &str| {
        calls
            .iter()
            .position(|c| c.ends_with(end))
            .unwrap_or_else(|| panic!("{end} not in {calls:#?}"))
    };
    let tokens = calls
        .iter()
        .position(|c| c.contains(&format!("{ENV_AT} --uid")))
        .unwrap();
    let check = at("./install.sh --check");
    assert!(tokens < check && check < at(ENABLE) && at(ENABLE) < at(RESTART));
    assert_eq!(at(RESTART), calls.len() - 1);
}

#[test]
fn a_chat_factory_without_a_good_mcp_key_touches_nothing() {
    for key in [None, Some("short")] {
        let d = Dirs::new();
        if let Some(k) = key {
            d.mcp_key(k);
        }
        let mut s = d.release();
        s.workshop = Some(chat_of(&["acme-web"]));
        let fake = fresh_release_machine();
        let e = run_create(&fake, &d, &s).unwrap_err();
        assert!(e.contains("INDUSTRY_MCP_KEY_ACME_WEB"), "{e}");
        assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
    }
}

const DASHBOARD_KEY: &str = "dashkey0123456789abcdefghijklmnopqrstuv";

#[test]
fn with_mcp_concierge_alone() {
    let all = format!("GH_TOKEN=gh\nINDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB={DASHBOARD_KEY}\n");
    let env = with_mcp(
        "GH_TOKEN=gh\nTEHAS_MCP_DASHBOARD_KEYS=old\n",
        &all,
        "acme-web",
        false,
        true,
    )
    .unwrap();
    assert_eq!(
        env,
        format!(
            "GH_TOKEN=gh\n# Set by industry: the concierge reads this factory through its MCP server.\n\
             TEHAS_MCP=1\nTEHAS_MCP_DASHBOARD_KEYS={DASHBOARD_KEY}\n"
        )
    );
    assert!(!env.contains("TEHAS_MCP_KEYS"), "no full key: {env}");
}

#[test]
fn with_mcp_both() {
    let all = format!(
        "INDUSTRY_MCP_KEY_ACME_WEB={MCP_KEY}\nINDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB={DASHBOARD_KEY}\n"
    );
    let env = with_mcp("", &all, "acme-web", true, true).unwrap();
    assert_eq!(env.matches("TEHAS_MCP=1\n").count(), 1, "{env}");
    assert!(
        env.contains(&format!("\nTEHAS_MCP_KEYS={MCP_KEY}\n")),
        "{env}"
    );
    assert!(
        env.contains(&format!("\nTEHAS_MCP_DASHBOARD_KEYS={DASHBOARD_KEY}\n")),
        "{env}"
    );
}

#[test]
fn with_mcp_refuses_a_bad_key() {
    let e = with_mcp("", "GH_TOKEN=gh\n", "acme-web", false, true).unwrap_err();
    assert!(
        e.contains("INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB") && e.contains("init"),
        "{e}"
    );
    let bad = "has a space 0123456789abcdefghijklmnop";
    let all = format!("INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB='{bad}'\n");
    let e = with_mcp("", &all, "acme-web", false, true).unwrap_err();
    assert!(e.contains("at least 32") && !e.contains(bad), "{e}");
}

#[test]
fn with_mcp_refuses_one_key_in_both_lists() {
    // tehas stops its server on it: a key's scope must not be a guess.
    let all = format!(
        "INDUSTRY_MCP_KEY_ACME_WEB={MCP_KEY}\nINDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB={MCP_KEY}\n"
    );
    let e = with_mcp("", &all, "acme-web", true, true).unwrap_err();
    assert!(e.contains("INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB"), "{e}");
    assert!(!e.contains(MCP_KEY), "{e}");
}

fn concierge_of(name: &str, managed: bool) -> settings::Concierge {
    settings::Concierge {
        listen: "0.0.0.0:8491".parse().unwrap(),
        url: "https://concierge.example.org".into(),
        address_header: "cf-connecting-ip".into(),
        label: settings::CONCIERGE_LABEL_DEFAULT.into(),
        model: "qwen3.8-flash-next".into(),
        pool: "main".into(),
        limits: settings::Limits::default(),
        factories: [(
            name.to_owned(),
            settings::ConciergeFactory {
                repo: "acme/web".into(),
                dashboard: "https://acme-web.example.org".into(),
                mcp_url: "http://acme-web.example.org/mcp".into(),
                managed,
            },
        )]
        .into(),
    }
}

impl Dirs {
    fn dashboard_key(&self, key: &str) {
        let shared = self.secrets.join(SHARED);
        std::fs::write(
            &shared,
            format!("INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB={key}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn create_turns_the_server_on_for_a_concierge_factory() {
    let d = Dirs::new();
    d.dashboard_key(DASHBOARD_KEY);
    let mut s = d.release();
    s.concierge = Some(concierge_of("acme-web", true));
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    let env = fake.pushed.borrow()[ENV_AT].clone();
    assert!(
        env.contains(&format!(
            "TEHAS_MCP=1\nTEHAS_MCP_DASHBOARD_KEYS={DASHBOARD_KEY}\n"
        )),
        "{env}"
    );
    assert!(!env.lines().any(|l| l.starts_with("INDUSTRY_")), "{env}");
    assert!(!calls.iter().any(|c| c.contains(DASHBOARD_KEY)));
    assert!(calls.iter().any(|c| c.ends_with(RESTART)), "{calls:#?}");
}

#[test]
fn a_concierge_factory_without_its_key_touches_nothing() {
    let d = Dirs::new();
    let mut s = d.release();
    s.concierge = Some(concierge_of("acme-web", true));
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn a_factory_the_concierge_does_not_manage_is_left_alone() {
    let d = Dirs::new();
    let mut s = d.release();
    s.concierge = Some(concierge_of("acme-web", false));
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let env = fake.pushed.borrow()[ENV_AT].clone();
    assert!(!env.contains("TEHAS_MCP"), "{env}");
    assert!(!fake.calls().iter().any(|c| c.ends_with(ENABLE)));
    assert!(!fake.calls().iter().any(|c| c.ends_with(RESTART)));
}

#[test]
fn a_factory_taken_out_of_both_has_its_server_restarted_without_the_keys() {
    let d = Dirs::new();
    d.mcp_key(MCP_KEY);
    let s = d.release();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let env = fake.pushed.borrow()[ENV_AT].clone();
    assert!(!env.contains(MCP_KEY), "{env}");
    assert!(fake.calls().iter().any(|c| c.ends_with(TRY_RESTART)));
}

#[test]
fn a_factory_outside_the_chat_is_left_as_its_tokens_say() {
    let d = Dirs::new();
    d.mcp_key(MCP_KEY);
    let mut s = d.release();
    s.workshop = Some(chat_of(&["acme-api"]));
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let env = fake.pushed.borrow()[ENV_AT].clone();
    assert!(!env.contains("TEHAS_MCP"), "{env}");
    assert!(!fake.calls().iter().any(|c| c.ends_with(ENABLE)));
    assert!(!fake.calls().iter().any(|c| c.ends_with(RESTART)));
}

// --- A refused setup puts the previous files back ---------------------------

const CONFIG: &str = "/home/tehas/.config/tehas";
const LIVE_ENV: &str = "/home/tehas/.config/tehas/instance/instance.env";
const REFUSED: &str =
    "TEHAS_MILLWRIGHT_LOGIN is not valid: expected one GitHub login (see instance.env)";

fn setup_line() -> String {
    format!(
        "incus exec acme-web --cwd /home/tehas --env XDG_RUNTIME_DIR=/run/user/1001 \
         --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
         -- runuser -u tehas -- /home/tehas/tehas/current/bin/tehas setup"
    )
}

/// A factory made before: the user is there, tehas at the tag, and the files
/// an earlier create left.
fn running_factory() -> Fake {
    let fake = Fake::default();
    fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
    fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
    fake.file(LIVE_ENV, "TEHAS_REPO=acme/web\n# the one that works\n");
    fake.file(&format!("{CONFIG}/instance/models.json"), MODELS);
    fake.file(&format!("{CONFIG}/instance/settings.json"), "{}\n");
    fake.file(&format!("{CONFIG}/env"), "GH_TOKEN=ghp_the_old_one\n");
    fake.file(
        &format!("{CONFIG}/instance-dir"),
        &format!("{CONFIG}/instance\n"),
    );
    fake
}

#[test]
fn a_refused_setup_puts_the_previous_files_back_byte_for_byte() {
    let d = Dirs::new();
    let fake = running_factory();
    let before = fake.files_under(CONFIG);
    fake.answer_err(&setup_line(), 78, REFUSED);
    let mut said = Vec::new();
    let e = create(
        &fake,
        &d.release(),
        &d.repo,
        &d.secrets,
        "acme-web",
        &mut |l: &str| said.push(l.to_owned()),
    )
    .unwrap_err();
    assert!(
        e.starts_with(&format!("tehas setup: exit 78: {REFUSED}")),
        "{e}"
    );
    assert!(e.contains("previous files are back"), "{e}");
    assert_eq!(
        fake.files_under(CONFIG),
        before,
        "the files tehas accepted last, and nothing kept beside them"
    );
    assert!(
        fake.pushed.borrow()[&format!("acme-web{LIVE_ENV}")].contains("TEHAS_CONTROL_ISSUE"),
        "the new one was pushed before setup refused it"
    );
    let calls = fake.calls();
    let setup = calls
        .iter()
        .position(|c| c.starts_with(&setup_line()))
        .unwrap();
    assert!(
        !calls[setup..]
            .iter()
            .any(|c| c.contains("./install.sh --check")),
        "nothing after setup runs"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.contains(TOKEN) || c.contains("ghp_the_old_one"))
    );
}

#[test]
fn a_refused_setup_of_a_first_create_leaves_no_instance_files() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.answer_err(&setup_line(), 78, REFUSED);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.starts_with(&format!("tehas setup: exit 78: {REFUSED}")),
        "{e}"
    );
    assert!(e.contains("nothing was there before"), "{e}");
    assert!(
        fake.pushed
            .borrow()
            .contains_key(&format!("acme-web{LIVE_ENV}")),
        "pushed, then removed"
    );
    assert_eq!(fake.files_under(CONFIG), [], "nothing half-made is left");
}

#[test]
fn a_successful_create_leaves_no_copies() {
    let d = Dirs::new();
    let fake = running_factory();
    run_create(&fake, &d, &d.release()).unwrap();
    let files = fake.files_under(CONFIG);
    assert!(
        !files.iter().any(|(p, _)| p.contains("industry-kept")),
        "{files:#?}"
    );
    assert!(
        fake.files
            .borrow()
            .keys()
            .all(|p| !p.contains("industry-kept"))
    );
    let live = files.iter().find(|(p, _)| p == LIVE_ENV).unwrap();
    assert!(live.1.contains("TEHAS_TICKET_CONCURRENCY=1"), "the new one");
    let calls = fake.calls();
    let at = |part: &str| {
        calls
            .iter()
            .position(|c| c.contains(part))
            .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
    };
    assert!(
        at("-- cp -a --") < at(&format!("acme-web{LIVE_ENV}")),
        "copied aside before the push"
    );
}

#[test]
fn a_copy_left_from_a_create_that_did_not_finish_stops_before_the_push() {
    let d = Dirs::new();
    let fake = running_factory();
    fake.file(&format!("{CONFIG}/industry-kept/env"), "GH_TOKEN=older\n");
    let before = fake.files_under(CONFIG);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains(&format!("{CONFIG}/industry-kept")), "{e}");
    assert!(
        fake.pushed.borrow().is_empty(),
        "{:#?}",
        fake.pushed.borrow()
    );
    assert_eq!(fake.files_under(CONFIG), before);
}

#[test]
fn a_machine_whose_files_cannot_be_listed_is_not_touched() {
    let d = Dirs::new();
    let fake = running_factory();
    fake.answer_err(
        &format!(
            "ask: incus exec acme-web --cwd /home/tehas --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
             -- runuser -u tehas -- find"
        ),
        1,
        "find: permission denied",
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("permission denied"), "{e}");
    assert!(fake.pushed.borrow().is_empty());
}

#[test]
fn a_failure_after_setup_accepted_the_files_keeps_them() {
    let d = Dirs::new();
    let fake = running_factory();
    fake.answer(
        &format!(
            "incus exec acme-web --cwd /home/tehas/tehas/current --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
             -- runuser -u tehas -- ./install.sh --check"
        ),
        1,
        "",
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert_eq!(e, "install.sh --check: exit 1");
    let files = fake.files_under(CONFIG);
    let live = files.iter().find(|(p, _)| p == LIVE_ENV).unwrap();
    assert!(
        live.1.contains("TEHAS_TICKET_CONCURRENCY=1"),
        "tehas took it"
    );
    assert!(!files.iter().any(|(p, _)| p.contains("industry-kept")));
}

#[test]
fn a_refused_setup_of_an_app_removes_the_key_it_was_given() {
    let d = Dirs::new();
    let fake = running_factory();
    fake.answer_err(&setup_line(), 78, REFUSED);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains(REFUSED), "{e}");
    assert!(
        !fake
            .files
            .borrow()
            .contains_key(&format!("{CONFIG}/github-app.pem.setup")),
        "{:#?}",
        fake.files.borrow()
    );
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.contains("BEGIN") || c.contains(APP_TOKEN))
    );
}

#[test]
fn keeping_and_putting_back_carry_no_secret_in_their_args() {
    let kept = vec!["instance".to_owned(), "env".to_owned()];
    let ids = Ids {
        uid: 1001,
        gid: 1002,
    };
    let steps: Vec<Step> = keep_steps(&machine(), ids, &kept)
        .into_iter()
        .chain(restore_steps(&machine(), ids, &kept))
        .chain(forget_steps(&machine(), ids, &kept))
        .collect();
    assert!(!steps.is_empty());
    for s in &steps {
        assert!(s.env.is_empty() && s.stdin.is_none(), "{}", s.what);
        assert!(
            s.args.iter().any(|a| a == "runuser"),
            "as the factory's user: {}",
            s.what
        );
        assert!(
            !s.args
                .iter()
                .any(|a| a.contains("GH_TOKEN") || a.contains(TOKEN)),
            "{}",
            s.what
        );
    }
}

#[test]
fn create_starts_the_enabled_timers_and_paths_before_the_check() {
    let files = ["instance.env".to_owned()];
    let setup = setup();
    let ids = Ids {
        uid: 1001,
        gid: 1002,
    };
    for (from, mcp) in [
        (checkout(), false),
        (From::Release { setup: &setup }, false),
        (From::Release { setup: &setup }, true),
    ] {
        let mut src = sources(&files, from);
        src.mcp = mcp;
        let steps = install_steps(&machine(), ids, &src);
        let start = steps
            .iter()
            .position(|s| s.what == "start the enabled timers and paths")
            .expect("a start step");
        let check = steps
            .iter()
            .position(|s| s.what == "install.sh --check")
            .unwrap();
        assert!(start < check);
        let l = args(&steps[start]);
        assert!(l.contains("--state=enabled") && l.contains("xargs -r systemctl --user start"));
        assert!(
            l.contains("'tehas-*.timer' 'tehas-*.path' tehas-energy.service tehas-top.service")
        );
        assert!(!l.contains("mcp"), "the MCP unit is not started here: {l}");
    }
}

#[test]
fn create_enables_the_cleaners_timer_before_the_start() {
    let files = ["instance.env".to_owned()];
    let setup = setup();
    let ids = Ids {
        uid: 1001,
        gid: 1002,
    };
    for from in [checkout(), From::Release { setup: &setup }] {
        let src = sources(&files, from);
        let steps = install_steps(&machine(), ids, &src);
        let at = |what: &str| steps.iter().position(|s| s.what == what).unwrap();
        let enable = at("enable the cleaner's timer");
        assert!(enable < at("start the enabled timers and paths"));
        let l = args(&steps[enable]);
        assert!(
            l.ends_with("systemctl --user enable tehas-clean.timer"),
            "{l}"
        );
        assert!(!l.contains("--now"), "the start step starts it: {l}");
    }
}

#[test]
fn the_edge_router_starts_only_where_its_timers_are_enabled() {
    let files = ["instance.env".to_owned()];
    let setup = setup();
    let ids = Ids {
        uid: 1001,
        gid: 1002,
    };
    let steps = install_steps(
        &machine(),
        ids,
        &sources(&files, From::Release { setup: &setup }),
    );
    let at = |what: &str| steps.iter().position(|s| s.what == what).unwrap();
    let router = at("start the edge router where it is wanted");
    assert!(at("start the enabled timers and paths") < router);
    assert!(router < at("install.sh --check"));
    let script = steps[router].args.last().unwrap();
    let (gate, start) = script.split_once("|| exit 0;").expect("a gate");
    assert!(gate.contains("is-enabled -q tehas-protolab.timer tehas-preview.timer"));
    assert!(start.contains(". /home/tehas/tehas/env.sh"), "{start}");
    assert!(
        start.contains("docker compose -f /home/tehas/tehas/edge/router.compose.yaml up -d"),
        "{start}"
    );
    assert!(!start.contains("--force-recreate"), "a running one stays");
}

const IDS: Ids = Ids {
    uid: 1001,
    gid: 1002,
};

#[test]
fn an_empty_machine_table_adds_nothing() {
    let none = settings::FactoryMachine::default();
    assert!(machine_extra_steps(&machine(), IDS, &none).is_empty());
}

#[test]
fn packages_are_installed_once_and_never_upgraded() {
    let extra = settings::FactoryMachine {
        packages: vec!["sqlite3".into(), "zstd".into()],
        ssh_keys: Vec::new(),
    };
    let steps = machine_extra_steps(&machine(), IDS, &extra);
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        order,
        [
            "refresh the package index",
            "install the factory's packages"
        ]
    );
    let there = ["exec", "acme-web", "--", "dpkg", "-s", "sqlite3", "zstd"].map(str::to_owned);
    for s in &steps {
        assert_eq!(s.unless.as_deref(), Some(&there[..]), "{}", s.what);
    }
    assert!(
        args(&steps[1]).ends_with(
            "-- env DEBIAN_FRONTEND=noninteractive apt-get install -y -q -- sqlite3 zstd"
        ),
        "{}",
        args(&steps[1])
    );
    assert!(!steps.iter().any(|s| args(s).contains("upgrade")));
}

#[test]
fn keys_make_the_machine_offer_ssh_for_the_factory_user_alone() {
    let key = "ssh-ed25519 AAAA millwright";
    let extra = settings::FactoryMachine {
        packages: vec!["sqlite3".into()],
        ssh_keys: vec![key.into()],
    };
    let steps = machine_extra_steps(&machine(), IDS, &extra);
    let step = |what: &str| steps.iter().find(|s| s.what == what).unwrap();
    assert!(
        args(step("install the factory's packages")).ends_with("-- sqlite3 openssh-server"),
        "sshd comes with the keys"
    );
    let rules = step("write sshd's rules").stdin.as_deref().unwrap();
    for line in [
        "PasswordAuthentication no",
        "KbdInteractiveAuthentication no",
        "PermitRootLogin no",
        "AllowUsers tehas",
    ] {
        assert!(rules.lines().any(|l| l == line), "{line} in {rules}");
    }
    let keys = step("write the keys that may log in");
    assert_eq!(keys.stdin.as_deref(), Some("ssh-ed25519 AAAA millwright\n"));
    assert!(!args(keys).contains(key), "the keys go on standard input");
    for what in [
        "make ~/.ssh",
        "write the keys that may log in",
        "close the keys file",
    ] {
        assert!(
            args(step(what)).contains("runuser -u tehas --"),
            "root does not write in a directory the user owns: {what}"
        );
    }
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    let at = |what: &str| order.iter().position(|w| *w == what).unwrap();
    assert!(at("install the factory's packages") < at("write sshd's rules"));
    assert!(at("write sshd's rules") < at("check sshd's rules"));
    assert!(at("check sshd's rules") < at("offer SSH"));
    assert!(at("close the keys file") < at("offer SSH"));
    assert_eq!(*order.last().unwrap(), "start sshd with its rules");
}

#[test]
fn openssh_named_in_packages_is_not_named_twice() {
    let extra = settings::FactoryMachine {
        packages: vec!["openssh-server".into()],
        ssh_keys: vec!["ssh-ed25519 AAAA".into()],
    };
    let steps = machine_extra_steps(&machine(), IDS, &extra);
    assert_eq!(args(&steps[1]).matches("openssh-server").count(), 1);
}

/// How a boot is answered when every question about it goes unanswered: the
/// runner itself fails, as the real one does at [`ASK_BOUND`], rather than
/// answering `waiting`.
struct TimesOut;

impl TimesOut {
    fn made_the_user(&self) -> bool {
        false
    }
}

impl Runner for TimesOut {
    fn ask(&self, program: &str, _args: &[String]) -> io::Result<Output> {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("{program}: no answer in {ASK_BOUND:?}"),
        ))
    }

    fn run(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
        unreachable!("a boot that never answers stops before anything runs")
    }

    fn pause(&self, _time: Duration) {}
}

/// A machine's systemd as it boots: each question about its state takes the
/// next answer, and the last answer stays. Everything else exits 0.
struct Booting {
    answers: RefCell<Vec<Output>>,
    calls: RefCell<Vec<String>>,
    paused: RefCell<Duration>,
}

impl Booting {
    fn new(answers: Vec<Output>) -> Booting {
        Booting {
            answers: RefCell::new(answers),
            calls: RefCell::new(Vec::new()),
            paused: RefCell::new(Duration::ZERO),
        }
    }

    fn call(&self, program: &str, args: &[String]) -> Output {
        let line = format!("{program} {}", args.join(" "));
        let state = line.contains("is-system-running");
        self.calls.borrow_mut().push(line);
        if !state {
            return Output {
                status: Some(0),
                ..Output::default()
            };
        }
        let mut answers = self.answers.borrow_mut();
        if answers.len() > 1 {
            answers.remove(0)
        } else {
            answers[0].clone()
        }
    }

    fn polls(&self) -> usize {
        let calls = self.calls.borrow();
        calls
            .iter()
            .filter(|c| c.contains("is-system-running"))
            .count()
    }

    fn made_the_user(&self) -> bool {
        self.calls.borrow().iter().any(|c| c.contains("useradd"))
    }
}

impl Runner for Booting {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.call(program, args))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.call(program, args))
    }

    fn pause(&self, time: Duration) {
        *self.paused.borrow_mut() += time;
    }
}

fn state(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

const NO_BUS: &str =
    "Failed to connect to system scope bus via local transport: No such file or directory";

/// The wait and the steps after it, none of them skipped.
fn after_the_wait() -> Vec<Step> {
    let mut steps = machine_steps(&machine());
    steps.drain(..2);
    for step in &mut steps {
        step.unless = None;
    }
    steps
}

#[test]
fn a_machine_that_never_boots_stops_create_and_says_where_it_is_stuck() {
    let boot = Booting::new(vec![state(1, "initializing\n", "")]);
    let e = run_steps(&boot, &after_the_wait(), &mut |_| {}).unwrap_err();
    assert!(e.contains("acme-web"), "{e}");
    assert!(e.contains("initializing"), "{e}");
    assert!(!boot.made_the_user(), "nothing runs past the wait");
    assert!(
        (100..200).contains(&boot.polls()),
        "{} polls: it gives up, and not at once",
        boot.polls()
    );
    assert!(
        *boot.paused.borrow() >= Duration::from_secs(240),
        "it gives the boot minutes, not a burst of questions"
    );
}

#[test]
fn a_bus_that_is_not_up_yet_is_asked_again() {
    let boot = Booting::new(vec![
        state(1, "", NO_BUS),
        state(1, "starting\n", ""),
        state(0, "running\n", ""),
    ]);
    run_steps(&boot, &after_the_wait(), &mut |_| {}).unwrap();
    assert_eq!(boot.polls(), 3);
    assert!(boot.made_the_user());
}

#[test]
fn a_bus_that_never_comes_up_is_named_in_the_stop() {
    let boot = Booting::new(vec![state(1, "", NO_BUS)]);
    let e = run_steps(&boot, &after_the_wait(), &mut |_| {}).unwrap_err();
    assert!(e.contains("acme-web"), "{e}");
    assert!(e.contains("system scope bus"), "{e}");
    assert!(!boot.made_the_user());
}

#[test]
fn a_degraded_machine_has_booted_and_goes_on() {
    let boot = Booting::new(vec![state(1, "degraded\n", "")]);
    let mut said = Vec::new();
    run_steps(&boot, &after_the_wait(), &mut |l| said.push(l.to_owned())).unwrap();
    assert_eq!(boot.polls(), 1);
    assert!(boot.made_the_user());
    assert!(said.iter().any(|l| l.contains("degraded")), "{said:#?}");
}

#[test]
fn only_running_and_degraded_end_a_boot() {
    assert_eq!(boot_state(&state(0, "running\n", "")), Boot::Done);
    assert_eq!(boot_state(&state(1, "degraded\n", "")), Boot::Degraded);
    for s in [
        "initializing",
        "starting",
        "maintenance",
        "stopping",
        "offline",
        "unknown",
    ] {
        assert_eq!(
            boot_state(&state(1, &format!("{s}\n"), "")),
            Boot::Waiting(s.to_owned())
        );
    }
    assert_eq!(
        boot_state(&state(1, "", "Error: Instance is not running")),
        Boot::Waiting("none, exit 1: Error: Instance is not running".to_owned())
    );
    let killed = Output {
        status: None,
        ..Output::default()
    };
    assert_eq!(
        boot_state(&killed),
        Boot::Waiting("none, ended by a signal".to_owned())
    );
}

#[test]
fn each_question_about_the_boot_is_bounded_too() {
    let steps = machine_steps(&machine());
    assert_eq!(steps[2].program, "timeout");
    assert_eq!(
        args(&steps[2]),
        "--kill-after=2s 20s incus exec acme-web -- systemctl is-system-running"
    );
}

/// A child of this test process still running `program arg`: the direct
/// children, which is where a spawned question lives until it is reaped. The
/// name is split so the `grep` of the probe does not match its own command
/// line. A timed-out question leaves one behind when the wait failed to kill
/// and reap it.
///
/// It counts by hand rather than with `grep -c`: `grep -c` prints its count
/// and exits 1 when the count is zero, and a command that exits 1 is not an
/// answer this runner's caller would trust.
fn still_running(program: &str, arg: &str) -> usize {
    let probe = format!(
        "ps --ppid {pid} -o args= | grep '{head}[{tail}]\\+ {arg}' | wc -l",
        pid = std::process::id(),
        head = &program[..1],
        tail = &program[1..],
    );
    let out = industry::create::System
        .ask("sh", &line(&["-c", &probe]))
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(usize::MAX)
}

/// What `ask` gave, and how long it took to give it.
fn timed(ask: impl FnOnce() -> io::Result<Output>) -> (io::Result<Output>, Duration) {
    let began = Instant::now();
    let answer = ask();
    (answer, began.elapsed())
}

/// Every question without a bound of its own waits [`ASK_BOUND`], no longer,
/// and leaves nothing behind: `ask`, `ask_env` (how a question of a machine
/// reaches the runner, with an environment) and `input`. `sleep` stands for a
/// wedged `incus`, which prints nothing and does not exit on its own; it ends
/// on a timer only past the bound, so the bound is what tells an answer from
/// none, and the bound is what this asserts, on the clock.
///
/// The input is more than a pipe holds, to a child that reads none of it:
/// `tee` of the SSH rules into a wedged `incus exec`, a preseed to a daemon
/// that never came up. `write_all` comes back only when the child has taken
/// the last byte, so a write done on the thread that waits parks there until
/// the child ends of its own accord, and the deadline is never looked at. Past
/// a pipe is what makes the write block at all.
///
/// The three wait the one bound out at once, so the file pays for it once.
/// This process is the parent of every question its tests ask, so each
/// question here sleeps a length no other test asks for: the count of a child
/// left running then sees only its own, and a test still waiting out another
/// question cannot fail this one.
#[test]
fn a_question_that_never_answers_times_out_within_the_bound() {
    let payload = vec![b'x'; 2 * 1024 * 1024 + 7];
    let env = [(ANSWER.0.to_owned(), ANSWER.1.to_owned())];
    std::thread::scope(|s| {
        let waits = [
            (
                "ask",
                "61",
                s.spawn(|| timed(|| industry::create::System.ask("sleep", &line(&["61"])))),
            ),
            (
                "ask_env",
                "62",
                s.spawn(|| {
                    timed(|| industry::create::System.ask_env("sleep", &line(&["62"]), &env))
                }),
            ),
            (
                "input",
                "63",
                s.spawn(|| {
                    timed(|| industry::create::System.input("sleep", &line(&["63"]), &payload))
                }),
            ),
        ];
        for (how, arg, wait) in waits {
            let (answer, spent) = wait.join().unwrap();
            let e = answer.unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{how}: {e}");
            assert!(e.to_string().contains("sleep: no answer in"), "{how}: {e}");
            assert!(
                spent >= ASK_BOUND,
                "{how} gave up before the bound: {spent:?}"
            );
            assert!(
                spent < ASK_SLOP,
                "{how} waited {spent:?}, not {ASK_BOUND:?}"
            );
            assert_eq!(
                still_running("sleep", arg),
                0,
                "{how}: the child was left running"
            );
        }
    });
}

#[test]
fn a_question_of_the_real_runner_is_still_answered() {
    // The bound covers `ask`, `ask_env` and `input`: what they printed before
    // the timeout still comes back, exit status and first line of error
    // among them.
    let out = industry::create::System
        .ask("sh", &line(&["-c", "printf 'one\\ntwo\\n'"]))
        .unwrap();
    assert_eq!(out.status, Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "one\ntwo\n");
    assert!(out.stderr.is_empty());

    let out = industry::create::System
        .ask_env(
            "sh",
            &line(&["-c", "printf '%s' \"$ANSWER\""]),
            &[(ANSWER.0.to_owned(), ANSWER.1.to_owned())],
        )
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "the answer");

    let out = industry::create::System
        .input("cat", &line(&[]), b"a secret\n")
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a secret\n");

    let out = industry::create::System
        .ask("sh", &line(&["-c", "echo no good >&2; exit 3"]))
        .unwrap();
    assert_eq!(out.status, Some(3));
    assert_eq!(out.stderr, "no good");
}

/// `input_within` waits its own bound, not [`ASK_BOUND`]: a shorter one ends
/// the command sooner, and a longer one lets it run past the bound on a
/// question. The warehouse post is the command that needs the longer one.
#[test]
fn input_within_waits_its_own_bound() {
    let short = Duration::from_secs(1);
    let began = Instant::now();
    let e = industry::create::System
        .input_within("sleep", &line(&["65"]), b"", short)
        .unwrap_err();
    let spent = began.elapsed();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    assert!(e.to_string().contains("sleep: no answer in 1s"), "{e}");
    assert!(spent >= short, "it gave up before the bound: {spent:?}");
    assert!(spent < ASK_BOUND, "it waited {spent:?}, not {short:?}");
    assert_eq!(
        still_running("sleep", "65"),
        0,
        "the child was left running"
    );

    let past = ASK_BOUND + Duration::from_secs(2);
    let began = Instant::now();
    let out = industry::create::System
        .input_within(
            "sh",
            &line(&["-c", &format!("sleep {}; cat", past.as_secs())]),
            b"done\n",
            ASK_SLOP + Duration::from_secs(10),
        )
        .unwrap();
    assert!(began.elapsed() >= past, "{:?}", began.elapsed());
    assert_eq!(out.status, Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "done\n");
}

/// The bytes of a question that answered still go, in whole, and the child
/// sees the end of them. `cat` prints what it was given only once its input is
/// over, so a write end left open anywhere in this process — held by the thread
/// that waits as well as by the thread that writes, say — leaves `cat` reading
/// an input that has nothing left to give, and the question is never answered.
/// Past a pipe again, so the write cannot be finished before the child takes
/// it, which is the ordering that matters.
#[test]
fn a_question_given_more_than_a_pipe_holds_is_still_answered() {
    let want = "the whole of a preseed\n".repeat(64 * 1024);
    assert!(want.len() > 1024 * 1024, "only {} bytes", want.len());
    let out = industry::create::System
        .input("cat", &line(&[]), want.as_bytes())
        .unwrap();
    assert_eq!(out.status, Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), want);
}

/// A child that ends without taking what it was given still gives its own
/// answer: `tee` of the SSH rules to an `incus exec` whose instance is gone
/// exits at once, broken pipe and all, and what the create needs is that exit
/// status, not the failure of a write the child never wanted. Reporting the
/// write here would turn a step that failed into a question that could not be
/// asked, and the line a person sees would name the wrong thing.
#[test]
fn a_child_that_ends_without_taking_its_input_still_gives_its_status() {
    let payload = vec![b'x'; 2 * 1024 * 1024 + 7];
    let out = industry::create::System
        .input("sh", &line(&["-c", "exit 3"]), &payload)
        .unwrap();
    assert_eq!(out.status, Some(3), "the child's own answer was lost");
}

#[test]
fn a_boot_whose_question_times_out_stops_with_the_step_and_the_timeout() {
    let boot = TimesOut;
    let mut said = Vec::new();
    let e = run_steps(&boot, &after_the_wait(), &mut |l| said.push(l.to_owned())).unwrap_err();
    assert!(e.contains("wait for systemd"), "{e}");
    assert!(e.contains("acme-web"), "{e}");
    assert!(e.contains("no answer in"), "{e}");
    assert!(
        said.iter().any(|l| l.contains("wait for systemd")),
        "{said:#?}"
    );
    assert!(!boot.made_the_user(), "nothing runs past the wait");
}

#[test]
fn a_question_that_timed_out_counts_as_no_answer() {
    for status in [124, 137] {
        let boot = Booting::new(vec![state(status, "", "")]);
        let e = run_steps(&boot, &after_the_wait(), &mut |_| {}).unwrap_err();
        assert!(e.contains("acme-web"), "{e}");
        assert!(e.contains("no answer"), "{e}");
    }
}

#[test]
fn incus_memory_values_are_read_as_bytes() {
    assert_eq!(memory_bytes("8GiB"), Some(8 << 30));
    assert_eq!(memory_bytes("8192MiB"), Some(8 << 30));
    assert_eq!(memory_bytes("2GB"), Some(2_000_000_000));
    assert_eq!(memory_bytes("1024"), Some(1024));
    assert_eq!(memory_bytes(" 24GiB\n"), Some(24 << 30));
    for unknown in ["", "50%", "GiB", "8 GiB", "8XiB"] {
        assert_eq!(memory_bytes(unknown), None, "{unknown:?}");
    }
}

#[test]
fn the_slice_is_three_quarters_of_the_size() {
    // 75% of 8 GiB, and of 24 GiB, as systemd answers them.
    slice_check("6442450944\n", 8).unwrap();
    slice_check("19327352832", 24).unwrap();
    // systemd rounds to its pages.
    slice_check("6442446848", 8).unwrap();
    // A slice loaded at 16 GiB on a machine given 24: 12 GiB, not 18.
    let e = slice_check("12884901888", 24).unwrap_err();
    assert!(
        e.contains("12.0 GiB") && e.contains("18.0 GiB") && e.contains("24 GiB"),
        "{e}"
    );
    // No ceiling, or no answer, fails closed.
    for odd in ["infinity", "", "[not set]"] {
        assert!(slice_check(odd, 8).is_err(), "{odd:?}");
    }
}

#[test]
fn every_create_lets_systemd_see_the_size() {
    let steps = machine_steps(&machine());
    let reload = steps.last().unwrap();
    assert_eq!(args(reload), "exec acme-web -- systemctl daemon-reload");
    assert!(reload.unless.is_none(), "applied on every run");
}

/// A machine that is there and runs, with the user made.
fn made_machine() -> Fake {
    let fake = Fake::default();
    fake.answer("ask: incus exec acme-web -- id -u tehas", 0, "1001\n");
    fake.answer("ask: incus exec acme-web -- id -g tehas", 0, "1001\n");
    fake
}

#[test]
fn a_running_machine_below_its_size_is_given_it_and_systemd_reloaded() {
    let d = Dirs::new();
    let fake = made_machine();
    fake.answer("ask: incus config get acme-web limits.cpu", 0, "2\n");
    fake.answer("ask: incus config get acme-web limits.memory", 0, "4GiB\n");
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let at = |start: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(start))
            .unwrap_or_else(|| panic!("no {start} in {calls:#?}"))
    };
    let set = at("incus config set acme-web limits.cpu=4 limits.memory=8GiB");
    let reload = at("incus exec acme-web -- systemctl daemon-reload");
    let slice = at("ask: incus exec acme-web -- systemctl show tehas.slice -p MemoryMax --value");
    let timers = calls
        .iter()
        .position(|c| c.contains("start the enabled") || c.contains("list-unit-files"))
        .unwrap();
    assert!(
        set < reload && reload < slice && slice < timers,
        "{calls:#?}"
    );
    assert!(!calls.iter().any(|c| c.starts_with("incus launch")));
}

#[test]
fn a_machine_at_its_size_is_left_as_it_is() {
    let d = Dirs::new();
    let fake = made_machine();
    let said = run_create(&fake, &d, &d.release()).unwrap();
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.starts_with("incus config set")),
        "nothing to set"
    );
    assert!(said.iter().any(|l| l == "the machine is at its size"));
}

#[test]
fn a_running_machine_is_never_given_less_memory() {
    let d = Dirs::new();
    let fake = made_machine();
    fake.answer("ask: incus config get acme-web limits.memory", 0, "16GiB\n");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains("16GiB") && e.contains("industry factory drain acme-web"),
        "{e}"
    );
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.starts_with("incus config set") || c.contains("tehas setup")),
        "stopped before the machine was touched"
    );
}

#[test]
fn a_stopped_machine_is_given_a_smaller_size_before_it_starts() {
    let d = Dirs::new();
    let fake = made_machine();
    fake.answer("ask: incus config get acme-web limits.memory", 0, "16GiB\n");
    fake.answer("ask: incus exec acme-web -- true", 1, "");
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let set = calls
        .iter()
        .position(|c| c.starts_with("incus config set acme-web limits.cpu=4 limits.memory=8GiB"))
        .unwrap();
    let start = calls
        .iter()
        .position(|c| c == "incus start acme-web")
        .unwrap();
    assert!(set < start, "{calls:#?}");
}

#[test]
fn a_limit_that_cannot_be_read_stops_the_create() {
    let d = Dirs::new();
    let fake = made_machine();
    fake.answer_err(
        "ask: incus config get acme-web limits.cpu",
        1,
        "no such key",
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("limits.cpu") && e.contains("no such key"), "{e}");
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.starts_with("incus config set"))
    );
}

#[test]
fn a_slice_behind_the_size_stops_the_create_before_the_timers_start() {
    let d = Dirs::new();
    let fake = made_machine();
    fake.answer(
        "ask: incus exec acme-web -- systemctl show tehas.slice",
        0,
        "4294967296\n",
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("tehas.slice") && e.contains("4.0 GiB"), "{e}");
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.contains("list-unit-files") || c.contains("install.sh --check")),
        "no timer started on a slice behind the size"
    );
}

const RELEASE_CHECK: &str = "--cwd /home/tehas/tehas/current --env XDG_RUNTIME_DIR=/run/user/1001 \
     --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus";

#[test]
fn a_create_over_a_release_whose_check_fails_levels_the_tools_first() {
    let d = Dirs::new();
    let fake = running_factory();
    let check = format!(
        "ask: incus exec acme-web {RELEASE_CHECK} --env {PATH} -- runuser -u tehas -- \
         ./install.sh --check"
    );
    fake.answer(&check, 1, "");
    let said = run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let at = |end: &str| {
        calls
            .iter()
            .rposition(|c| c.starts_with("incus exec acme-web") && c.ends_with(end))
            .unwrap_or_else(|| panic!("{end} not in {calls:#?}"))
    };
    let bootstrap = at("-- runuser -u tehas -- ./bootstrap.sh user");
    assert!(
        calls[bootstrap].contains(RELEASE_CHECK),
        "the new tree's: {}",
        calls[bootstrap]
    );
    let setup = calls
        .iter()
        .position(|c| c.contains("/bin/tehas setup --repo acme/web"))
        .unwrap();
    assert!(setup < bootstrap);
    assert!(bootstrap < at("./install.sh --check"));
    assert!(said.iter().any(|l| l == LEVEL_TOOLS), "{said:?}");
}

#[test]
fn a_create_over_a_release_at_its_pins_does_not_bootstrap() {
    let d = Dirs::new();
    let fake = running_factory();
    let said = run_create(&fake, &d, &d.release()).unwrap();
    assert!(
        !fake.calls().iter().any(|c| c.contains("bootstrap.sh")),
        "{:#?}",
        fake.calls()
    );
    assert!(
        said.contains(&format!("{LEVEL_TOOLS}: already done")),
        "{said:?}"
    );
}

// --- Industry's version in the factory's tokens ------------------------------

#[test]
fn a_factory_is_given_industrys_version_whatever_the_secrets_set() {
    use industry::create::with_industry_version;
    assert_eq!(
        with_industry_version(
            "GH_TOKEN=gh\nTEHAS_INDUSTRY_VERSION=v0.0.1\nTEHAS_MANAGER_VERSION=v0.0.2\n",
            "0.9.4"
        ),
        "GH_TOKEN=gh\n# Set by industry: the industry that runs this factory.\n\
         TEHAS_INDUSTRY_VERSION=v0.9.4\nTEHAS_MANAGER_VERSION=v0.9.4\n",
        "industry's lines alone, under the name before v0.31.0 and the one after"
    );
}

#[test]
fn create_hands_the_factory_industrys_version() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let env = fake.pushed.borrow()[ENV_AT].clone();
    assert!(
        env.ends_with(&format!(
            "TEHAS_INDUSTRY_VERSION=v{0}\nTEHAS_MANAGER_VERSION=v{0}\n",
            env!("CARGO_PKG_VERSION")
        )),
        "{env}"
    );
}

#[test]
fn models_reach_the_pushed_instance_env_and_tehas_setup() {
    let d = Dirs::new();
    let dir = d.repo.join("factories/acme-web");
    std::fs::write(
        dir.join("models.json"),
        r#"{"providers":{"local":{"baseUrl":"https://models.example/v1","apiKey":"$TEHAS_MODEL_KEY_LOCAL","models":[{"id":"small-model"}]},"big":{"baseUrl":"https://big.example/v1","apiKey":"$TEHAS_MODEL_KEY_LOCAL","models":[{"id":"coder"}]}}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("instance.env"),
        "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n",
    )
    .unwrap();
    let mut s = d.release();
    s.factories.get_mut("acme-web").unwrap().models = settings::RoleModels(
        [("default", "coder"), ("ops", "small-model")]
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    );
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    assert!(
        env.contains(
            "# Set by industry from [models].\nPI_ENSEMBLE_SUBAGENT_MODEL=coder\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=big\nPI_ENSEMBLE_MODEL_OPS=small-model\n\
             PI_ENSEMBLE_PROVIDER_OPS=local\n"
        ),
        "{env}"
    );
    assert!(
        env.ends_with("TEHAS_TICKET_CONCURRENCY=1\n"),
        "the size's line stays last: {env}"
    );
    assert!(
        fake.calls()
            .iter()
            .any(|c| c.contains("--provider big --model coder --endpoint https://big.example/v1")),
        "tehas setup is given the default of [models]: {:#?}",
        fake.calls()
    );
}

#[test]
fn an_upgrade_pushes_the_models_lines_too() {
    let text = instance_env(
        &settings::with_lines(
            "TEHAS_REPO=acme/web",
            &[("PI_ENSEMBLE_MODEL_DEVELOPER".to_owned(), "coder".to_owned())],
        ),
        3,
        "v0.30.0",
    )
    .unwrap();
    assert_eq!(
        text,
        "TEHAS_REPO=acme/web\n# Set by industry from [models].\nPI_ENSEMBLE_MODEL_DEVELOPER=coder\n\
         # Set by industry from the factory's size.\nTEHAS_TICKET_CONCURRENCY=3\n"
    );
}

// --- A factory's own app ------------------------------------------------------

/// The ID of a factory's own app in these tests. Its key is the test key too:
/// only the ID tells the two apps apart here.
const FACTORY_APP_ID: u64 = 77;

/// Settings whose factory acts as an app of its own at `tag`, its key in
/// its own layer beside industry's.
fn with_factory_app(d: &Dirs, tag: &str, key: bool) -> settings::Settings {
    let mut s = d.release();
    let f = s.factories.get_mut("acme-web").unwrap();
    f.app = Some(settings::FactoryGithub {
        app_id: FACTORY_APP_ID,
        slug: "acme-web-app".to_owned(),
    });
    f.tag = tag.to_owned();
    let own = if key {
        format!("{}INDUSTRY_FACTORY_APP_KEY={}\n", own_layer(), b64(APP_KEY))
    } else {
        own_layer()
    };
    d.layer("acme-web.env", &own);
    s
}

#[test]
fn the_instance_env_of_a_factory_app_names_industrys_app_as_its_millwright() {
    let text = format!("{ENV}TEHAS_MILLWRIGHT_APP=someone[bot]\n");
    let got = industry::create::with_app_id(&text, 77, Some("acme-industry[bot]"), None);
    assert_eq!(
        got,
        format!(
            "{ENV}# Set by industry: the app it acts as.\nTEHAS_GITHUB_APP_ID=77\n\
             # Set by industry: its millwright, industry's app.\n\
             TEHAS_MILLWRIGHT_APP=acme-industry[bot]\n"
        )
    );
    // Without an app of its own the factory's line goes too: its millwright
    // is the app it acts as.
    let got = industry::create::with_app_id(&text, APP_ID, None, None);
    assert_eq!(got, format!("{ENV}{ID_LINES}"));
}

#[test]
fn create_gives_a_factory_its_own_app_and_industrys_app_as_its_millwright() {
    let d = Dirs::new();
    let s = with_factory_app(&d, "v0.30.0", true);
    // tehas v0.30.0 is already on the machine: nothing is downloaded.
    let fake = fresh_machine();
    run_create(&fake, &d, &s).unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    let ids: Vec<&str> = env
        .lines()
        .filter(|l| l.starts_with("TEHAS_GITHUB_APP_ID=") || l.starts_with("TEHAS_MILLWRIGHT_APP="))
        .collect();
    assert_eq!(
        ids,
        [
            "TEHAS_GITHUB_APP_ID=77",
            "TEHAS_MILLWRIGHT_APP=acme-industry[bot]"
        ],
        "{env}"
    );
    assert!(
        fake.github.lines().iter().any(|c| c == APP_LOGIN),
        "industry's login is looked up"
    );
    let pushed = fake.pushed.borrow();
    let (_, tokens) = pushed
        .iter()
        .find(|(k, _)| k.ends_with(".config/tehas/env"))
        .expect("the tokens");
    for key in ["INDUSTRY_FACTORY_APP_KEY", "INDUSTRY_GITHUB_APP_KEY"] {
        assert!(!tokens.contains(key), "{key} in {tokens}");
    }
}

#[test]
fn a_factory_app_needs_a_tehas_that_trusts_a_second_millwright() {
    let d = Dirs::new();
    let s = with_factory_app(&d, "v0.29.0", true);
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(
        e.contains("tehas v0.29.0 is older than v0.30.0") && e.contains("take [github] out"),
        "{e}"
    );
    assert!(
        fake.calls().is_empty(),
        "nothing touched: {:#?}",
        fake.calls()
    );
}

#[test]
fn a_factory_app_without_its_key_names_the_command_that_sets_it() {
    let d = Dirs::new();
    let s = with_factory_app(&d, "v0.30.0", false);
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(
        e.contains("sudo industry secrets set INDUSTRY_FACTORY_APP_KEY --factory acme-web"),
        "{e}"
    );
    assert!(
        fake.calls().is_empty(),
        "nothing touched: {:#?}",
        fake.calls()
    );
}

#[test]
fn a_factorys_app_key_in_the_shared_layer_is_refused() {
    let d = Dirs::new();
    d.layer(SHARED, "INDUSTRY_FACTORY_APP_KEY=x\n");
    let e = tokens(&d.secrets, &d.repo, "acme-web").unwrap_err();
    assert!(
        e.contains("INDUSTRY_FACTORY_APP_KEY is a factory's own key"),
        "{e}"
    );
}

#[test]
fn a_factory_app_whose_slug_is_not_its_keys_is_refused() {
    let d = Dirs::new();
    let mut s = with_factory_app(&d, "v0.30.0", true);
    if let Some(g) = &mut s.factories.get_mut("acme-web").unwrap().app {
        g.slug = "someone-else".to_owned();
    }
    let fake = fresh_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(
        e.contains("the key in its secrets is of the app acme-web-app[bot]")
            && e.contains("names someone-else[bot]"),
        "{e}"
    );
    assert!(
        fake.calls().is_empty(),
        "nothing touched: {:#?}",
        fake.calls()
    );
}
