//! Drain, undrain, upgrade, start, stop and destroy against a fake Incus and
//! a fake factory: what each asks, what it refuses, and that no cycle is
//! stopped.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use industry::backend::{Backend, Output, RUN_TIMEOUT};
use industry::create::Runner;
use industry::lifecycle::{
    DRAIN_WAIT, Machine, Stop, Upgrade, destroy, drain, machine, start, stop, undrain, upgrade,
};
use serde_json::{Value, json};

const STATUS: &str = include_str!("../../factory-api/tests/fixtures/status.json");

fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

/// Answers by the start of the command line. Several answers for one start
/// are given in turn, the last one again once the rest are used.
#[derive(Default)]
struct Fake {
    answers: Mutex<BTreeMap<String, VecDeque<Output>>>,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn answer(&self, starts: &str, outs: &[Output]) -> &Self {
        self.answers
            .lock()
            .unwrap()
            .insert(starts.to_owned(), outs.iter().cloned().collect());
        self
    }

    fn reply(&self, line: String) -> Output {
        self.calls.lock().unwrap().push(line.clone());
        let mut answers = self.answers.lock().unwrap();
        let Some((_, queue)) = answers
            .iter_mut()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len())
        else {
            return out(0, "", "");
        };
        if queue.len() > 1 {
            queue.pop_front().unwrap()
        } else {
            queue[0].clone()
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn ran(&self, start: &str) -> bool {
        self.calls().iter().any(|c| c.starts_with(start))
    }
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.reply(format!("{program} {}", args.join(" "))))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

impl Backend for Fake {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.reply(format!("tehas@{factory} {}", args.join(" "))))
    }
}

fn state(status: &str) -> Output {
    out(0, &json!({"status": status}).to_string(), "")
}

fn drain_answer(running: &[u64]) -> Output {
    let v = json!({
        "api": 1,
        "drained": running.is_empty(),
        "running": running,
        "limit": {"state": "ok", "cycles": 0, "plan": false, "reason": "draining"},
    });
    out(i32::from(!running.is_empty()), &v.to_string(), "")
}

fn status(limit: Value) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    v["limit"] = limit;
    out(0, &v.to_string(), "")
}

fn drained_limit() -> Value {
    json!({"state": "ok", "cycles": 0, "plan": false})
}

fn limit_shown(json: &str) -> Output {
    out(0, json, "")
}

fn no_limit() -> Output {
    limit_shown(r#"{"api":1,"state":"none"}"#)
}

fn a_drain() -> Output {
    limit_shown(r#"{"api":1,"state":"ok","cycles":0,"plan":false,"reason":"draining"}"#)
}

fn a_persons_limit() -> Output {
    limit_shown(r#"{"api":1,"state":"ok","cycles":1,"plan":false,"reason":"quiet weekend"}"#)
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

const PATH: &str = "PATH=/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

// --- The machine's state ----------------------------------------------------

#[test]
fn the_machine_state_comes_from_incus() {
    let f = Fake::default();
    f.answer("incus query /1.0/instances/a/state", &[state("Running")]);
    assert_eq!(machine(&f, "a"), Ok(Machine::Running));
    f.answer("incus query /1.0/instances/a/state", &[state("Stopped")]);
    assert_eq!(machine(&f, "a"), Ok(Machine::Stopped));
    f.answer(
        "incus query /1.0/instances/a/state",
        &[out(1, "", "Error: Instance not found")],
    );
    assert_eq!(machine(&f, "a"), Ok(Machine::Missing));
}

#[test]
fn an_unclear_machine_state_is_an_error_not_missing() {
    let f = Fake::default();
    f.answer(
        "incus query /1.0/instances/a/state",
        &[out(1, "", "Error: permission denied")],
    );
    assert!(machine(&f, "a").is_err());
    f.answer("incus query /1.0/instances/a/state", &[state("Frozen")]);
    assert!(machine(&f, "a").is_err());
}

// --- Drain ------------------------------------------------------------------

#[tokio::test]
async fn drain_asks_again_until_no_cycle_runs() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer(
        "tehas@a drain",
        &[
            drain_answer(&[12, 14]),
            drain_answer(&[12, 14]),
            drain_answer(&[12]),
            drain_answer(&[]),
        ],
    );
    let mut said = Vec::new();
    drain(&f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    let mut expected = vec!["tehas@a limit --json".to_owned()];
    expected.extend(vec![format!("tehas@a drain --wait {DRAIN_WAIT} --json"); 4]);
    assert_eq!(f.calls(), expected);
    assert_eq!(
        said,
        [
            "draining; waiting for #12, #14 to finish",
            "draining; waiting for #12 to finish",
            "drained: no cycle runs, and none starts until undrain",
        ],
        "said once per change"
    );
}

#[test]
fn the_drain_wait_fits_the_run_timeout() {
    // At 15 s of a 20 s timeout the call was cut off before it answered
    // (#134): the rest must cover `incus`, `runuser` and tehas's start.
    const HEADROOM: Duration = Duration::from_secs(10);
    assert!(Duration::from_secs(u64::from(DRAIN_WAIT)) + HEADROOM <= RUN_TIMEOUT);
}

#[tokio::test]
async fn a_drain_that_fails_stops() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[out(78, "", "tehas: no instance")]);
    let e = drain(&f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("exit 78"), "{e}");
}

#[tokio::test]
async fn drain_does_not_replace_a_persons_limit() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let e = drain(&f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("quiet weekend"), "{e}");
    assert!(!f.ran("tehas@a drain"));
}

// --- Undrain ----------------------------------------------------------------

#[tokio::test]
async fn undrain_clears_only_a_drain() {
    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[out(
            0,
            r#"{"api":1,"state":"ok","cycles":0,"plan":false,"reason":"draining"}"#,
            "",
        )],
    );
    undrain(&f, "a", &mut quiet()).await.unwrap();
    assert!(f.ran("tehas@a limit clear"));

    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[out(
            0,
            r#"{"api":1,"state":"ok","cycles":1,"plan":false,"reason":"quiet weekend"}"#,
            "",
        )],
    );
    let e = undrain(&f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("a person set it"), "{e}");
    assert!(!f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn undrain_leaves_an_expiring_limit_to_the_loop() {
    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[out(
            0,
            r#"{"api":1,"state":"ok","cycles":1,"plan":true,"until":"2026-10-17T14:05:00Z","reason":"industry: room given"}"#,
            "",
        )],
    );
    undrain(&f, "a", &mut quiet()).await.unwrap();
    assert!(!f.ran("tehas@a limit clear"));
}

