//! `industry factory create` on incus, against a fake runner: which
//! commands it runs, what it skips on a second run and where it stops.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use decision::Priority;
use industry::backend::Output;
use industry::create::{
    Boot, From, Ids, InstanceFile, Machine, RELEASE_DIR, RELEASE_KEY, Runner, SHARED, Setup,
    Sources, Step, app_key, boot_state, create, endpoint, factory_tokens, fetch_steps,
    forget_steps, gateway_models, install_steps, instance_env, keep_steps, machine_extra_steps,
    machine_steps, merge_tokens, providers, relay_models, release_files, release_steps,
    restore_steps, run_steps, tokens, with_mcp, write_instance_files,
};

const TOKEN: &str = "ghp_not_a_real_token_0123456789";
/// What tehas requires of an instance, as a factory's instance.env sets it.
const ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
/// The GitHub App a factory acts as, as its instance.env names it.
const APP_ENV: &str = "TEHAS_GITHUB_APP_ID=5452597\nTEHAS_GITHUB_APP_INSTALLATION=174742089\n\
TEHAS_BOT_LOGIN=tehas-app-bot[bot]\n";
/// A key made for these tests alone.
const APP_KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const APP_TOKEN: &str = "ghs_minted_installation_token";
/// How industry asks GitHub for a token of the app's installation.
const MINT: &str = "input: curl -fsS --max-time 30 -X POST -H @- -H Accept: application/vnd.github+json \
                    https://api.github.com/app/installations/174742089/access_tokens";
