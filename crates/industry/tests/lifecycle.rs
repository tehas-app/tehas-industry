//! Drain, undrain, upgrade, start, stop and destroy against a fake Incus and
//! a fake factory: what each asks, what it refuses, and that no cycle is
//! stopped.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use industry::backend::{Backend, Output, RUN_TIMEOUT};
use industry::create::Runner;
use industry::lifecycle::{
    DRAIN_WAIT, Machine, Upgrade, destroy, drain, machine, start, stop, undrain, upgrade,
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

/// A timed-out `tehas drain --wait` is no answer, so the drain ends in an
/// error rather than claiming a drain that was never confirmed. The wait
/// must stay under the backend's `RUN_TIMEOUT` with room for the call
/// around it: `the_drain_wait_fits_the_run_timeout` guards it against a
/// future `RUN_TIMEOUT` reduction.
#[tokio::test]
async fn a_drain_whose_call_times_out_is_an_error_not_a_drain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer(
        "tehas@a drain",
        &[out(
            -1,
            "",
            "tehas drain: no answer in time (timed out waiting for --wait)",
        )],
    );
    let mut said = Vec::new();
    let e = drain(&f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap_err();
    assert!(
        e.contains("no answer in time"),
        "the timeout is reported: {e}"
    );
    assert!(
        !said.iter().any(|l| l.contains("drained: no cycle runs")),
        "an unconfirmed drain is never reported as drained: {said:?}"
    );
}

#[test]
fn the_drain_wait_fits_the_run_timeout() {
    // What the timeout leaves over must cover `incus` starting and
    // finishing, `runuser` and tehas's start; the drain was cut off at
    // 15 s of a 20 s timeout (issue #134).
    const HEADROOM: u64 = 10;
    assert_eq!(
        RUN_TIMEOUT,
        Duration::from_secs(20),
        "if the timeout changed, check the drain's headroom below"
    );
    assert!(
        u64::from(DRAIN_WAIT) + HEADROOM <= RUN_TIMEOUT.as_secs(),
        "a {DRAIN_WAIT} s drain wait leaves {} s for the call around it",
        RUN_TIMEOUT.as_secs() - u64::from(DRAIN_WAIT),
    );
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

async fn run_upgrade(f: &Fake, d: &Dirs) -> (Result<(), String>, Vec<String>) {
    run_upgrade_with(f, d, false).await
}

async fn run_upgrade_with(f: &Fake, d: &Dirs, no_drain: bool) -> (Result<(), String>, Vec<String>) {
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
        },
        &mut |l: &str| said.push(l.to_owned()),
    )
    .await;
    (r, said)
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
    d.settings.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: BTreeMap::from([("main".to_owned(), Vec::new())]),
        models: r#"{"providers":{"local":{"models":[{"id":"m"}]}}}"#.to_owned(),
    });
}

#[tokio::test]
async fn upgrade_stops_before_the_drain_on_a_pool_with_no_servers() {
    let mut d = Dirs::release("v0.9.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v0.8.0", "v0.9.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let e = r.unwrap_err();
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
    assert!(r.unwrap_err().contains("quiet weekend"));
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
    let e = r.unwrap_err();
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
    let e = r.unwrap_err();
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
    let e = r.unwrap_err();
    assert!(
        e.contains("tehas update --to v0.9.0") && e.contains("stays drained"),
        "{e}"
    );
    assert!(!f.ran("tehas@a limit clear"));
    assert!(!f.calls().iter().any(|c| c.contains("tehas setup")));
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
    let e = r.unwrap_err();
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
    assert!(r.unwrap_err().contains("from a release"));
    assert!(f.calls().iter().all(|c| !c.contains("git clone")));
}