// --- Start ------------------------------------------------------------------

#[test]
fn start_starts_a_stopped_machine_only() {
    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    start(&f, "a", &mut quiet()).unwrap();
    assert!(f.ran("incus start a"));

    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    start(&f, "a", &mut quiet()).unwrap();
    assert!(!f.ran("incus start"));

    let f = Fake::default();
    f.answer("incus query", &[out(1, "", "Error: Instance not found")]);
    let e = start(&f, "a", &mut quiet()).unwrap_err();
    assert!(e.contains("industry factory create a"), "{e}");
}

// --- Stop (rule 3) ----------------------------------------------------------

#[tokio::test]
async fn stop_stops_a_drained_machine() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a drain --json", &[drain_answer(&[])]);
    stop(&f, &f, "a", &mut quiet()).await.unwrap();
    assert_eq!(f.calls().last().unwrap(), "incus stop a");
}

#[tokio::test]
async fn stop_reads_a_status_that_exits_1() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    let drained = status(drained_limit());
    f.answer(
        "tehas@a status --json",
        &[out(1, &String::from_utf8(drained.stdout).unwrap(), "")],
    );
    f.answer("tehas@a drain --json", &[drain_answer(&[])]);
    stop(&f, &f, "a", &mut quiet()).await.unwrap();
    assert_eq!(f.calls().last().unwrap(), "incus stop a");
}

#[tokio::test]
async fn stop_refuses_a_factory_that_is_not_drained() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    f.answer(
        "tehas@a status --json",
        &[status(
            json!({"state": "ok", "cycles": 0, "plan": false, "until": "2026-10-17T14:05:00Z"}),
        )],
    );
    let e = stop(&f, &f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("industry factory drain a"), "{e}");
    assert!(!f.ran("tehas@a drain"), "stop does not start a drain");
    assert!(!f.ran("incus stop"));
}

#[tokio::test]
async fn stop_refuses_while_a_cycle_runs() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a drain --json", &[drain_answer(&[12])]);
    let e = stop(&f, &f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("#12"), "{e}");
    assert!(!f.ran("incus stop"));
}

#[tokio::test]
async fn stop_refuses_when_the_factory_cannot_say() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    f.answer(
        "tehas@a status --json",
        &[out(78, "", "tehas: no instance")],
    );
    assert!(stop(&f, &f, "a", &mut quiet()).await.is_err());
    assert!(!f.ran("incus stop"));
}

#[tokio::test]
async fn a_stopped_machine_is_left_as_it_is() {
    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    stop(&f, &f, "a", &mut quiet()).await.unwrap();
    assert_eq!(f.calls().len(), 1);
}

// --- Destroy ----------------------------------------------------------------

#[test]
fn destroy_needs_the_disk_named() {
    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    let e = destroy(&f, "a", false, &mut quiet()).unwrap_err();
    assert!(e.contains("--delete-disk"), "{e}");
    assert!(f.calls().is_empty(), "refused before asking anything");
}

#[test]
fn destroy_deletes_only_a_stopped_machine() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    let e = destroy(&f, "a", true, &mut quiet()).unwrap_err();
    assert!(e.contains("industry factory stop a"), "{e}");
    assert!(!f.ran("incus delete"));

    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    destroy(&f, "a", true, &mut quiet()).unwrap();
    assert_eq!(f.calls().last().unwrap(), "incus delete a");

    let f = Fake::default();
    f.answer("incus query", &[out(1, "", "Error: Instance not found")]);
    destroy(&f, "a", true, &mut quiet()).unwrap();
    assert!(!f.ran("incus delete"));
}

// --- Upgrade ----------------------------------------------------------------

/// A repository with one factory at `tag`, and its tokens outside it.
struct Dirs {
    root: PathBuf,
    repo: PathBuf,
    secrets: PathBuf,
    settings: settings::Settings,
}

impl Dirs {
    /// A factory made from a checkout, as the first ones were.
    fn new(tag: &str) -> Dirs {
        Dirs::with(
            tag,
            settings::Source::Checkout {
                platform: "/srv/tehas".to_owned(),
            },
        )
    }

    /// A factory made from a release, the default.
    fn release(tag: &str) -> Dirs {
        Dirs::with(
            tag,
            settings::Source::Release {
                repo: "tehas-app/tehas".to_owned(),
            },
        )
    }

