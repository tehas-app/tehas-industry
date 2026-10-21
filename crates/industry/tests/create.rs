//! `industry factory create` on incus, against a fake runner: which
//! commands it runs, what it skips on a second run and where it stops.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use decision::Priority;
use industry::backend::Output;
use industry::create::{
    Ids, Machine, Runner, SHARED, Sources, Step, create, factory_tokens, gateway_models,
    install_steps, instance_env, machine_steps, merge_tokens, run_steps, tokens,
};

const TOKEN: &str = "ghp_not_a_real_token_0123456789";

/// Answers by the command line's start; anything else exits 0.
#[derive(Default)]
struct Fake {
    answers: RefCell<BTreeMap<String, Output>>,
    /// Answers that change once a command has run: (that command's
    /// start, the answer's start, the answer).
    after: RefCell<Vec<(String, String, Output)>>,
    calls: RefCell<Vec<String>>,
}

impl Fake {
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
        let now: Vec<(String, Output)> = self
            .after
            .borrow()
            .iter()
            .filter(|(ran, _, _)| line.starts_with(ran.as_str()))
            .map(|(_, starts, out)| (starts.clone(), out.clone()))
            .collect();
        let reply = self.lookup(line);
        for (starts, out) in now {
            self.answers.borrow_mut().insert(starts, out);
        }
        reply
    }

    fn lookup(&self, line: &str) -> io::Result<Output> {
        let answers = self.answers.borrow();
        let found = answers
            .iter()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len());
        Ok(found.map_or(
            Output {
                status: Some(0),
                ..Output::default()
            },
            |(_, o)| o.clone(),
        ))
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
}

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
    assert!(steps[2].wait_only, "a degraded systemd still lets it go on");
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

fn sources<'a>(files: &'a [String]) -> Sources<'a> {
    Sources {
        platform: Path::new("/tmp/x/platform"),
        instance: Path::new("/repo/factories/acme-web"),
        instance_files: files,
        instance_env: Path::new("/tmp/x/instance.env"),
        models: None,
        instance_dir: Path::new("/tmp/x/instance-dir"),
        env: Path::new("/secrets/acme-web.env"),
        replace_platform: false,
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
        &sources(&files),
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
        "exec acme-web --cwd /home/tehas/tehas/platform \
         --env XDG_RUNTIME_DIR=/run/user/1001 \
         --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env PATH=/home/tehas/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
         -- runuser -u tehas -- ./install.sh --check"
    );
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    let tail = &order[order.len() - 5..];
    assert_eq!(
        tail,
        [
            "bootstrap.sh root",
            "bootstrap.sh user",
            "bootstrap.sh check",
            "install.sh",
            "install.sh --check"
        ],
        "tehas's order"
    );
    assert!(order.iter().all(|w| !w.contains("factory.toml")));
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
        std::fs::write(dir.join("instance.env"), "TEHAS_REPO=acme/web\n").unwrap();
        std::fs::write(dir.join("models.json"), "{}").unwrap();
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
        settings::Settings {
            backend: settings::Backend::Incus {
                user: "tehas".to_owned(),
                platform: "git@github.com:janit/tehas.git".to_owned(),
                image: settings::IMAGE_DEFAULT.to_owned(),
            },
            pools: BTreeMap::from([(
                "main".to_owned(),
                settings::Pool {
                    ceiling: 2,
                    max_wait: 86_400,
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
                },
            )]),
            gateway: None,
            millwright: None,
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
    let check = "incus exec acme-web --cwd /home/tehas/tehas/platform --env \
                 XDG_RUNTIME_DIR=/run/user/1001 --env \
                 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env PATH=/home/tehas/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin -- runuser -u tehas -- \
                 ./install.sh --check";
    fake.answer(check, 1, "");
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

// --- Through the model gateway ----------------------------------------------

const GATEWAY_KEY: &str = "gk-0123456789abcdef0123456789abcdef";

#[test]
fn a_factory_never_gets_industrys_own_tokens() {
    let tokens = format!(
        "GH_TOKEN=gh\nINDUSTRY_MODEL_TOKEN_MAIN=real\nINDUSTRY_GATEWAY_KEY_ACME_WEB={GATEWAY_KEY}\n\
         INDUSTRY_GATEWAY_KEY_OTHER={GATEWAY_KEY}x\nTEHAS_MODEL_KEY_MAIN=direct\n"
    );
    assert_eq!(
        factory_tokens(&tokens, "acme-web", true).unwrap(),
        format!("GH_TOKEN=gh\nTEHAS_MODEL_KEY_GATEWAY={GATEWAY_KEY}\n"),
        "through the gateway: its own key, no model token, no other factory's key"
    );
    assert_eq!(
        factory_tokens(&tokens, "acme-web", false).unwrap(),
        "GH_TOKEN=gh\nTEHAS_MODEL_KEY_MAIN=direct\n",
        "with its own models: its model tokens, still nothing of industry's"
    );
}

#[test]
fn a_factory_through_the_gateway_needs_a_good_key() {
    let e = factory_tokens("GH_TOKEN=gh\n", "acme-web", true).unwrap_err();
    assert!(e.contains("INDUSTRY_GATEWAY_KEY_ACME_WEB"), "{e}");
    let e = factory_tokens("INDUSTRY_GATEWAY_KEY_ACME_WEB=short\n", "acme-web", true).unwrap_err();
    assert!(e.contains("at least 32"), "{e}");
}

#[test]
fn industrys_models_point_at_the_gateway_for_the_pool() {
    let models = r#"{"providers":{"fleet":{"api":"openai-completions","baseUrl":"https://llm.example/v1",
        "apiKey":"$TEHAS_MODEL_KEY_MAIN","backupBaseUrl":"https://b/v1","backupApiKey":"$TEHAS_MODEL_KEY_B",
        "models":[{"id":"m"}]}}}"#;
    let out: serde_json::Value =
        serde_json::from_str(&gateway_models(models, "http://10.77.0.1:8480", "main").unwrap())
            .unwrap();
    let fleet = &out["providers"]["fleet"];
    assert_eq!(fleet["baseUrl"], "http://10.77.0.1:8480/main/v1");
    assert_eq!(fleet["apiKey"], "$TEHAS_MODEL_KEY_GATEWAY");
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
        listen: "10.77.0.1:8480".parse().unwrap(),
        url: "http://10.77.0.1:8480".to_owned(),
        records: "/tmp/r.jsonl".into(),
        servers: BTreeMap::new(),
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