const MODELS: &str = r#"{"providers":{"local":{"api":"openai-completions","baseUrl":"https://models.example/v1","apiKey":"$TEHAS_MODEL_KEY_LOCAL","models":[{"id":"small-model"}]}}}"#;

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
    /// The fake GitHub publishes releases without an installer.
    no_installer: std::cell::Cell<bool>,
    /// What each single-file push carried, by where it went on the machine.
    pushed: RefCell<BTreeMap<String, String>>,
    /// The machine's files by path, a directory as None: what the pushes
    /// and the factory user's file commands leave there.
    files: RefCell<BTreeMap<String, Option<String>>>,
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
        // The download writes the release's files, as gh would.
        if line.starts_with("gh release download") {
            let dir = Path::new(args.last().unwrap());
            std::fs::create_dir_all(dir)?;
            for f in release_files(&args[2]) {
                if self.no_installer.get() && f.starts_with("install") {
                    continue;
                }
                std::fs::write(dir.join(f), "")?;
            }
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
        Ok(self.answered(line).unwrap_or(Output {
            status: Some(0),
            ..Output::default()
        }))
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl Runner for Fake {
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
        self.reply(&line, args)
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

fn sources<'a>(files: &'a [InstanceFile], from: From<'a>) -> Sources<'a> {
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

/// The [`InstanceFile`]s of these names, as [`instance_files`] chooses them, in
/// a [`Vec`] the test owns: the copy pushed is part of the list now, and a test
/// that names a file names the copy its push reads.
fn instance_files_for(names: &[String]) -> Vec<InstanceFile> {
    names
        .iter()
        .map(|name| InstanceFile {
            from: match name.as_str() {
                "instance.env" => PathBuf::from("/tmp/x/instance.env"),
                "models.json" => PathBuf::from("/repo/factories/acme-web/models.json"),
                _ => PathBuf::from("/repo/factories/acme-web").join(name),
            },
            name: name.clone(),
        })
        .collect()
}

/// What the run writes into a directory of its own before it builds the list,
/// and what removes it again: a scratch directory of this run's own, so a
/// failing assertion leaves nothing under `/tmp`.
struct Work(PathBuf);

impl Work {
    fn new(prefix: &str) -> Work {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Work(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The instance files the run builds for a factory are the list its pushes
/// read, and the list an upgrade's early push builds: one lookup per file
/// names it and chooses the copy that is pushed, so a push cannot read a file
/// that was never there. `models.json` is the case the two used to decide
/// apart, and the one that let a push name a file the settings had seen and the
/// disk no longer held. The whole run's path, the writer included: what the
/// writer returns is what the same factory's files say, and every source it
/// names is a file this machine can read.
#[test]
fn the_instance_list_and_its_sources_come_from_the_same_lookup() {
    let d = Dirs::new();
    let dir = d.repo.join("factories/acme-web");
    let named = |files: &[InstanceFile]| -> Vec<(String, PathBuf)> {
        files
            .iter()
            .map(|f| (f.name.clone(), f.from.clone()))
            .collect()
    };
    let source_of = |files: &[(String, PathBuf)], name: &str| -> PathBuf {
        files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, from)| from.clone())
            .unwrap_or_else(|| panic!("{name} is not named: {files:#?}"))
    };
    // The factory has settings.json as well, so the list is more than the two
    // files industry writes.
    std::fs::write(dir.join("settings.json"), "{}").unwrap();
    // The writer makes what it pushes, at 0600, and a scratch file is made new
    // rather than overwritten: a name the run does not own is refused, not
    // quietly replaced. Each list below is asked of a fresh directory, and its
    // source is reported from the directory that list was built in.
    let listed = |settings: &settings::Settings| {
        let owned = Work::new("industry-list-one");
        let files = named(&write_instance_files(settings, "acme-web", owned.path()).unwrap());
        (files, owned)
    };
    // The factory's files but `factory.toml`, derived from the constant: a
    // fifth file there does not make this test name a list it does not own.
    let factory_files = || {
        settings::FACTORY_FILES
            .into_iter()
            .filter(|n| *n != "factory.toml")
            .map(|n| n.to_owned())
            .collect::<Vec<String>>()
    };

    // A factory with its own models.json: the list names it and points at the
    // factory's copy, and industry's directory is not what is read. The rule is
    // per name, so a new factory file cannot break what this pins.
    let (with_own, own_dir) = listed(&d.settings());
    assert_eq!(
        with_own
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<String>>(),
        factory_files(),
        "every file the factory holds, and nothing else"
    );
    assert_eq!(
        source_of(&with_own, settings::INSTANCE_ENV),
        own_dir.path().join(settings::INSTANCE_ENV),
        "instance.env is the copy industry wrote"
    );
    assert_eq!(
        source_of(&with_own, settings::MODELS),
        dir.join(settings::MODELS),
        "models.json is the factory's own"
    );

    // The file is removed under the settings: the list still names it, because
    // a factory without one gets industry's, and it points at the copy industry
    // writes, never at the path that is gone. A push can only fail to read a
    // file this function has just written itself. A gateway stands in for the
    // models industry offers, as it does on a production run.
    std::fs::remove_file(dir.join(settings::MODELS)).unwrap();
    let mut on_gateway = d.settings();
    on_gateway.gateway = Some(gateway(Some("https://models.example/v1")));
    let (on_industrys, industry_dir) = listed(&on_gateway);
    std::fs::write(dir.join(settings::MODELS), MODELS).unwrap();
    assert_eq!(
        on_industrys
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<String>>(),
        factory_files(),
        "the same names, now read from industry's copy"
    );
    assert_eq!(
        source_of(&on_industrys, settings::MODELS),
        industry_dir.path().join(settings::MODELS),
        "the factory's models.json is gone, so industry's is the source"
    );
    assert!(
        on_industrys.iter().all(|(_, from)| from.is_file()),
        "every source the push reads is there: {on_industrys:#?}"
    );

    // A source that is not a file the machine can read is not named: the one
    // lookup checks what it gives the push. A dangling symlink is that case, and
    // a factory that still has its own `models.json` is asked, so the refusal is
    // the list's and not the writer's own read of a file it is about to copy.
    let real = dir.join("settings.json");
    let target = dir.join("settings-target.json");
    std::fs::write(&target, "{}").unwrap();
    std::fs::remove_file(&real).unwrap();
    std::os::unix::fs::symlink(&target, &real).unwrap();
    std::fs::remove_file(&target).unwrap();
    let (names, _) = listed(&d.settings());
    let names: Vec<String> = names.into_iter().map(|(name, _)| name).collect();
    assert!(
        !names.iter().any(|n| n == "settings.json"),
        "a source that does not resolve is never named: {names:#?}"
    );
    std::fs::write(&real, "{}").unwrap();

    // A scratch name the run does not own is refused, not quietly replaced.
    let planted = Work::new("industry-planted-test");
    std::fs::write(planted.path().join(settings::INSTANCE_ENV), "planted\n").unwrap();
    let e = write_instance_files(&d.settings(), "acme-web", planted.path()).unwrap_err();
    assert!(e.contains("instance.env"), "{e}");

    // The writer, not only the list: the files a run pushes are what it
    // returned, from the same lookup, and each one is a file.
    let staged = Work::new("industry-staged-test");
    let written = write_instance_files(&d.settings(), "acme-web", staged.path()).unwrap();
    assert_eq!(
        named(&written),
        named(&written.clone()),
        "the list the writer returns is the one the same lookup builds"
    );
    assert!(
        written.iter().all(|f| f.from.is_file()),
        "the writer's list names only files it wrote: {written:#?}"
    );
}

/// The writer refuses, before it writes anything the machine would be given,
/// every setting it cannot build a file from. Each refusal is the only thing
/// standing between a drained factory and a push of a file that cannot be
/// written, so each says what is wrong and where. One directory each: a scratch
/// file is made new, so a refusal that got as far as writing would collide with
/// the next.
#[test]
fn the_instance_writer_refuses_a_setting_it_cannot_build_a_file_from() {
    let d = Dirs::new();
    let dir = d.repo.join("factories/acme-web");
    let refused = |settings: &settings::Settings| {
        let owned = Work::new("industry-write-test");
        write_instance_files(settings, "acme-web", owned.path()).unwrap_err()
    };

    // No factory of that name.
    let e = write_instance_files(&d.settings(), "nobody", Work::new("nobody").path()).unwrap_err();
    assert!(e.contains("no factory nobody"), "{e}");

    // A size that is not in industry.toml.
    let mut no_size = d.settings();
    no_size.sizes.clear();
    let e = refused(&no_size);
    assert!(e.contains("acme-web: no size small"), "{e}");

    // A factory on industry's models whose pool has no model server: the run
    // that drains the factory has to be stopped by the function that builds the
    // file for it.
    let mut empty = d.settings();
    empty.gateway = Some(gateway(None));
    std::fs::remove_file(dir.join(settings::MODELS)).unwrap();
    let e = refused(&empty);
    assert!(
        e.contains("its pool has no model server") && e.contains("[pool.main] servers"),
        "{e}"
    );

    // On industry's models with no [gateway] at all: no file can be built.
    let e = refused(&d.settings());
    assert!(
        e.contains("acme-web has no models.json and industry.toml has no [gateway]"),
        "{e}"
    );

    // The repository's instance.env cannot be read.
    std::fs::write(dir.join(settings::MODELS), MODELS).unwrap();
    std::fs::remove_file(dir.join(settings::INSTANCE_ENV)).unwrap();
    let e = refused(&d.settings());
    assert!(e.contains("instance.env"), "{e}");
    std::fs::write(dir.join(settings::INSTANCE_ENV), ENV).unwrap();

    // A name that is not a name cannot steer the directory the files are
    // written in, though the settings are otherwise good.
    // A name that is not a name cannot steer the directory the files are
    // written in, even with a factory entry under it.
    let mut odd = d.settings();
    let factory = odd.factories.remove("acme-web").unwrap();
    odd.factories.insert("a;b".to_owned(), factory);
    let owned = Work::new("industry-name-test");
    let e = write_instance_files(&odd, "a;b", owned.path()).unwrap_err();
    assert!(e.contains("a;b: not a factory name"), "{e}");

    // Nowhere to write: the file it could not make is named.
    let owned = Work::new("industry-nowhere-test");
    let e = write_instance_files(
        &d.settings(),
        "acme-web",
        &owned.path().join("no-such-directory"),
    )
    .unwrap_err();
    assert!(e.contains("instance.env"), "{e}");
}

/// The staged files an early push reads are 0600, as the tokens the install
/// pushes are: `instance.env` is a copy of the repository's and, for a factory
/// on industry's models, `models.json` carries the factory's reference to the
/// gateway's key. And the directory a run makes for itself is gone when the run
/// ends, so a leak of those bytes cannot become the normal state.
#[test]
fn the_staged_instance_files_are_the_runs_own_and_its_own_to_remove() {
    let d = Dirs::new();
    std::fs::remove_file(d.repo.join("factories/acme-web/models.json")).unwrap();
    let mut s = d.settings();
    s.gateway = Some(gateway(Some("https://models.example/v1")));
    let staged = Work::new("industry-staged-mode-test");
    let written = write_instance_files(&s, "acme-web", staged.path()).unwrap();
    assert!(
        written.iter().any(|f| f.name == settings::MODELS),
        "industry's models for a factory without its own: {written:#?}"
    );
    for file in written.iter().map(|f| f.from.as_path()) {
        let mode = std::fs::metadata(file).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode,
            0o600,
            "{} at 0{mode:o}: only the owner",
            file.display()
        );
    }

    // The directory a run makes for itself is removed with it. The name is
    // known before the value goes, as the assertion is about the path.
    let made = scratch_dir("industry-run-scratch-test");
    assert!(made.exists(), "the run made its own directory");
    drop_scratch(made.clone());
    assert!(!made.exists(), "and removed it: {made:?} left behind");
}

/// A directory made the way the run makes its own, kept only to check that
/// removing it at the end of a run is not inert. `Scratch` is private, so the
/// recipe is repeated here and the check is on the path it names.
fn scratch_dir(prefix: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "{prefix}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(dir.join(settings::INSTANCE_ENV), "TEHAS_REPO=acme/web\n").unwrap();
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode & 0o077, 0, "a directory only its owner enters");
    dir
}

/// The other half of [`scratch_dir`]: what a dropped run does with it.
fn drop_scratch(dir: PathBuf) {
    std::fs::remove_dir_all(&dir).unwrap();
}

fn checkout<'a>() -> From<'a> {
    From::Checkout {
        platform: Path::new("/tmp/x/platform"),
        replace: false,
    }
}

fn setup() -> Setup {
    Setup {
        instance: settings::Instance {
            repo: "acme/web".to_owned(),
            control: 1,
            labellers: vec!["alice".to_owned(), "bob".to_owned()],
            provider: "local".to_owned(),
            model: "small-model".to_owned(),
            app: None,
        },
        endpoint: "https://models.example/v1".to_owned(),
        app_key: None,
    }
}

#[test]
fn the_install_puts_files_in_place_then_runs_tehas_own_commands() {
    let files = instance_files_for(&["instance.env".to_owned(), "models.json".to_owned()]);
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
    let tail = &order[order.len() - 6..];
    assert_eq!(
        tail,
        [
            "bootstrap.sh user",
            "bootstrap.sh check",
            "install.sh",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            "install.sh --check"
        ],
        "tehas's order"
    );
    assert!(order.iter().all(|w| !w.contains("factory.toml")));
}

#[test]
fn from_a_release_the_install_puts_files_in_place_then_runs_tehas_setup() {
    let files = instance_files_for(&["instance.env".to_owned(), "models.json".to_owned()]);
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
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            "install.sh --check",
        ],
        "no checkout, no bootstrap: the installer did that"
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
        args(steps.last().unwrap()),
        format!(
            "exec acme-web --cwd /home/tehas/tehas/current --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
             -- runuser -u tehas -- ./install.sh --check"
        )
    );
}