    fn with(tag: &str, source: settings::Source) -> Dirs {
        static N: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "industry-lifecycle-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("repo");
        let secrets = root.join("secrets");
        let dir = repo.join("factories/a");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        // The settings as the checkout holds them: `--tag` has a
        // factory.toml to change, and the command loads them again after it.
        let from = match &source {
            settings::Source::Checkout { platform } => format!("platform = {platform:?}"),
            settings::Source::Release { repo } => format!("release_repo = {repo:?}"),
        };
        std::fs::write(
            repo.join("industry.toml"),
            format!(
                "[backend]\nkind = \"incus\"\nuser = \"tehas\"\n{from}\n\n\
                 [pool.main]\nceiling = 1\nmax_wait = 86400\n\n\
                 [size.small]\ncpus = 4\nmemory_gib = 8\nconcurrency = 1\n"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("factory.toml"), factory_toml(tag)).unwrap();
        std::fs::write(
            dir.join("instance.env"),
            "TEHAS_REPO=acme/a\nTEHAS_CONTROL_ISSUE=7\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("models.json"),
            r#"{"providers":{"local":{"baseUrl":"https://models.example/v1","apiKey":"unused"}}}"#,
        )
        .unwrap();
        let env = secrets.join("a.env");
        std::fs::write(&env, "GH_TOKEN=x\n").unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
        // The key a factory on industry's models is given for each provider
        // of industry's models.json, ready for the cases that put `a` there.
        let shared = secrets.join("industry.env");
        std::fs::write(
            &shared,
            format!(
                "{}=0123456789abcdef0123456789abcdef\n{}=0123456789abcdef0123456789abcdef\n",
                settings::gateway_key_env("a"),
                settings::model_key_env("local"),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o600)).unwrap();
        let settings = settings::Settings {
            backend: settings::Backend::Incus {
                user: "tehas".to_owned(),
                image: settings::IMAGE_DEFAULT.to_owned(),
                source,
            },
            pools: BTreeMap::from([(
                "main".to_owned(),
                settings::Pool {
                    ceiling: 1,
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
                "a".to_owned(),
                settings::Factory {
                    name: "a".to_owned(),
                    dir,
                    tag: tag.to_owned(),
                    pool: "main".to_owned(),
                    size: "small".to_owned(),
                    priority: decision::Priority::Normal,
                    machine: settings::FactoryMachine::default(),
                    budget: settings::Budget::default(),
                },
            )]),
            gateway: None,
            millwright: None,
            chat: None,
            concierge: None,
        };
        Dirs {
            root,
            repo,
            secrets,
            settings,
        }
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// `factories/a/factory.toml`, as the checkout holds it.
fn factory_toml(tag: &str) -> String {
    format!("tag = {tag:?}\npool = \"main\"\nsize = \"small\"\n")
}

impl Dirs {
    /// What `factories/a/factory.toml` says now.
    fn factory(&self) -> String {
        std::fs::read_to_string(self.repo.join("factories/a/factory.toml")).unwrap()
    }
}

/// A runner that records each `incus file push` and reads the file it pushed
/// at once: the scratch directory is gone when the command ends, so a test
/// that wants the bytes can only take them as the push happens. The machine's
/// answers come from the [`Fake`] inside it, which also records every call this
/// one passes on, including the pushes: `run_env` is the shape `run_steps`
/// dispatches a push through, and it is routed to the same recording `ask`.
#[derive(Default)]
struct Pushed {
    inner: Fake,
    /// Every push this runner saw, in the order it saw them.
    files: Mutex<Vec<PushRecord>>,
}

/// One push, seen as it happened: where the bytes went, what they were, and
/// the mode the run left the source at. `from` is kept only for the message of
/// a test that fails, which names the file it could not read.
#[derive(Clone, Debug)]
struct PushRecord {
    to: String,
    text: String,
    /// The mode the run left the file at, before it was pushed.
    mode: u32,
    from: PathBuf,
}

impl Pushed {
    /// The push of the instance's `file` that came before `tehas update --to`,
    /// with the position of the call that made it. The install's own push of
    /// the same file comes later, so only the early one is wanted here, and the
    /// position is what says so: it is returned against the update's own so a
    /// caller can check it.
    fn record_before_update(&self, file: &str) -> (PushRecord, usize) {
        let calls = self.inner.calls();
        let update = calls
            .iter()
            .position(|c| c.contains("tehas update --to"))
            .expect("tehas update ran");
        let held = self.files.lock().unwrap();
        let mut pushes = 0;
        for (at, line) in calls.iter().enumerate().take(update) {
            // Every push is recorded and counted, the `unless` check of a step
            // is not a push and makes no entry, so the k-th push line is the
            // k-th record.
            if !line.starts_with("incus file push ") {
                continue;
            }
            if let Some(record) = held.get(pushes)
                && record.to.ends_with(&format!("/{file}"))
            {
                debug_assert!(at < update, "{file} pushed after the update");
                return (record.clone(), at);
            }
            pushes += 1;
        }
        panic!("{file} was not pushed before the update: {held:#?}")
    }

    /// What `industry` wrote and pushed into the instance as `file`, from
    /// wherever the list named: the copy is gone once the run ends, so this
    /// takes it as the push happens.
    fn prepared(&self, file: &str) -> PushRecord {
        self.record_before_update(file).0
    }

    /// What `industry` pushed to the instance's `file` before it ran
    /// `tehas update --to`: what it held, and where it went.
    fn pushed_before_update(&self, file: &str) -> (String, String) {
        let (record, _) = self.record_before_update(file);
        (record.text, record.to)
    }
}

impl Runner for Pushed {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        if line.starts_with("incus file push ") {
            // `incus file push <from> <name><to> --uid …`: past the program
            // and `file push` come the source and the destination.
            let mut words = line.split_whitespace().skip(3);
            let from = words.next().unwrap();
            let to = words.next().unwrap().to_owned();
            // A source this run did not write is reported as a failed push, as
            // production reports it: a test that expects the run to survive a
            // missing source can only do that if the runner returns rather than
            // panicking, so the exit code and the message stay assertable.
            let text = match std::fs::read_to_string(from) {
                Ok(text) => text,
                Err(e) => return Ok(out(1, "", &format!("{to} from {from}: {e}"))),
            };
            let mode = match std::fs::metadata(from) {
                Ok(m) => m.permissions().mode() & 0o777,
                Err(e) => return Ok(out(1, "", &format!("{from}: {e}"))),
            };
            self.files.lock().unwrap().push(PushRecord {
                to,
                text,
                mode,
                from: PathBuf::from(from),
            });
        }
        self.inner.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    /// `run_steps` pushes through `run_env`, so the recording happens here too:
    /// every push is both recorded and counted, which is what lets
    /// [`Pushed::record_before_update`] pair a push line with its record.
    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let _ = env;
        self.ask(program, args)
    }
}

impl Backend for Pushed {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        Backend::run(&self.inner, factory, args).await
    }
}

fn api(tag: &str) -> Output {
    out(
        0,
        &json!({"api": 1, "tehas": tag, "repo": "acme/a", "features": ["status", "limit", "drain"]})
            .to_string(),
        "",
    )
}

/// A machine that is there, at `from`, and reports `to` once installed.
fn upgradable(from: &str, to: &str) -> Fake {
    let f = Fake::default();
    f.answer("tehas@a api --json", &[api(from), api(to)]);
    f.answer("tehas@a limit --json", &[no_limit(), no_limit(), a_drain()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    f.answer("incus exec a -- id -u tehas", &[out(0, "1001\n", "")]);
    f.answer("incus exec a -- id -g tehas", &[out(0, "1001\n", "")]);
    f
}

async fn run_upgrade(f: &Fake, d: &Dirs) -> (Result<(), Stop>, Vec<String>) {
    run_upgrade_with(f, d, false).await
}

/// The same call with the runner and the backend of `r`, which watches what
/// it is asked to push.
async fn run_with<R>(r: &R, d: &Dirs) -> (Result<(), Stop>, Vec<String>)
where
    R: Runner + Backend,
{
    let mut said = Vec::new();
    let out = upgrade(
        r,
        r,
        &d.settings,
        Upgrade {
            repo: &d.repo,
            secrets: &d.secrets,
            name: "a",
            no_drain: false,
            tag: None,
        },
        &mut |l: &str| said.push(l.to_owned()),
    )
    .await;
    (out, said)
}

async fn run_upgrade_with(f: &Fake, d: &Dirs, no_drain: bool) -> (Result<(), Stop>, Vec<String>) {
    run_at(f, d, no_drain, None).await
}

/// The command with `--tag`.
async fn run_tag(f: &Fake, d: &Dirs, tag: &str) -> (Result<(), Stop>, Vec<String>) {
    run_at(f, d, false, Some(tag)).await
}

async fn run_at(
    f: &Fake,
    d: &Dirs,
    no_drain: bool,
    tag: Option<&str>,
) -> (Result<(), Stop>, Vec<String>) {
    let mut said = Vec::new();
    let r = upgrade(
        f,
        f,
        &d.settings,
        Upgrade {
            repo: &d.repo,
            secrets: &d.secrets,
            name: "a",
            no_drain,
            tag,
        },
        &mut |l: &str| said.push(l.to_owned()),
    )
    .await;
    (r, said)
}

/// The exit code `industry factory upgrade` takes for this outcome, and what
/// it said: 78 for a value industry cannot use, having written nothing, and 1
/// for a factory or its machine that refused.
fn outcome(r: Result<(), Stop>) -> (u8, String) {
    match r {
        Ok(()) => (0, String::new()),
        Err(Stop::Settings(e)) => (78, e),
        Err(Stop::Failed(e)) => (1, e),
    }
}

/// The calls match `steps` in this order, each found by a part of it.
fn in_order(calls: &[String], steps: &[&str]) {
    let mut from = 0;
    for step in steps {
        let at = calls[from..]
            .iter()
            .position(|c| c.contains(step))
            .unwrap_or_else(|| panic!("{step} not after call {from} in {calls:#?}"));
        from += at + 1;
    }
}

/// Factory `a` on industry's models, its pool without a model server.
fn on_an_empty_pool(d: &mut Dirs) {
    std::fs::remove_file(d.repo.join("factories/a/models.json")).unwrap();
    gateway_for_a(&mut d.settings, None);
}

/// The gateway factory `a` is put on when it has no `models.json` of its own,
/// with one model server in its pool when `server` names one.
fn gateway_for_a(settings: &mut settings::Settings, server: Option<&str>) {
    settings.gateway = Some(settings::Gateway {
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
    });
}

#[tokio::test]
async fn upgrade_stops_before_the_drain_on_a_pool_with_no_servers() {
    let mut d = Dirs::release("v0.9.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let Err(Stop::Failed(e)) = r else {
        panic!("a refusal: {r:?}");
    };
    assert!(e.contains("[pool.main] servers"), "{e}");
    let calls = f.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("drain") || c.contains("update")),
        "{calls:#?}"
    );
}

#[tokio::test]
async fn upgrade_without_a_drain_runs_no_setup_so_an_empty_pool_is_no_reason_to_stop() {
    let mut d = Dirs::release("v0.9.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
}

#[tokio::test]
async fn upgrade_at_its_tag_already_has_nothing_to_refuse() {
    let mut d = Dirs::release("v0.8.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v0.8.0", "v0.8.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
}

#[tokio::test]
async fn upgrade_drains_swaps_the_checkout_installs_checks_and_undrains() {
    let d = Dirs::new("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            "git clone --quiet --branch v0.9.0",
            "-- rm -rf -- /home/tehas/tehas-upgrade",
            "incus file push --recursive",
            "-- mv -T /home/tehas/tehas/platform /home/tehas/tehas-upgrade/old",
            "-- mv -T /home/tehas/tehas-upgrade/platform /home/tehas/tehas/platform",
            "./install.sh --check",
            "tehas@a api --json",
            "-- rm -rf -- /home/tehas/tehas-upgrade",
            "tehas@a limit clear",
        ],
    );
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("incus file push --recursive")
                && c.ends_with("a/home/tehas/tehas-upgrade/")),
        "staged beside ~/tehas, not in it: {calls:#?}"
    );
    assert!(said.contains(&"at v0.9.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn upgrade_at_the_tag_already_does_nothing() {
    let d = Dirs::new("v0.8.0");
    let f = upgradable("v0.8.0", "v0.8.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert_eq!(f.calls(), ["tehas@a api --json"]);
    assert_eq!(said, ["already at v0.8.0"]);
}

#[tokio::test]
async fn a_factory_drained_before_stays_drained() {
    let d = Dirs::new("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(!f.ran("tehas@a limit clear"));
    assert!(said.iter().any(|l| l.contains("stays drained")), "{said:?}");
}

#[tokio::test]
async fn upgrade_refuses_a_persons_limit() {
    let d = Dirs::new("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("quiet weekend"), "{e}");
    assert!(!f.ran("tehas@a drain") && !f.ran("git clone"));
}

#[tokio::test]
async fn a_failed_install_leaves_the_factory_drained() {
    let d = Dirs::new("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer(
        &format!(
            "incus exec a --cwd /home/tehas/tehas/platform --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} -- runuser -u tehas -- \
             ./install.sh --check"
        ),
        &[out(1, "", "")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("install.sh --check") && e.contains("stays drained"),
        "{e}"
    );
    assert!(!f.ran("tehas@a limit clear"));
    assert_eq!(
        f.calls()
            .iter()
            .filter(|c| c.contains("rm -rf -- /home/tehas/tehas-upgrade"))
            .count(),
        1,
        "only the clearing before; the old checkout is kept"
    );
}

#[tokio::test]
async fn a_wrong_tag_after_the_install_leaves_the_factory_drained() {
    let d = Dirs::new("v0.9.0");
    let f = upgradable("v0.8.0", "v0.8.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("reports v0.8.0, not v0.9.0"), "{e}");
    assert!(!f.ran("tehas@a limit clear"));
}

// --- Upgrade from a release ---------------------------------------------------

const UPDATE: &str = "incus exec a --cwd /home/tehas --env XDG_RUNTIME_DIR=/run/user/1001 \
    --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus";

#[tokio::test]
async fn upgrade_from_a_release_is_tehas_update_to_then_the_install_again() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            "runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.9.0",
            "/home/tehas/tehas/current/bin/tehas setup --repo acme/a --labellers alice --control-issue 7",
            "--cwd /home/tehas/tehas/current ",
            "tehas@a api --json",
            "tehas@a limit clear",
        ],
    );
    assert!(
        calls
            .iter()
            .any(|c| c.contains("--cwd /home/tehas/tehas/current ")
                && c.ends_with("./install.sh --check")),
        "the install runs from the release: {calls:#?}"
    );
    let update = calls
        .iter()
        .find(|c| c.contains("tehas update --to"))
        .unwrap();
    assert!(
        update.starts_with(UPDATE),
        "as the factory's user, with its units reachable: {update}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("git clone")
            || c.starts_with("gh release download")
            || c.contains("tehas-upgrade")
            || c.contains("/install --version")),
        "tehas downloads and checks the release itself: {calls:#?}"
    );
    assert!(said.contains(&"at v0.9.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn a_failed_tehas_update_leaves_the_factory_drained() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer(
        &format!(
            "{UPDATE} --env {PATH} -- runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.9.0"
        ),
        &[out(1, "", "")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("tehas update --to v0.9.0") && e.contains("stays drained"),
        "{e}"
    );
    assert!(!f.ran("tehas@a limit clear"));
    assert!(!f.calls().iter().any(|c| c.contains("tehas setup")));
}

/// What `industry factory upgrade` pushes into the factory's instance
/// directory on the machine, anywhere in the run.
fn instance_pushes(calls: &[String], file: &str) -> Vec<String> {
    let to = format!("a/home/tehas/.config/tehas/instance/{file} ");
    calls
        .iter()
        .filter(|c| c.starts_with("incus file push /") && c.contains(&to))
        .cloned()
        .collect()
}

/// The same, bounded to the calls before the `tehas update --to` at `update`.
fn instance_pushes_before<'a>(calls: &'a [String], file: &str, update: usize) -> Vec<&'a String> {
    let to = format!("a/home/tehas/.config/tehas/instance/{file} ");
    calls[..update]
        .iter()
        .filter(|c| c.starts_with("incus file push /") && c.contains(&to))
        .collect()
}

/// The `Pushed` runner on the answers an upgrade of `a` needs, with the
/// factory left on industry's models: the gateway in its place and no
/// `models.json` of its own, which is the case whose file industry writes.
fn pushed_on_industrys_models(d: &mut Dirs) -> Pushed {
    std::fs::remove_file(d.repo.join("factories/a/models.json")).unwrap();
    gateway_for_a(&mut d.settings, Some("https://models.example/v1"));
    let f = Pushed::default();
    f.inner
        .answer("tehas@a api --json", &[api("v0.8.0"), api("v0.9.0")]);
    f.inner
        .answer("tehas@a limit --json", &[no_limit(), no_limit(), a_drain()]);
    f.inner.answer("tehas@a drain", &[drain_answer(&[])]);
    f.inner
        .answer("incus exec a -- id -u tehas", &[out(0, "1001\n", "")]);
    f.inner
        .answer("incus exec a -- id -g tehas", &[out(0, "1001\n", "")]);
    f
}

#[tokio::test]
async fn a_release_upgrade_pushes_the_instance_files_before_tehas_update() {
    // The image is built by `tehas update --to`, so the instance files it
    // reads have to be the new ones: the issue's factory built its image on
    // the release default because its `instance.env` went in afterwards.
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    let update = calls
        .iter()
        .position(|c| c.contains("tehas update --to v0.9.0"))
        .expect("tehas update");
    // Once, before the update: this is the push the issue is about, and a run
    // that pushed the file only in the install would leave this empty.
    assert_eq!(
        instance_pushes_before(&calls, "instance.env", update).len(),
        1,
        "instance.env is pushed before the update: {calls:#?}"
    );
    // The install pushes it again afterwards, so a run pushes it twice in
    // total; the ordering asserts below carry which of the two is the early one.
    assert_eq!(
        instance_pushes(&calls, "instance.env").len(),
        2,
        "and the install pushes it again: {calls:#?}"
    );
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            "incus file push ",
            "runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.9.0",
        ],
    );
    let early = calls
        .iter()
        .position(|c| c.contains("instance/instance.env"))
        .expect("instance.env pushed");
    assert!(early < update, "the push is before the update: {calls:#?}");
    assert!(
        !calls[..update]
            .iter()
            .any(|c| c.contains("/home/tehas/.config/tehas/env ")),
        "only the instance, not the tokens: {calls:#?}"
    );
    assert!(
        !calls[..update]
            .iter()
            .any(|c| c.contains("/home/tehas/.config/tehas/instance-dir ")),
        "nor the line naming the instance: {calls:#?}"
    );
}

#[tokio::test]
async fn a_release_upgrade_pushes_industrys_models_before_tehas_update() {
    // The same list the install pushes, industry's `models.json` included,
    // and the file it pushes is industry's own, written for the factory's
    // pool and pointed at the gateway.
    let mut d = Dirs::release("v0.9.0");
    let f = pushed_on_industrys_models(&mut d);
    let (r, _) = run_with(&f, &d).await;
    r.unwrap();
    let (env, _) = f.pushed_before_update("instance.env");
    assert!(
        env.contains("TEHAS_REPO=acme/a") && env.contains("TEHAS_TICKET_CONCURRENCY=1"),
        "the copy with the size's concurrency: {env}"
    );
    // Industry's own file, written for the factory's pool and pointed at the
    // gateway, not the repository's: the factory has no models.json here.
    let (models, _) = f.pushed_before_update("models.json");
    assert!(
        models.contains("http://192.0.2.1:8480/main/v1")
            && models.contains(&format!("${}", settings::model_key_env("local"))),
        "{models}"
    );
}

/// The scratch files an early push reads are the owner's alone, as the tokens
/// the install pushes are: the instance's `instance.env` carries the factory's
/// reference to the gateway's key, and a file the project is about to push is
/// one it holds to the `readable_by_others` gate.
#[tokio::test]
async fn the_early_push_reads_files_only_its_owner_can_read() {
    let mut d = Dirs::release("v0.9.0");
    let f = pushed_on_industrys_models(&mut d);
    let (r, _) = run_with(&f, &d).await;
    r.unwrap();
    for file in ["instance.env", "models.json"] {
        let record = f.prepared(file);
        assert_eq!(
            record.mode,
            0o600,
            "{} written by the run at 0{:o}: only the owner",
            record.from.display(),
            record.mode
        );
    }
}

/// The early push takes only the instance: the tokens, which hold the
/// factory's real model and gateway keys, and the app's private key are the
/// install's to push, after tehas has been moved. The list is pinned whole,
/// names and destinations, so adding one of those to the pre-update window
/// fails here rather than passing silently.
#[tokio::test]
async fn the_early_push_names_only_the_instance_files() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    let update = calls
        .iter()
        .position(|c| c.contains("tehas update --to v0.9.0"))
        .expect("tehas update");
    let instance = "/home/tehas/.config/tehas/instance/";
    let early: Vec<&str> = calls[..update]
        .iter()
        .filter(|c| c.starts_with("incus file push "))
        .map(|c| c.as_str())
        .collect();
    // The factory's files, all of them into the instance, and nothing else.
    // The expected names come from the fixture's own directory, so a factory
    // file added there is pushed here without editing this test.
    let expected: Vec<String> = settings::FACTORY_FILES
        .into_iter()
        .filter(|n| *n != "factory.toml")
        .filter(|n| d.repo.join("factories/a").join(n).is_file())
        .map(|n| n.to_owned())
        .collect();
    assert!(!expected.is_empty(), "the fixture has instance files");
    assert_eq!(
        early.len(),
        expected.len(),
        "the factory's instance files and no more: {early:#?}"
    );
    for name in &expected {
        assert!(
            early
                .iter()
                .any(|c| c.contains(&format!("a{instance}{name} "))),
            "{name} is pushed before the update: {early:#?}"
        );
    }
    for line in &early {
        assert!(
            line.contains(&format!("a{instance}")),
            "a pre-update push goes into the instance: {line}"
        );
    }
    // Named out, so a step for either cannot slip in without failing above.
    for forbidden in [
        "/home/tehas/.config/tehas/env ",
        "github-app.pem",
        "/home/tehas/.config/tehas/instance-dir ",
    ] {
        assert!(
            !calls[..update]
                .iter()
                .any(|c| c.starts_with("incus file push ") && c.contains(forbidden)),
            "the pre-update window never pushes {forbidden}: {calls:#?}"
        );
    }
}

/// A failed push after the drain: the copy made aside is put back, not left in
/// `industry-kept`, because tehas reads the instance on every command and the
/// factory that stays drained must still have the files it ran on. Push 2 of N
/// failing is the case: push 1 has already landed the new file.
#[tokio::test]
async fn a_failed_early_push_puts_the_kept_files_back() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    // The machine has an instance of its own, which the push is replacing.
    f.answer(&list_step(), &[out(0, "instance/instance.env\n", "")]);
    // The first push is allowed and the second is refused: the half-pushed
    // state is what the recovery has to undo.
    f.answer(
        "incus file push ",
        &[
            out(0, "", ""),
            out(1, "", "Error: no such file or directory"),
        ],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("stays drained"), "{e}");
    // The kept files are back in place, as the install's failure says: the
    // message names what was restored.
    assert!(
        e.contains("the previous files are back in place") && e.contains("instance"),
        "the kept files are put back and said: {e}"
    );
    let calls = f.calls();
    let restore = calls
        .iter()
        .position(|c| c.contains("-- mv -t /home/tehas/.config/tehas -- "))
        .expect("the previous files are put back");
    let keep = calls
        .iter()
        .position(|c| c.contains("-- cp -a -- "))
        .expect("the previous files are copied aside");
    assert!(keep < restore, "kept, then put back: {calls:#?}");
    assert!(
        !calls.iter().any(|c| c.contains("tehas update --to")),
        "no update after a push that failed: {calls:#?}"
    );
    assert!(!f.ran("tehas@a limit clear"), "the factory stays drained");
}