#[test]
fn the_release_is_downloaded_with_the_bots_token_in_the_environment_and_its_installer_checked() {
    let steps = fetch_steps(
        "tehas-app/tehas",
        "v0.10.0",
        Path::new("/tmp/x/tehas-release"),
        Path::new("/tmp/x/minisign.pub"),
        Some(TOKEN),
    );
    assert_eq!(steps[0].program, "gh");
    assert_eq!(
        args(&steps[0]),
        "release download v0.10.0 -R tehas-app/tehas -p tehas-v0.10.0-linux-x86_64.tar.gz* \
         -p install -p install.minisig -D /tmp/x/tehas-release"
    );
    assert_eq!(steps[0].env, [("GH_TOKEN".to_owned(), TOKEN.to_owned())]);
    assert_eq!(steps[1].program, "minisign");
    assert_eq!(
        args(&steps[1]),
        "-q -V -p /tmp/x/minisign.pub -m /tmp/x/tehas-release/install \
         -x /tmp/x/tehas-release/install.minisig"
    );
    assert!(steps[1].env.is_empty());
    let without = fetch_steps(
        "acme/tehas",
        "v0.10.0",
        Path::new("/d"),
        Path::new("/k"),
        None,
    );
    assert!(
        without[0].env.is_empty(),
        "gh's own login when there is no token"
    );
    assert!(
        RELEASE_KEY.starts_with("untrusted comment: minisign public key FE1F47199BDF1A8A\n"),
        "tehas's release key, by its fingerprint"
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
    root: PathBuf,
    repo: PathBuf,
    secrets: PathBuf,
}

impl Dirs {
    fn new() -> Dirs {
        static N: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "industry-create-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("repo");
        let secrets = root.join("secrets");
        let dir = repo.join("factories/acme-web");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        std::fs::write(dir.join("factory.toml"), "").unwrap();
        std::fs::write(dir.join("instance.env"), ENV).unwrap();
        std::fs::write(dir.join("models.json"), MODELS).unwrap();
        let env = secrets.join("acme-web.env");
        std::fs::write(&env, format!("GH_TOKEN={TOKEN}\n")).unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
        Dirs {
            root,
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
                    name: "acme-web".to_owned(),
                    dir: self.repo.join("factories/acme-web"),
                    tag: "v0.8.0".to_owned(),
                    pool: "main".to_owned(),
                    size: "small".to_owned(),
                    priority: Priority::Normal,
                    machine: settings::FactoryMachine::default(),
                    budget: settings::Budget::default(),
                },
            )]),
            gateway: None,
            millwright: None,
            chat: None,
            concierge: None,
        }
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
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
            .starts_with("git clone --quiet --branch v0.8.0 -- git@github.com:janit/tehas.git "),
        "{}",
        calls[0]
    );
    let last = calls.last().unwrap();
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
    assert_eq!(ran.last().unwrap(), "install.sh --check");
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
        format!("GH_TOKEN={TOKEN}\n"),
        "the factory's own alone"
    );
    let shared = d.secrets.join(SHARED);
    std::fs::write(&shared, "GH_TOKEN=shared\nTEHAS_MODEL_KEY_MAIN=m\n").unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        tokens(&d.secrets, &d.repo, "acme-web").unwrap(),
        format!("TEHAS_MODEL_KEY_MAIN=m\nGH_TOKEN={TOKEN}\n"),
        "the factory's own over the shared"
    );
    assert_eq!(
        tokens(&d.secrets, &d.repo, "other").unwrap(),
        "GH_TOKEN=shared\nTEHAS_MODEL_KEY_MAIN=m\n",
        "the shared alone"
    );
}

#[test]
fn the_tokens_files_are_private_and_outside_the_repository() {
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

#[test]
fn instance_env_gets_the_size_concurrency_last() {
    assert_eq!(
        instance_env("TEHAS_REPO=acme/web", 3),
        "TEHAS_REPO=acme/web\n# Set by industry from the factory's size.\n\
         TEHAS_TICKET_CONCURRENCY=3\n"
    );
    assert_eq!(
        instance_env("", 1),
        "# Set by industry from the factory's size.\nTEHAS_TICKET_CONCURRENCY=1\n"
    );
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
    assert!(calls.last().unwrap().ends_with("./install.sh --check"));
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

/// What industry pushes as a factory's `models.json` is what it rewrote and
/// nothing else. Industry's own file is a setting, and the loader that refuses
/// a credential in one is not on the upgrade's path, so a member that survived
/// there by any route is dropped here rather than carried to the machine: a
/// header, a token, any word that is not the endpoint, the key or the models.
#[test]
fn industrys_models_carry_no_member_industry_did_not_write() {
    let models = r#"{"providers":{"fleet":{"api":"openai-completions",
        "baseUrl":"https://llm.example/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN",
        "headers":{"Authorization":"Bearer FLEET-WIDE-SECRET","xApiKey":"abc123"},
        "accessToken":"gibberish","backupBaseUrl":"https://b/v1",
        "models":[{"id":"m"}]}},"other":"kept"}"#;
    let out: serde_json::Value =
        serde_json::from_str(&gateway_models(models, "http://192.0.2.1:8480", "main").unwrap())
            .unwrap();
    let fleet = &out["providers"]["fleet"];
    let kept: Vec<&str> = fleet
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.as_str())
        .collect();
    assert_eq!(
        kept,
        ["models", "baseUrl", "apiKey"],
        "the three members industry writes, and nothing that could hold a secret"
    );
    assert_eq!(fleet["baseUrl"], "http://192.0.2.1:8480/main/v1");
    assert_eq!(fleet["apiKey"], "$TEHAS_MODEL_KEY_FLEET");
    assert_eq!(fleet["models"][0]["id"], "m");
    // The top of the file is not a provider's and is left as it is: only the
    // members of a provider, which is where a credential could ride, are cut.
    assert_eq!(out["other"], "kept");
    // A relay's file, the other user of the same rewrite, keeps the word the
    // relay replaces.
    let relayed: serde_json::Value =
        serde_json::from_str(&relay_models(models, "http://127.0.0.1:1", "main").unwrap()).unwrap();
    assert_eq!(relayed["providers"]["fleet"]["apiKey"], "relay");
    assert!(
        relayed["providers"]["fleet"]
            .get("headers")
            .is_none_or(|h| h.is_null()),
        "no header on the relay's file either"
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
            url: "http://192.0.2.9/v1".to_owned(),
            token_env: None,
        }],
    )])
}