#[tokio::test]
async fn a_failed_instance_push_before_tehas_update_leaves_the_factory_drained() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer(
        "incus file push ",
        &[out(1, "", "Error: no such file or directory")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("push instance.env") && e.contains("stays drained"),
        "{e}"
    );
    let calls = f.calls();
    assert!(
        !calls.iter().any(|c| c.contains("tehas update --to")),
        "no update after a push that failed: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("tehas setup")),
        "{calls:#?}"
    );
    assert!(!f.ran("tehas@a limit clear"));
}

/// The command that lists what the factory's `~/.config/tehas` held before
/// this run: the step whose answer names the files a failed push can put back.
fn list_step() -> String {
    format!(
        "incus exec a --cwd /home/tehas --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} \
             -- runuser -u tehas -- find"
    )
}

/// The early push leaves the machine's own instance behind in `industry-kept`,
/// as the install does before it pushes: tehas reads the instance on every
/// command, so a factory left drained by a failed `tehas update` has to have
/// the files it ran on still to hand.
#[tokio::test]
async fn a_release_upgrade_keeps_the_files_it_replaces_before_tehas_update() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    // The machine has an instance of its own, which the push is about to
    // replace: the list of what was there before this run.
    f.answer(&list_step(), &[out(0, "instance/instance.env\n", "")]);
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    // The copy aside comes after the drain and before the first push, which
    // is the only ordering that can put the old files back.
    let push = calls
        .iter()
        .position(|c| c.starts_with("incus file push "))
        .expect("an instance file was pushed");
    let keep = calls
        .iter()
        .position(|c| c.contains("-- cp -a -- "))
        .expect("the previous files are copied aside");
    let drained = calls
        .iter()
        .position(|c| c.contains("tehas@a drain --wait"))
        .expect("the drain ran");
    assert!(
        drained < keep && keep < push,
        "kept after the drain, before the push: {calls:#?}"
    );
    let kept = calls
        .iter()
        .find(|c| c.contains("-- cp -a -- "))
        .expect("the previous files are copied aside");
    assert!(
        kept.contains("/home/tehas/.config/tehas/instance ")
            && kept.contains("/home/tehas/.config/tehas/industry-kept/"),
        "the instance, into the place the install puts back from: {kept}"
    );
}