/// Industry's gateway, serving its pool when `server` names one: what a
/// factory on industry's models is pointed at.
fn gateway(server: Option<&str>) -> settings::Gateway {
    settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: BTreeMap::from([(
            "main".to_owned(),
            server
                .into_iter()
                .map(|url| settings::Server {
                    url: url.to_owned(),
                    token_env: None,
                })
                .collect(),
        )]),
        models: r#"{"providers":{"local":{"models":[{"id":"m"}]}}}"#.to_owned(),
    }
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
    fake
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
    let download = find(
        "gh release download v0.8.0 -R tehas-app/tehas -p tehas-v0.8.0-linux-x86_64.tar.gz* -p install -p install.minisig -D ",
    );
    let check = find("minisign -q -V -p ");
    let launch = find("incus launch");
    let push = find("incus file push --recursive ");
    let install = find(&format!(
        "incus exec acme-web -- sh {RELEASE_DIR}/install --version v0.8.0 --from {RELEASE_DIR} tehas"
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
        download < check && check < launch && launch < push && push < install && install < setup,
        "download and check here, then the machine, then the release and the installer on it, then setup: {calls:#?}"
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
    assert_eq!(
        fake.envs.borrow()[&calls[download]],
        [("GH_TOKEN".to_owned(), TOKEN.to_owned())],
        "the bot's token reaches gh in its environment"
    );
    assert!(
        !calls.iter().any(|c| c.contains(TOKEN)),
        "never on a command line"
    );
    assert!(!calls.iter().any(|c| c.starts_with("git clone")));
    assert!(
        !calls.iter().any(|c| c.contains("bootstrap.sh")),
        "the installer runs it"
    );
    assert!(
        calls.last().unwrap().ends_with(
            "--cwd /home/tehas/tehas/current --env XDG_RUNTIME_DIR=/run/user/1001 \
        --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env "
                .to_owned()
                .trim_end()
        ) || calls
            .last()
            .unwrap()
            .ends_with("runuser -u tehas -- ./install.sh --check"),
        "{}",
        calls.last().unwrap()
    );
    assert_eq!(said.last().unwrap(), "install.sh --check");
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
        said.contains(&"tehas v0.8.0 is installed".to_owned()),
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
    assert!(calls.last().unwrap().ends_with("./install.sh --check"));
}

#[test]
fn a_release_without_an_installer_touches_no_machine() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.no_installer.set(true);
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

fn app() -> settings::GithubApp {
    settings::GithubApp {
        id: 5452597,
        installation: 174742089,
        login: "tehas-app-bot[bot]".to_owned(),
    }
}

fn b64(text: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(text)
}

impl Dirs {
    /// The factory names the app, and the shared secrets hold `key` as its
    /// key, beside the factory's own tokens.
    fn with_app(&self, key: &str) {
        let dir = self.repo.join("factories/acme-web");
        std::fs::write(dir.join("instance.env"), format!("{ENV}{APP_ENV}")).unwrap();
        let shared = self.secrets.join(SHARED);
        std::fs::write(&shared, format!("{}={key}\n", github_app::KEY)).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn setup_is_given_the_app_and_where_its_key_is() {
    let mut s = setup();
    s.instance.app = Some(app());
    s.app_key = Some("/home/tehas/.config/tehas/github-app.pem.setup".to_owned());
    let args = s.args().join(" ");
    assert!(
        args.ends_with(
            "--endpoint https://models.example/v1 --app-id 5452597 \
             --app-installation 174742089 --app-key-file /home/tehas/.config/tehas/github-app.pem.setup"
        ),
        "{args}"
    );
    assert!(!setup().args().iter().any(|a| a.starts_with("--app")));
}

#[test]
fn from_a_release_the_apps_key_is_pushed_for_setup_and_removed_after() {
    let files = instance_files_for(&["instance.env".to_owned()]);
    let mut setup = setup();
    setup.instance.app = Some(app());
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
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            "install.sh --check",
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
    let files = instance_files_for(&["instance.env".to_owned()]);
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
fn the_apps_key_is_the_base64_of_its_pem_file() {
    let key = |v: &str| app_key(&format!("GH_TOKEN=x\nINDUSTRY_GITHUB_APP_KEY={v}\n"));
    assert_eq!(app_key("GH_TOKEN=x\n").unwrap(), None);
    assert_eq!(key(&b64(APP_KEY)).unwrap().as_deref(), Some(APP_KEY));
    let e = key("not base64!").unwrap_err();
    assert!(e.contains("base64 -w0"), "{e}");
    let e = key(&b64("not a key")).unwrap_err();
    assert!(e.contains("not an RSA private key"), "{e}");
    assert!(
        settings::is_industry_env(github_app::KEY),
        "the key is never pushed to a factory as a variable"
    );
}

#[test]
fn a_factorys_own_app_key_wins_over_the_shared_one() {
    let merged = merge_tokens(
        &format!("INDUSTRY_GITHUB_APP_KEY={}\n", b64("shared")),
        &format!("INDUSTRY_GITHUB_APP_KEY={}\n", b64(APP_KEY)),
    );
    assert_eq!(app_key(&merged).unwrap().as_deref(), Some(APP_KEY));
}

#[test]
fn a_factory_of_an_app_is_downloaded_with_a_minted_token_and_set_up_as_the_app() {
    let d = Dirs::new();
    d.with_app(&b64(APP_KEY));
    let fake = fresh_release_machine();
    fake.answer(MINT, 0, &format!(r#"{{"token":"{APP_TOKEN}"}}"#));
    run_create(&fake, &d, &d.release()).unwrap();
    assert!(
        fake.inputs.borrow()[MINT].starts_with("Authorization: Bearer "),
        "the app's JSON Web Token goes as a bearer on stdin"
    );
    let calls = fake.calls();
    let download = calls
        .iter()
        .find(|c| c.starts_with("gh release download"))
        .unwrap();
    assert_eq!(
        fake.envs.borrow()[download],
        [("GH_TOKEN".to_owned(), APP_TOKEN.to_owned())],
        "the app's token, not the user token in the secrets"
    );
    assert!(
        calls.iter().any(|c| c.contains(
            "tehas setup --repo acme/web --labellers alice --control-issue 1 --provider local \
             --model small-model --endpoint https://models.example/v1 --app-id 5452597 \
             --app-installation 174742089 --app-key-file /home/tehas/.config/tehas/github-app.pem.setup"
        )),
        "{calls:#?}"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.contains(APP_TOKEN) || c.contains(TOKEN)),
        "no token on a command line"
    );
}

#[test]
fn a_factory_of_an_app_gets_no_user_token() {
    assert_eq!(
        industry::create::without_github_token(&format!(
            "GH_TOKEN={TOKEN}\nexport GH_TOKEN={TOKEN}\nTEHAS_MODEL_KEY_LOCAL=k\n"
        )),
        "TEHAS_MODEL_KEY_LOCAL=k\n"
    );
}

#[test]
fn a_factory_of_an_app_without_a_good_key_touches_nothing() {
    let d = Dirs::new();
    d.with_app(&b64(APP_KEY));
    std::fs::remove_file(d.secrets.join(SHARED)).unwrap();
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("names a GitHub App and has no key"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());

    d.with_app(&b64("not a key"));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("not an RSA private key"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn a_mint_that_fails_touches_no_machine() {
    let d = Dirs::new();
    d.with_app(&b64(APP_KEY));
    let fake = fresh_release_machine();
    fake.answer(MINT, 22, "");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("installation 174742089"), "{e}");
    assert!(
        !fake.calls().iter().any(|c| c.starts_with("incus")),
        "{:#?}",
        fake.calls()
    );
}

// --- The MCP server of a factory in [chat] -----------------------------------

const MCP_KEY: &str = "mcpkey0123456789abcdefghijklmnopqrstuv";

fn chat_of(factories: &[&str]) -> settings::Chat {
    settings::Chat {
        listen: "127.0.0.1:8490".parse().unwrap(),
        factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        pass_minutes: 10,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        app_id: 1,
        installation: 2,
        login: "acme-chat[bot]".to_owned(),
        model: "m".to_owned(),
        pool: "main".to_owned(),
        url: None,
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

#[test]
fn a_chat_factory_gets_the_switch_and_industrys_key_in_its_tokens() {
    let all = format!("GH_TOKEN=gh\nINDUSTRY_MCP_KEY_ACME_WEB={MCP_KEY}\n");
    assert_eq!(
        with_mcp(
            "GH_TOKEN=gh\nTEHAS_MCP=0\nexport TEHAS_MCP_KEYS=\"old\"\n",
            &all,
            "acme-web"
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
    let e = with_mcp("GH_TOKEN=gh\n", "GH_TOKEN=gh\n", "acme-web").unwrap_err();
    assert!(
        e.contains("INDUSTRY_MCP_KEY_ACME_WEB") && e.contains("init"),
        "{e}"
    );
    for bad in [
        "short",
        "has a space 0123456789abcdefghijklmnop",
        "quote\"0123456789abcdefghijklmnopqrstu",
    ] {
        let all = format!("INDUSTRY_MCP_KEY_ACME_WEB={bad}\n");
        let e = with_mcp("", &all, "acme-web").unwrap_err();
        assert!(
            e.contains("INDUSTRY_MCP_KEY_ACME_WEB") && e.contains("at least 32"),
            "{bad:?}: {e}"
        );
        assert!(!e.contains(bad), "the key is never shown: {e}");
    }
}

#[test]
fn the_install_switches_the_mcp_server_on_last_when_asked() {
    let files = instance_files_for(&["instance.env".to_owned()]);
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
    assert!(!steps.iter().any(|s| s.what.contains("MCP")));
}

#[test]
fn create_switches_a_chat_factorys_mcp_server_on() {
    let d = Dirs::new();
    d.mcp_key(MCP_KEY);
    let mut s = d.release();
    s.chat = Some(chat_of(&["acme-web"]));
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    let env = fake.pushed.borrow()[ENV_AT].clone();
    assert!(
        env.ends_with(&format!("TEHAS_MCP=1\nTEHAS_MCP_KEYS={MCP_KEY}\n")),
        "{env}"
    );
    assert!(!env.contains("INDUSTRY_"), "{env}");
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
        s.chat = Some(chat_of(&["acme-web"]));
        let fake = fresh_release_machine();
        let e = run_create(&fake, &d, &s).unwrap_err();
        assert!(e.contains("INDUSTRY_MCP_KEY_ACME_WEB"), "{e}");
        assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
    }
}

#[test]
fn a_factory_outside_the_chat_is_left_as_its_tokens_say() {
    let d = Dirs::new();
    d.mcp_key(MCP_KEY);
    let mut s = d.release();
    s.chat = Some(chat_of(&["acme-api"]));
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let env = fake.pushed.borrow()[ENV_AT].clone();
    assert!(!env.contains("TEHAS_MCP"), "{env}");
    assert!(!fake.calls().iter().any(|c| c.contains("tehas-mcp")));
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
    d.with_app(&b64(APP_KEY));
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
    let files = instance_files_for(&["instance.env".to_owned()]);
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
fn the_edge_router_starts_only_where_its_timers_are_enabled() {
    let files = instance_files_for(&["instance.env".to_owned()]);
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

#[test]
fn a_question_that_timed_out_counts_as_no_answer() {
    for status in [124, 137] {
        let boot = Booting::new(vec![state(status, "", "")]);
        let e = run_steps(&boot, &after_the_wait(), &mut |_| {}).unwrap_err();
        assert!(e.contains("acme-web"), "{e}");
        assert!(e.contains("no answer"), "{e}");
    }
}