/// A failed `tehas update` after a successful push: the upgrade stops, the
/// factory stays drained, and what it ran on is still on the machine in the
/// place the install keeps it.
#[tokio::test]
async fn a_failed_tehas_update_after_the_early_push_leaves_the_kept_files() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer(&list_step(), &[out(0, "instance/instance.env\n", "")]);
    f.answer(
        &format!(
            "{UPDATE} --env {PATH} -- runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.9.0"
        ),
        &[out(1, "", "boom")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("tehas update --to v0.9.0") && e.contains("stays drained"),
        "{e}"
    );
    // The steps that ran are recorded by the runner: the drain, the listing,
    // the copy aside and the pushes. The push is named by the copy the listing
    // reported, so the assertion is on the copy aside, which is what the fix
    // adds, and on the machine never having been undrained.
    let calls = f.calls();
    assert!(
        calls.iter().any(|c| c.contains("-- cp -a -- ")),
        "the files it replaced were kept: {calls:#?}"
    );
    assert!(!f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn no_drain_upgrade_sends_no_drain() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, said) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    in_order(&calls, &["tehas update --to v0.9.0", "tehas@a api --json"]);
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("tehas@a drain") || c.contains("tehas@a limit")),
        "no drain, undrain or limit call: {calls:#?}"
    );
    assert!(said.contains(&"at v0.9.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn no_drain_upgrade_leaves_a_persons_limit() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    assert!(!f.ran("tehas@a limit clear") && !f.ran("tehas@a drain"));
}

#[tokio::test]
async fn a_failed_no_drain_upgrade_does_not_claim_a_drain() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer(
        &format!(
            "{UPDATE} --env {PATH} -- runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.9.0"
        ),
        &[out(1, "", "")],
    );
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("tehas update --to v0.9.0"), "{e}");
    assert!(!e.contains("drained"), "{e}");
}

#[tokio::test]
async fn no_drain_upgrade_runs_only_tehas_update() {
    let d = Dirs::release("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    assert!(calls.iter().any(|c| c.contains("tehas update --to v0.9.0")));
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("setup") || c.contains("install.sh")),
        "{calls:#?}"
    );
}

#[tokio::test]
async fn no_drain_upgrade_refuses_a_checkout_source() {
    let d = Dirs::new("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("from a release"), "{e}");
    assert!(f.calls().iter().all(|c| !c.contains("git clone")));
}

// --- Upgrade with --tag -----------------------------------------------------

/// The command's own check of the settings checkout.
fn git_status(repo: &str) -> String {
    format!("git -C {repo} status --porcelain -- factories/a/factory.toml")
}

#[tokio::test]
async fn upgrade_with_a_tag_bumps_factory_toml_before_it_asks_the_machine() {
    let d = Dirs::release("v0.8.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, said) = run_tag(&f, &d, "v0.9.0").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.9.0"), "the file is the key");
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "git -C ",
            "tehas@a api --json",
            "tehas@a drain --wait",
            "tehas update --to v0.9.0",
            "tehas@a api --json",
            "tehas@a limit clear",
        ],
    );
    assert!(
        said.contains(&"factories/a/factory.toml now says v0.9.0".to_owned()),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|l| l.contains("v0.9.0 and is not committed") && l.contains("pull request")),
        "the owner commits the settings change: {said:?}"
    );
}

#[tokio::test]
async fn upgrade_with_a_tag_installs_at_it_even_from_a_checkout() {
    // The machine follows factory.toml: the install clones at the tag the
    // file holds now, not the one the command started with.
    let d = Dirs::new("v0.8.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_tag(&f, &d, "v0.9.0").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.9.0"));
    assert!(
        f.calls()
            .iter()
            .any(|c| c.contains("git clone --quiet --branch v0.9.0")),
        "{:#?}",
        f.calls()
    );
}

#[tokio::test]
async fn an_upgrade_that_bumps_the_tag_and_fails_on_the_machine_says_it_is_not_committed() {
    let d = Dirs::release("v0.8.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer(
        &format!(
            "{UPDATE} --env {PATH} -- runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.9.0"
        ),
        &[out(1, "", "")],
    );
    let (r, said) = run_tag(&f, &d, "v0.9.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("tehas update --to v0.9.0") && e.contains("stays drained"),
        "{e}"
    );
    // The bump stands, so the reminder is said whatever the machine did next.
    assert_eq!(
        said.iter()
            .filter(|l| l.contains("and is not committed"))
            .count(),
        1,
        "said once: {said:?}"
    );
    assert!(
        said.iter()
            .any(|l| l.contains("factories/a/factory.toml now says v0.9.0")
                && l.contains("pull request")),
        "{said:?}"
    );
    assert_eq!(
        d.factory(),
        factory_toml("v0.9.0"),
        "the bump is left for the owner, not rolled back"
    );
}

#[tokio::test]
async fn upgrade_with_a_tag_refuses_a_dirty_factory_toml() {
    let d = Dirs::release("v0.8.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer(
        &git_status(&d.repo.display().to_string()),
        &[out(0, " M factories/a/factory.toml\n", "")],
    );
    let (r, _) = run_tag(&f, &d, "v0.9.0").await;
    let (code, e) = outcome(r);
    // 78, not 1: the command refused a setting it cannot use, before it
    // wrote anything.
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("not committed"), "{e}");
    assert!(
        f.calls()
            .iter()
            .all(|c| !c.starts_with("tehas@a") && !c.starts_with("incus")),
        "nothing touched the machine: {:#?}",
        f.calls()
    );
    assert_eq!(
        d.factory(),
        factory_toml("v0.8.0"),
        "the file is left as it is"
    );
}

#[tokio::test]
async fn upgrade_with_a_tag_refuses_a_checkout_it_cannot_read() {
    let d = Dirs::release("v0.8.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    f.answer(
        &git_status(&d.repo.display().to_string()),
        &[out(128, "", "fatal: not a git repository")],
    );
    let (r, _) = run_tag(&f, &d, "v0.9.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("git status"), "{e}");
    assert_eq!(d.factory(), factory_toml("v0.8.0"));
}

#[tokio::test]
async fn upgrade_refuses_a_tag_that_is_not_a_release_tag() {
    let d = Dirs::release("v0.8.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_tag(&f, &d, "0.9").await;
    let (code, e) = outcome(r);
    // 78, not 1: a flag value industry cannot use is refused before anything
    // is written.
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("release tag"), "{e}");
    assert!(f.calls().is_empty(), "refused before asking anything");
    assert_eq!(d.factory(), factory_toml("v0.8.0"));
}

#[tokio::test]
async fn upgrade_without_a_tag_changes_no_settings() {
    let d = Dirs::new("v0.9.0");
    let f = upgradable("v0.8.0", "v0.9.0");
    run_upgrade(&f, &d).await.0.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.9.0"));
    assert!(
        f.calls().iter().all(|c| !c.starts_with("git -C")),
        "no settings check, no settings change: {:#?}",
        f.calls()
    );
}

/// Run the command itself against the settings of `d`.
fn command(d: &Dirs, tag: &str) -> (i32, String) {
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["factory", "upgrade", "a", "--repo"])
        .arg(&d.repo)
        .arg("--secrets")
        .arg(&d.secrets)
        .arg("--tag")
        .arg(tag)
        .output()
        .expect("the command runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Run `script` in the settings checkout, failing the test when it fails.
fn sh(dir: &Path, script: &str) {
    let out = process::Command::new("bash")
        .arg("-c")
        .arg(script)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_tag_that_is_not_a_release_tag_exits_78_and_writes_nothing() {
    let d = Dirs::release("v0.8.0");
    let (code, err) = command(&d, "0.9");
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("release tag"), "{err}");
    assert_eq!(d.factory(), factory_toml("v0.8.0"), "nothing was written");
}

#[test]
fn an_uncommitted_factory_toml_exits_78_and_writes_nothing() {
    let d = Dirs::release("v0.8.0");
    sh(
        &d.repo,
        "git init -q -b main . && git add factories/a/factory.toml industry.toml \
         && git -c user.name=Test -c user.email=test@example.org commit -qm factory",
    );
    // A person's edit that is not committed yet.
    std::fs::write(
        d.repo.join("factories/a/factory.toml"),
        factory_toml("v0.9.9"),
    )
    .unwrap();
    let (code, err) = command(&d, "v0.9.0");
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("not committed"), "{err}");
    assert_eq!(
        d.factory(),
        factory_toml("v0.9.9"),
        "the edit is left to its author"
    );
}
