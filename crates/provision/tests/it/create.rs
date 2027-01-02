//! `industry factory create` against a fake runner and the machine port's
//! fake: what it runs and pushes, what it skips on a second run and where it
//! stops.

mod machine_words;
mod put_back;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common;
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{
    Actor, AppFacts, AppMade, At, Credentials, Got, Login, Minted, Outcome, Pool, Reports, Scope,
    SetupCode, SignInCode, SignedIn, Site, WebLink,
};

use decision::Priority;
use provision::Output;
use provision::create::SLICE_MEMORY_MAX;
use provision::create::{
    Act, ActingApp, Boot, FOLLOW_UPS, FOLLOW_UPS_AGAIN, FOLLOW_UPS_REFUSED, From, ISOLATED, Ids,
    InstancePush, LEVEL_TOOLS, Machine, MachineAct, Probe, RELEASE_KEY, RELOAD_BOUND, Runner,
    SHARED, Setup, Sources, Step, USER_BOUND, boot_state, create, cycles_behind, endpoint,
    factory_tokens, factory_trees, forget_steps, grow, install, install_steps, instance_on_machine,
    instance_push_steps, keep_steps, machine_extra_steps, machine_steps, merge_tokens,
    refused_tokens, release_files, release_steps, restore_steps, run_steps, slice_check, tokens,
    upgrade_files, with_mcp,
};
use provision::releases::Causeless;
use provision::{
    Call, Ended, FakeMachines, Fault as MachineFault, Files, GuestCommand, GuestFile, GuestPath,
    HostPath, Keep, LostAs, MachineName, Machines, Op as MachineOp, Owner, Presence, Ran, Refusal,
    Run, Said, Size, Target, Times, UserName, Who, odd,
};

const TOKEN: &str = "ghp_not_a_real_token_0123456789";
/// What tehas requires of an instance, as a factory's instance.env sets it.
const ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
/// The app ID's name before tehas 2.2, the only one tehas 2.1 reads.
const OLD_APP_ID: &str = "TEHAS_GITHUB_APP_ID";
/// A factory's own lines for the app ID and the millwright's app, which
/// industry writes itself.
const OLD_APP_ENV: &str = "TEHAS_GITHUB_APP_ID=77\nTEHAS_MILLWRIGHT_APP=other-app\n";

/// `[adapter].app_id` of the settings these tests use.
const APP_ID: u64 = 5452597;

/// [`APP_ID`] in an upgrade's copy that a 2.1 release reads too, under the
/// name both read.
fn app_2_1() -> ActingApp {
    ActingApp {
        id: APP_ID,
        adapter_app_id: false,
    }
}

/// A key made for these tests alone.
const APP_KEY: &str = include_str!("../../fixtures/test-app-key.pem");
/// The start of every token tehas's fake World mints for the App.
const APP_TOKEN: &str = "minted-";
/// The version of industry an install is given: the binary's, passed in,
/// and no crate's, so a read of a crate's own version fails the tests.
const INDUSTRY_VERSION: &str = "9.8.7";
const MODELS: &str = r#"{"providers":{"local":{"api":"openai-completions","baseUrl":"https://models.example/v1","apiKey":"$TEHAS_MODEL_KEY_LOCAL","models":[{"id":"small-model"}]}}}"#;

/// The end of the line that asks the console of the machine's release for
/// its settings rules.
const RULES_ASKED: &str = "/home/tehas/tehas/current/libexec/console settings rules --json";

/// What answers the console's `settings valid` from what it was given.
type Responder = fn(&[u8]) -> Output;

/// Answers the host's commands by the start of their line, anything else
/// exiting 0, and holds the machine port's fake world: factory acme-web's
/// machine, there and running at its size, 4 CPUs and 8 GiB, with its user
/// and a systemd that sees the size, unless a test says otherwise.
struct Fake {
    answers: RefCell<BTreeMap<String, Output>>,
    calls: RefCell<Vec<String>>,
    /// How many calls the port had been asked at each of `calls`.
    seen: RefCell<Vec<usize>>,
    /// The code host tehas's releases are read from (I4 slice 22b).
    code: Code,
    port: FakeMachines,
    /// What the machine's commands share with the test.
    guest: Arc<Mutex<Guest>>,
    /// The kit's feature words the push is held to: the kit's own with
    /// the upstream's word closed when a test names no list of its own,
    /// the kit's own alone when it names None, and the words of a fixture
    /// when it names some.
    words: RefCell<Option<Vec<&'static str>>>,
    /// The words of the checkout's own `api/features.txt`, which the fake
    /// clone writes into the checkout it makes, when a test says them.
    clone_features: RefCell<Option<Vec<&'static str>>>,
    /// Whether the check of the tarball is kept among the calls, as its
    /// said line with `said ` in front: laws that pin the check before
    /// the first machine call turn it on.
    mark_check: std::cell::Cell<bool>,
    /// The recorded answers of the credential port's fake world: the
    /// group the labeler names, the App of the road and its installation
    /// on the project. The everyday run holds the whole road, as the
    /// ruling of the unit says: the road's calls answer from rows, and
    /// no program of provision opens the App key. A law that wants a
    /// refusal takes the world back and changes a row.
    cred: RefCell<Option<World>>,
    /// The outcome every credential call answers when a law says the
    /// site is down or its budget spent; `None` takes the world.
    cred_refusal: RefCell<Option<Outcome>>,
    /// What the next credential calls answer, one each: a failure with the
    /// cause the row's host names beside it, or the world where it is None.
    /// Past them the world answers.
    cred_fails: RefCell<std::collections::VecDeque<Option<CredFail>>>,
    /// The waits the run asked for: no law waits them.
    pauses: RefCell<Vec<Duration>>,
    /// Whether an interrupt meets the first of them.
    cut_in_pause: std::cell::Cell<bool>,
    /// The opener's own refusal line, when a law scripts the row itself
    /// as missing or its sockets as never stood; `None` opens the world.
    cred_err: RefCell<Option<String>>,
    /// The scripted answers of the labels pass, and its ask log.
    labels: common::Labels,
    /// What the site says of the key of a factory's own app.
    own_app: common::OwnApp,
    /// The credential calls the road was asked, in their order: the
    /// laws that demand the App's facts pin the ask here.
    cred_asks: Arc<Mutex<Vec<String>>>,
    /// The folder of [`Runner::plugin_records`], made when first asked for.
    records: std::sync::OnceLock<testing::TestDir>,
    /// The call of the port that the interrupt met.
    met: std::cell::Cell<Option<usize>>,
    /// What had gone by of the time after the interrupt before that call.
    gone: std::cell::Cell<Duration>,
    /// How many commands the machine answers before it hangs.
    hangs: std::cell::Cell<Option<usize>>,
    /// The interrupt meets the first command that hangs.
    cut_in_hang: std::cell::Cell<bool>,
    /// The Incus project the command names.
    project: std::cell::OnceCell<String>,
}

/// The machine's side of a test: the directories, which the port's file map
/// does not hold, what each run given an input was given, the answers given
/// to commands by their start, and how the release's console checks values.
#[derive(Default)]
struct Guest {
    dirs: BTreeSet<String>,
    inputs: Vec<(String, Vec<u8>)>,
    exits: Vec<(String, Ran)>,
    valid: Option<Responder>,
    /// The command on the machine, by its turn, that an interrupt meets, and
    /// whether the interrupt ends it before it did anything.
    cut: Option<(usize, bool)>,
    /// A command on the files that the interrupt meets has done its work, and
    /// its answer is that a signal ended it.
    unheard: bool,
    turns: usize,
    interrupted: bool,
    /// How long each command on the machine takes: the machine ends one whose
    /// limit there is less.
    pace: Duration,
}

/// `tehas-app/tehas-factory` on tehas's fake site, public as the release
/// repository is by ruling, so a stranger is shown its releases; and a
/// fault every call of one method answers, if any.
struct Code {
    world: World,
    fault: RefCell<Option<(Op, Fault)>>,
    /// How many calls the fault answers, when not every one.
    times: std::cell::Cell<Option<u32>>,
}

impl Default for Code {
    fn default() -> Code {
        Code {
            world: World::new().named("tehas-app/tehas-factory"),
            fault: RefCell::default(),
            times: std::cell::Cell::default(),
        }
    }
}

fn target() -> Target {
    Target::Factory(MachineName::new("acme-web").unwrap())
}

fn tehas() -> UserName {
    UserName::new("tehas").unwrap()
}

const USER_IDS: Ids = Ids {
    uid: 1001,
    gid: 1001,
};

fn ran(code: i32, stdout: &[u8], said: &str) -> Ran {
    Ran {
        ended: Ended::Exit(code),
        stdout: stdout.to_vec(),
        said: said.to_owned(),
    }
}

impl Default for Fake {
    fn default() -> Fake {
        let port = FakeMachines::new();
        let t = target();
        port.machine(&t, Presence::Running)
            .sized(&t, Size::new(4, 8192).unwrap())
            .user(&t, &tehas(), USER_IDS)
            .launches_with(&t, &tehas(), USER_IDS);
        let slice = GuestCommand::new("systemctl", &SLICE_MEMORY_MAX).unwrap();
        port.answer(&t, &Who::Root, &slice, &[ran(0, b"6442450944\n", "")]);
        let guest = Arc::new(Mutex::new(Guest::default()));
        let shared = Arc::clone(&guest);
        let plugins_asked = std::sync::atomic::AtomicBool::new(false);
        port.guest(move |_, run, stdin, files| {
            let mut g = shared.lock().unwrap();
            let line = command_line(run);
            g.turns += 1;
            if run.guest_limit.is_some_and(|limit| limit < g.pace) {
                return Some(Ran {
                    ended: Ended::GuestLimit,
                    ..ran(124, b"", "")
                });
            }
            if let Some((at, ends)) = g.cut
                && at == g.turns
            {
                g.interrupted = true;
                if ends {
                    return Some(ran(143, b"", "ended by a signal"));
                }
            }
            if run.stdin.is_some() {
                g.inputs.push((line.clone(), stdin.to_vec()));
            }
            if let Some((_, r)) = g
                .exits
                .iter()
                .filter(|(start, _)| line.starts_with(start.as_str()))
                .max_by_key(|(start, _)| start.len())
            {
                return Some(r.clone());
            }
            // The question of the direct option reads the machine tree's
            // own `./bootstrap.sh`: the fake does not model it, it runs
            // the very script the create built in a real bash, so the
            // answer can say nothing the shipped script does not say.
            if is_direct_probe(run) {
                let at = run
                    .cwd
                    .as_ref()
                    .map(|cwd| format!("{}/bootstrap.sh", cwd.as_str()));
                let planted = at
                    .as_deref()
                    .and_then(|p| GuestPath::new(p).ok())
                    .and_then(|p| files.get(&p))
                    .cloned();
                let script = run.cmd.args()[1].to_owned();
                return Some(run_probe_script(&script, planted.as_deref()));
            }
            // The release prints its settings rules and takes every value,
            // unless a test answers otherwise.
            if line.ends_with(RULES_ASKED) {
                return Some(ran(0, RULES.as_bytes(), ""));
            }
            // Its instance.env is there once the push has written it.
            if run.cmd.program() == "test" && line.contains("/instance.env") {
                let there = files.keys().any(|f| f.as_str().ends_with("/instance.env"));
                return Some(ran(i32::from(!there), b"", ""));
            }
            // Before its setup it has no settings to answer by, and its one
            // plugin is ready after.
            if line.ends_with(&factory_api::plugin_args().join(" ")) {
                if !plugins_asked.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    return Some(ran(78, b"", "TEHAS_REPO is not set"));
                }
                let row = serde_json::json!({"api": 1, "plugins": [
                    {"name": "notes", "kind": "plugin", "state": "ready"},
                ]});
                return Some(ran(0, row.to_string().as_bytes(), ""));
            }
            if line.ends_with(VALID_ASKED) {
                let out = g.valid.unwrap_or(takes_all)(stdin);
                return Some(ran(out.status.unwrap_or(1), &out.stdout, &out.stderr));
            }
            let heard = |did: Option<Ran>, g: &Guest| match g.cut {
                Some((at, _)) if did.is_some() && g.unheard && at == g.turns => {
                    Some(ran(143, b"", "ended by a signal"))
                }
                _ => did,
            };
            match run.who {
                Who::User { .. } => {
                    let did = file_command(&mut g.dirs, files, run);
                    heard(did, &g)
                }
                // Root's file commands on the adapter upstream's client
                // files, which are root's (#2634).
                Who::Root if command_line(run).contains(" /etc/tehas/") => {
                    let did = file_command(&mut g.dirs, files, run);
                    heard(did, &g)
                }
                // Root makes a fresh directory for the root step, a
                // fresh release directory for the installer, and a fresh
                // staging directory the installer's own `mktemp` unpacks
                // into (tehas-app/tehas-industry#2796): each answer has
                // the shape of the template it was asked with.
                Who::Root if run.cmd.program() == "mktemp" => {
                    let asked = run.cmd.args().last().map(String::as_str).unwrap_or("");
                    let name = if asked.starts_with("/root/tehas-release.") {
                        RELEASE_WORK
                    } else if asked.starts_with("/var/lib/tehas-stage.") {
                        STAGE_WORK
                    } else {
                        WORK
                    };
                    Some(ran(0, format!("{name}\n").as_bytes(), ""))
                }
                Who::Root => None,
            }
        });
        // The factory's `tehas labels` pins every label, the ready one
        // among them, unless a test says otherwise.
        common::factory_labels(&port, 0, "");
        Fake {
            answers: RefCell::default(),
            calls: RefCell::default(),
            seen: RefCell::default(),
            code: Code::default(),
            port,
            guest,
            // The everyday run: the push is held to the kit's words with
            // the upstream's closed, as on a kit that does not list it.
            // The laws of the upstream path name their own words.
            words: RefCell::new(Some(closed_words())),
            clone_features: RefCell::default(),
            mark_check: std::cell::Cell::new(false),
            // The everyday run answers the road's calls from the whole
            // road's rows: the App with every permission the road
            // needs, installed on the project.
            cred: RefCell::new(Some(whole_road())),
            cred_refusal: RefCell::default(),
            cred_err: RefCell::default(),
            cred_fails: RefCell::default(),
            pauses: RefCell::default(),
            cut_in_pause: std::cell::Cell::new(false),
            labels: common::Labels::default(),
            own_app: common::OwnApp::of(OWN_APP_LOGIN),
            cred_asks: Arc::new(Mutex::new(Vec::new())),
            records: std::sync::OnceLock::new(),
            met: std::cell::Cell::default(),
            gone: std::cell::Cell::default(),
            hangs: std::cell::Cell::default(),
            cut_in_hang: std::cell::Cell::default(),
            project: std::cell::OnceCell::default(),
        }
    }
}

/// The project the create laws speak of, and the App of the road they
/// answer with, in the shape a mint answers: the login of a gateway's
/// tokens is the App's own.
const ROAD_REPO: &str = "acme/web";
const ROAD_LOGIN: &str = "acme-industry[bot]";

/// The world of a whole road: the App holds every permission
/// [`ROAD_GRANTS`] needs, and it is installed on the project, so its
/// proof token can be minted.
fn whole_road() -> World {
    use provision::releases::ROAD_GRANTS;
    World::new()
        .named(ROAD_REPO)
        .with_app(ROAD_LOGIN, &ROAD_GRANTS)
        .install(ROAD_REPO, "9876543210")
}

/// The world of a road whose App holds every permission but stands
/// installed on no project: the App arm answers that state as a state,
/// and the facts still carry the account.
fn uninstalled_road() -> World {
    use provision::releases::ROAD_GRANTS;
    World::new()
        .named(ROAD_REPO)
        .with_app(ROAD_LOGIN, &ROAD_GRANTS)
}

/// The credential port of a law that says the site is down or its budget
/// spent: every call answers one outcome. The fake world holds neither.
pub(crate) struct CredRefused {
    pub(crate) o: Outcome,
}

impl Reports for CredRefused {
    fn take_reports(&mut self) -> Got<Vec<tehas_ports::Report>> {
        Err(self.o.clone())
    }
}

impl Credentials for CredRefused {
    fn app(&mut self) -> Got<AppFacts> {
        Err(self.o.clone())
    }

    fn is_group(&mut self, _name: &Login) -> Got<bool> {
        Err(self.o.clone())
    }

    fn mint(&mut self, _scope: Scope) -> Got<Minted> {
        Err(self.o.clone())
    }

    fn signed_in(&mut self, _code: &SignInCode, _back: &WebLink) -> Got<SignedIn> {
        Err(self.o.clone())
    }

    fn app_made(&mut self, _code: &SetupCode) -> Got<AppMade> {
        Err(self.o.clone())
    }
}

/// A failure of a credential call and the cause named beside it.
type CredFail = (Outcome, Option<&'static str>);

/// A row's port whose host names `cause` beside its one outcome.
pub(crate) struct CredCaused(pub(crate) CredRefused, pub(crate) &'static str);

impl Reports for CredCaused {
    fn take_reports(&mut self) -> Got<Vec<tehas_ports::Report>> {
        self.0.take_reports()
    }
}

impl Credentials for CredCaused {
    fn app(&mut self) -> Got<AppFacts> {
        self.0.app()
    }

    fn is_group(&mut self, name: &Login) -> Got<bool> {
        self.0.is_group(name)
    }

    fn mint(&mut self, scope: Scope) -> Got<Minted> {
        self.0.mint(scope)
    }

    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn> {
        self.0.signed_in(code, back)
    }

    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade> {
        self.0.app_made(code)
    }
}

impl provision::releases::RoadPort for CredCaused {
    fn cause(&self) -> Option<&str> {
        Some(self.1)
    }
}

/// The fake world's credential port, logging the road calls it answers,
/// in their order, into the law's shared log.
pub struct CredLogged {
    pub inner: FakeSite,
    pub log: Arc<Mutex<Vec<String>>>,
}

impl Reports for CredLogged {
    fn take_reports(&mut self) -> Got<Vec<tehas_ports::Report>> {
        self.inner.take_reports()
    }
}

impl Credentials for CredLogged {
    fn app(&mut self) -> Got<AppFacts> {
        self.log.lock().unwrap().push("app".to_owned());
        self.inner.app()
    }

    fn is_group(&mut self, name: &Login) -> Got<bool> {
        self.log.lock().unwrap().push("is_group".to_owned());
        self.inner.is_group(name)
    }

    fn mint(&mut self, scope: Scope) -> Got<Minted> {
        self.log.lock().unwrap().push("mint".to_owned());
        self.inner.mint(scope)
    }

    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn> {
        self.log.lock().unwrap().push("signed_in".to_owned());
        self.inner.signed_in(code, back)
    }

    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade> {
        self.log.lock().unwrap().push("app_made".to_owned());
        self.inner.app_made(code)
    }
}

/// A run's command, its program and arguments joined by spaces.
fn command_line(run: &Run) -> String {
    std::iter::once(run.cmd.program())
        .chain(run.cmd.args().iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether this run is the question of the direct option that
/// `create::bootstrap_direct_probe` builds: its script reads the tree's
/// own `./bootstrap.sh`. Nothing else is asked of it: whether it was
/// built the plain way or the inverted one is the script's own business,
/// which the bash below reads, not the fake.
fn is_direct_probe(run: &Run) -> bool {
    run.cmd.program() == "bash"
        && matches!(run.cmd.args(), [flag, script]
            if flag == "-c" && script.contains("f=./bootstrap.sh"))
}

/// Answer a question of the direct option the way the machine would:
/// write the bytes the test planted at the machine's
/// `<cwd>/bootstrap.sh`, if it planted any, into a fresh folder under
/// TMPDIR, run the script there with a real bash, and answer with
/// bash's own exit code. The fake keeps no model of the script: a model
/// could drift from it and pass every law while the script it stands
/// for answers the other way. With the script itself run, every law of
/// the choice drives the bytes that ship.
fn run_probe_script(script: &str, planted: Option<&[u8]>) -> Ran {
    let dir = testing::TestDir::new("provision-direct-probe");
    if let Some(bytes) = planted {
        std::fs::write(dir.join("bootstrap.sh"), bytes).expect("the probe folder takes the file");
    }
    let status = std::process::Command::new("bash")
        .args(["-c", script])
        .current_dir(&dir)
        .status()
        .expect("bash runs the probe script");
    ran(status.code().unwrap_or(1), b"", "")
}

/// The factory user's file commands on the machine, run on its files and
/// the test's directories: what the steps that keep and restore its files
/// run.
fn file_command(dirs: &mut BTreeSet<String>, files: &mut Files, run: &Run) -> Option<Ran> {
    // One map of the machine's paths, a directory as None, as the commands
    // see it; written back after.
    let mut all: BTreeMap<String, Option<Vec<u8>>> = files
        .iter()
        .map(|(p, b)| (p.as_str().to_owned(), Some(b.clone())))
        .chain(dirs.iter().map(|d| (d.clone(), None)))
        .collect();
    let under = |all: &BTreeMap<String, Option<Vec<u8>>>, p: &str| -> Vec<String> {
        let prefix = format!("{p}/");
        all.keys()
            .filter(|k| k.as_str() == p || k.starts_with(&prefix))
            .cloned()
            .collect()
    };
    let base = |p: &str| p.rsplit('/').next().unwrap().to_owned();
    let rest: Vec<&str> = run
        .cmd
        .args()
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "--")
        .collect();
    let answer = match run.cmd.program() {
        "find" => {
            let dir = rest[0];
            let mut seen = BTreeSet::new();
            for k in all.keys() {
                let Some(rel) = k.strip_prefix(&format!("{dir}/")) else {
                    continue;
                };
                let parts: Vec<&str> = rel.split('/').collect();
                for n in 1..=parts.len().min(2) {
                    seen.insert(parts[..n].join("/"));
                }
            }
            let listed: String = seen.into_iter().map(|l| format!("{l}\n")).collect();
            ran(0, listed.as_bytes(), "")
        }
        "mkdir" => {
            let dir = *rest.last().unwrap();
            if !under(&all, dir).is_empty() {
                return Some(ran(1, b"", ""));
            }
            all.insert(dir.to_owned(), None);
            ran(0, b"", "")
        }
        "cp" => {
            let (to, from) = rest[1..].split_last().unwrap();
            for f in from {
                let there = under(&all, f);
                if there.is_empty() {
                    // A folder that a step before made, which holds nothing.
                    all.insert(format!("{to}{}", base(f)), None);
                }
                for k in there {
                    let v = all[&k].clone();
                    let rel = &k[f.len()..];
                    all.insert(format!("{to}{}{rel}", base(f)), v);
                }
            }
            ran(0, b"", "")
        }
        "mv" => {
            let to = rest[1];
            for f in &rest[2..] {
                for k in under(&all, f) {
                    let v = all.remove(&k).unwrap();
                    let rel = &k[f.len()..];
                    all.insert(format!("{to}/{}{rel}", base(f)), v);
                }
            }
            ran(0, b"", "")
        }
        "rm" => {
            for f in &rest[1..] {
                for k in under(&all, f) {
                    all.remove(&k);
                }
            }
            ran(0, b"", "")
        }
        "sh" if rest[1] == provision::create::KEYS_GONE_SH => {
            all.retain(|p, _| !common::key_goes(run.cmd.args(), p));
            ran(0, b"", "")
        }
        "sh" if rest[1] == provision::create::LEFT_SH => {
            let left = rest[3..].iter().position(|p| !under(&all, p).is_empty());
            ran(left.map_or(0, |n| 11 + i32::try_from(n).unwrap()), b"", "")
        }
        "sh" if rest[1] == provision::create::MOVE_BACK_SH => {
            let (from, to) = (rest[3], rest[4]);
            let mut gone = Vec::new();
            for n in &rest[5..] {
                let there = under(&all, &format!("{from}/{n}"));
                if there.is_empty() && under(&all, &format!("{to}/{n}")).is_empty() {
                    gone.push(*n);
                }
                for k in there {
                    let v = all.remove(&k).unwrap();
                    all.insert(format!("{to}{}", &k[from.len()..]), v);
                }
            }
            let said = format!("in neither place: {}", gone.join(" "));
            ran(i32::from(!gone.is_empty()), b"", &said)
        }
        "sh" if rest[1] == provision::create::EMPTY_GONE_SH => {
            let dir = rest[3];
            if under(&all, dir).len() > 1 {
                return Some(ran(1, b"", ""));
            }
            all.remove(dir);
            ran(0, b"", "")
        }
        "rmdir" => {
            let dir = rest[0];
            if under(&all, dir).len() > 1 {
                return Some(ran(1, b"", ""));
            }
            all.remove(dir);
            ran(0, b"", "")
        }
        _ => return None,
    };
    files.clear();
    dirs.clear();
    for (p, v) in all {
        match v {
            Some(bytes) => {
                files.insert(GuestPath::new(&p).unwrap(), bytes);
            }
            None => {
                dirs.insert(p);
            }
        }
    }
    Some(answer)
}

/// A run on machine `on` as these tests show it: `port exec <on>[ in
/// <cwd>][ as <user>][ with input]: <command>`.
fn exec_text(on: &str, run: &Run) -> String {
    let mut at = format!("port exec {on}");
    if let Some(cwd) = &run.cwd {
        at.push_str(&format!(" in {}", cwd.as_str()));
    }
    if let Who::User { name, .. } = &run.who {
        at.push_str(&format!(" as {}", name.as_str()));
    }
    if run.stdin.is_some() {
        at.push_str(" with input");
    }
    format!("{at}: {}", command_line(run))
}

/// A file's owner as these tests show it: `<user>:<group>`.
fn owner_text(owner: &Owner) -> String {
    match owner {
        Owner::Root => "root:root".to_owned(),
        Owner::User(u) => format!("{0}:{0}", u.as_str()),
        Owner::Group(g) => format!("root:{}", g.as_str()),
    }
}

/// A push to machine `on` as these tests show it: `port push[ --recursive]
/// <from> <on><to>[ as <user>:<group> mode <mode>]`.
fn push_text(on: &str, from: &HostPath, to: &GuestFile, tree: bool) -> String {
    let owned = match (&to.owner, to.mode) {
        (Some(owner), Some(mode)) => format!(" as {} mode {:04o}", owner_text(owner), mode.bits()),
        _ => String::new(),
    };
    format!(
        "port push{} {} {on}{}{owned}",
        if tree { " --recursive" } else { "" },
        from.as_str(),
        to.path.as_str()
    )
}

/// A put on machine `on` as these tests show it: `port put <on><to> as
/// <user>:<group> mode <mode>`.
fn put_text(on: &str, to: &provision::PutFile) -> String {
    let owner = owner_text(&to.owner);
    format!(
        "port put {on}{} as {owner} mode {:04o}",
        to.path.as_str(),
        to.mode.bits()
    )
}

/// What a step does, shown as `calls` shows it: a command on the host as
/// its line, a run or a push on the machine as the port is asked it.
fn shown(step: &Step) -> String {
    match &step.act {
        Act::Host(line) => format!("{} {}", line.program, line.args.join(" ")),
        Act::Machine {
            on,
            act: MachineAct::Exec(run),
        } => exec_text(on, run),
        Act::Machine {
            on,
            act: MachineAct::Push { from, to, tree },
        } => push_text(on, from, to, *tree),
        Act::Machine {
            on,
            act: MachineAct::Put { to, .. },
        } => put_text(on, to),
        Act::Machine { on, act } => format!("port {act:?} {on}"),
    }
}

/// A call of the port as `calls` shows it among the host's command lines.
fn told(c: &Call) -> String {
    match c {
        Call::Exec(t, run, input) => {
            // The fake keeps a run's input apart, as its length.
            let mut shown = run.clone();
            if input.is_some() {
                shown.stdin = Some(provision::Secret::new(""));
            }
            exec_text(t.name(), &shown)
        }
        Call::Push(t, from, to, tree) => push_text(t.name(), from, to, *tree),
        Call::Put(t, to, _) => put_text(t.name(), to),
        Call::Launch(t, _) => format!("port launch {}", t.name()),
        Call::Start(t) => format!("port start {}", t.name()),
        Call::Resize(t, to) => format!(
            "port resize {} {} {}MiB",
            t.name(),
            to.cpus(),
            to.memory_mib()
        ),
        other => format!("port {other:?}"),
    }
}

impl Fake {
    fn answer(&self, starts: &str, status: i32, stdout: &str) {
        self.answers.borrow_mut().insert(
            starts.to_owned(),
            Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: String::new(),
                stderr_bytes: 0,
            },
        );
    }

    /// A command on the machine whose program and arguments start so exits
    /// `status` and says `said`. The longest start wins.
    fn exits(&self, starts: &str, status: i32, said: &str) {
        self.answers_with(starts, ran(status, b"", said));
    }

    /// A command on the machine whose program and arguments start so
    /// answers `answer`. The longest start wins.
    fn answers_with(&self, starts: &str, answer: Ran) {
        self.guest
            .lock()
            .unwrap()
            .exits
            .push((starts.to_owned(), answer));
    }

    /// The release's console answers `settings valid` so.
    fn valid(&self, responder: Responder) {
        self.guest.lock().unwrap().valid = Some(responder);
    }

    /// What the run whose line has `part` was given on its standard input.
    fn input_of(&self, part: &str) -> Option<Vec<u8>> {
        self.guest
            .lock()
            .unwrap()
            .inputs
            .iter()
            .find(|(l, _)| l.contains(part))
            .map(|(_, i)| i.clone())
    }

    /// The words of the checkout's own `api/features.txt`, which the fake
    /// clone writes into the checkout it makes: what the tree of the tag
    /// carries, told from the kit's words the push is held to.
    fn clone_words(&self, words: &[&'static str]) {
        *self.clone_features.borrow_mut() = Some(words.to_vec());
    }

    /// Put a file on the machine, as an earlier create left it.
    fn file(&self, path: &str, text: &str) {
        self.port
            .file(&target(), &GuestPath::new(path).unwrap(), text.as_bytes());
    }

    /// The machine's text files under `dir`, as (path, text). A create
    /// puts the release's tarball on the machine too, and its bytes are
    /// not text: they are no file a law reads through this map, so they
    /// go unread here and the rest is read strictly, never with bytes
    /// replaced. A law that wants the tarball's bytes reads them from
    /// the port's own record.
    fn files_under(&self, dir: &str) -> Vec<(String, String)> {
        let prefix = format!("{dir}/");
        self.port
            .files(&target())
            .into_iter()
            .filter_map(|(p, b)| {
                let text = String::from_utf8(b).ok()?;
                Some((p.as_str().to_owned(), text))
            })
            .filter(|(p, _)| p.starts_with(&prefix))
            .collect()
    }

    /// What the last push or put to each text file carried, by where it went,
    /// the machine's name in front. A recursive push of a release feeds
    /// this map the tarball's bytes too, which are not text: those go
    /// unread here, and a law that needs a member's bytes reads them
    /// from the port's own `pushed`.
    fn pushed(&self) -> BTreeMap<String, String> {
        self.port
            .pushed()
            .into_iter()
            .chain(self.port.bodies())
            .filter_map(|(t, p, b)| {
                let text = String::from_utf8(b).ok()?;
                Some((format!("{}{}", t.name(), p.as_str()), text))
            })
            .collect()
    }

    /// Every path on the machine, its directories among them.
    fn paths(&self) -> BTreeSet<String> {
        let dirs = self.guest.lock().unwrap().dirs.clone();
        self.port
            .files(&target())
            .into_keys()
            .map(|p| p.as_str().to_owned())
            .chain(dirs)
            .collect()
    }

    fn line(program: &str, args: &[String]) -> String {
        format!("{program} {}", args.join(" "))
    }

    /// Keep `line` among the calls, with the port's turn at the moment it
    /// was said, so a law can place the said line before or after the
    /// machine calls.
    fn keep_said(&self, line: &str) {
        self.seen.borrow_mut().push(self.port.calls().len());
        self.calls.borrow_mut().push(format!("said: {line}"));
    }

    fn reply(&self, line: String, args: &[String]) -> io::Result<Output> {
        // The clone makes the checkout, as git would, with the pinned
        // label table every tree holds and the words of its own features
        // file when a test says them.
        if line.starts_with("git clone") {
            let at = Path::new(args.last().unwrap());
            std::fs::create_dir_all(at.join("host"))?;
            std::fs::write(
                at.join(provision::releases::LABELS_MEMBER),
                provision::releases::pinned_labels(),
            )?;
            if let Some(words) = self.clone_features.borrow().clone() {
                std::fs::create_dir_all(at.join("api"))?;
                std::fs::write(
                    at.join("api").join("features.txt"),
                    format!("{}\n", words.join("\n")),
                )?;
            }
        }
        let answer = self
            .answers
            .borrow()
            .iter()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len())
            .map(|(_, o)| o.clone());
        self.seen.borrow_mut().push(self.port.calls().len());
        self.calls.borrow_mut().push(line);
        Ok(answer.unwrap_or(Output {
            status: Some(0),
            ..Output::default()
        }))
    }

    /// How long the calls of the port took since the interrupt: each command
    /// its pace, one that meets a machine that hangs its whole bound, a
    /// question no more than what was left.
    fn spent(&self) -> Duration {
        let pace = self.guest.lock().unwrap().pace;
        let from = self.met.get().unwrap_or(usize::MAX);
        let mut commands = 0;
        let mut spent = self.gone.get();
        for (n, call) in self.port.calls().iter().enumerate() {
            let hangs = self.hangs.get().is_some_and(|h| commands >= h);
            let took = match call {
                Call::Exec(_, run, _) => {
                    commands += 1;
                    let provision::Bound::Within(bound) = run.within;
                    let limit = run.guest_limit.unwrap_or(bound);
                    let took = if hangs { bound } else { pace.min(limit) };
                    if bound <= ASK_BOUND {
                        took.min(provision::AFTER_INTERRUPT.saturating_sub(spent))
                    } else {
                        took
                    }
                }
                _ => Duration::ZERO,
            };
            if n == from {
                // The one at work when the interrupt came: the transport ends it.
                spent += took.min(provision::AFTER_INTERRUPT.saturating_sub(spent));
            } else if n > from {
                spent += took;
            }
        }
        spent
    }

    /// The machine answers `n` commands and hangs from then on.
    fn hang_after(&self, n: usize) {
        self.hangs.set(Some(n));
        let fault = provision::times_out(MachineOp::Exec);
        self.port.fail(MachineOp::Exec, Times::After(n), fault);
    }

    /// The credential calls the road was asked, in their order.
    fn cred_asks(&self) -> Vec<String> {
        self.cred_asks.lock().unwrap().clone()
    }

    /// Every command line on the host and every call of the port, in the
    /// order asked.
    fn calls(&self) -> Vec<String> {
        let lines = self.calls.borrow().clone();
        let seen = self.seen.borrow().clone();
        let port: Vec<String> = self.port.calls().iter().map(told).collect();
        let mut all = Vec::new();
        let mut at = 0;
        for (line, n) in lines.into_iter().zip(seen) {
            all.extend_from_slice(&port[at..n]);
            at = n;
            all.push(line);
        }
        all.extend_from_slice(&port[at..]);
        all
    }
}

impl Runner for Fake {
    fn project(&self) -> Option<&str> {
        self.project.get().map(String::as_str)
    }

    /// A folder of this fake's own.
    fn plugin_records(&self) -> std::path::PathBuf {
        self.records
            .get_or_init(|| testing::TestDir::new("plugin-records"))
            .join("records")
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.port
    }

    /// The tehas this fake's industry carries: past every tag made up here.
    fn kit_tag(&self) -> &str {
        "v99.0.0"
    }

    fn kit_words(&self) -> Vec<&'static str> {
        self.words
            .borrow()
            .clone()
            .unwrap_or_else(factory_api::kit_words)
    }

    /// The seam the release read opens in production by starting the
    /// pinned adapter child: a law stands in for the child here, handing
    /// the fake world's site instead, its release answers or its refusal.
    /// These laws' worlds are shown to a stranger, so the site stands
    /// for the stranger's eye. Nothing of the fetch can tell the two
    /// apart.
    fn release_site(
        &self,
        _repo: &str,
    ) -> Result<(Arc<dyn tehas_ports::Site>, bool), provision::releases::Unanswered> {
        let site = FakeSite::new(&self.code.world);
        Ok((
            match *self.code.fault.borrow() {
                Some((op, fault)) => {
                    let times = self.code.times.get().unwrap_or(u32::MAX);
                    Arc::new(Faulty::new(site).on(op, fault).times(times))
                }
                None => Arc::new(site),
            },
            true,
        ))
    }

    /// The credential port of the road: the fake world's rows, or the
    /// one outcome of a law that says the site is down or its budget spent.
    fn credentials(&self, _repo: &str) -> Result<Box<dyn Credentials>, String> {
        if let Some(e) = self.cred_err.borrow().clone() {
            return Err(e);
        }
        if let Some(o) = self.cred_refusal.borrow().clone() {
            return Ok(Box::new(CredRefused { o }));
        }
        let world = self
            .cred
            .borrow()
            .clone()
            .ok_or_else(|| "this law gives no credential world".to_owned())?;
        Ok(Box::new(CredLogged {
            inner: FakeSite::new(&world),
            log: self.cred_asks.clone(),
        }))
    }

    /// The next failure a law scripted, else [`Runner::credentials`].
    fn road_port(&self, repo: &str) -> Result<Box<dyn provision::releases::RoadPort>, String> {
        match self.cred_fails.borrow_mut().pop_front().flatten() {
            Some((o, Some(cause))) => Ok(Box::new(CredCaused(CredRefused { o }, cause))),
            Some((o, None)) => Ok(Box::new(Causeless(Box::new(CredRefused { o })))),
            None => Ok(Box::new(Causeless(self.credentials(repo)?))),
        }
    }

    fn interrupted(&self) -> bool {
        let mut cut = self.guest.lock().unwrap().interrupted;
        if self.cut_in_hang.get() {
            let calls = self.port.calls();
            let asked = calls.iter().filter(|c| matches!(c, Call::Exec(..)));
            cut |= self.hangs.get().is_some_and(|n| asked.count() > n);
        }
        if cut && self.met.get().is_none() {
            self.met
                .set(Some(self.port.calls().len().saturating_sub(1)));
        }
        cut
    }

    fn left(&self) -> Option<Duration> {
        let spent = self.interrupted().then(|| self.spent());
        spent.map(|spent| provision::AFTER_INTERRUPT.saturating_sub(spent))
    }

    /// The wait is kept and not waited.
    fn pause(&self, time: Duration) {
        self.pauses.borrow_mut().push(time);
        if self.cut_in_pause.get() {
            self.guest.lock().unwrap().interrupted = true;
        }
    }

    /// The site, asked as the factory's own app.
    fn app_port(
        &self,
        _l: &provision::layout::Layout,
        repo: &str,
        proof: &provision::releases::Proof,
    ) -> Result<Box<dyn Credentials>, String> {
        self.own_app.port(repo, proof)
    }

    /// The site of the labels pass: the factory's own repository, which
    /// only that pass opens, as industry's own App, by the ID of the
    /// settings. The kept ask lets a law pin it before the install.
    fn labels_site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        if repo == ROAD_REPO {
            self.keep_said(&format!("said: github site {repo} as app {APP_ID}"));
            return Ok(self.labels.site(repo, "app"));
        }
        Err(format!("{repo}: no row stands for it here"))
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.reply(format!("ask: {}", Fake::line(program, args)), args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.reply(Fake::line(program, args), args)
    }
}

/// The machine of a fresh factory: not there, and its user made by the
/// steps after its launch.
fn fresh_machine() -> Fake {
    let fake = Fake::default();
    fake.port.machine(&target(), Presence::Missing);
    fake.exits("true", 1, "");
    fake.exits("id -u tehas", 1, "");
    fake.exits("test -d", 1, "");
    fake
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
    shown(step)
}

/// The run of a step on the machine.
fn run_of(step: &Step) -> &Run {
    match &step.act {
        Act::Machine {
            act: MachineAct::Exec(run),
            ..
        } => run,
        _ => panic!("{}: not a run on the machine", step.what),
    }
}

/// A push step's source, its destination with the machine's name in front,
/// and its owner and mode (`user:group mode`), or none.
fn push_of(step: &Step) -> (String, String, String) {
    let Act::Machine {
        on,
        act: MachineAct::Push { from, to, .. },
    } = &step.act
    else {
        panic!("{}: not a push", step.what);
    };
    let owned = match (&to.owner, to.mode) {
        (Some(owner), Some(mode)) => format!("{} {:04o}", owner_text(owner), mode.bits()),
        _ => String::new(),
    };
    (
        from.as_str().to_owned(),
        format!("{on}{}", to.path.as_str()),
        owned,
    )
}

/// The launch's line, with nesting and the size, is the adapter's: the
/// parity tests hold it to the line of before.
#[test]
fn the_container_is_a_nested_system_container_of_the_factorys_size() {
    let steps = machine_steps(&machine()).unwrap();
    let on = |act| Act::Machine {
        on: "acme-web".to_owned(),
        act,
    };
    assert_eq!(
        steps[0].act,
        on(MachineAct::Launch(provision::MachineSpec {
            image: provision::Image::new("images:ubuntu/26.04").unwrap(),
            size: Size::new(4, 8 * 1024).unwrap(),
            apparmor: None,
            nic: ISOLATED,
            kind: provision::Kind::Factory,
        }))
    );
    assert_eq!(steps[0].unless, None, "the port asks first");
    let root = |program: &str, args: &[&str]| GuestCommand::new(program, args).unwrap();
    assert_eq!(
        steps[3].act,
        on(MachineAct::Exec(Run::streamed(
            Who::Root,
            root(
                "useradd",
                &["--create-home", "--shell", "/bin/bash", "tehas"]
            ),
            USER_BOUND
        )))
    );
    assert_eq!(
        steps[3].unless,
        Some(Probe::Machine {
            on: "acme-web".to_owned(),
            run: Run::new(Who::Root, root("id", &["-u", "tehas"]), ASK_BOUND),
        })
    );
    assert_eq!(steps[2].act, on(MachineAct::WaitBooted));
}

#[test]
fn every_machine_is_isolated_from_the_others() {
    let steps = machine_steps(&machine()).unwrap();
    let own = steps
        .iter()
        .find(|s| s.what == "give the machine its own network device")
        .unwrap();
    assert_eq!(
        own.act,
        Act::Machine {
            on: "acme-web".to_owned(),
            act: MachineAct::Isolate,
        }
    );
    assert!(own.unless.is_none(), "applied on every run");
    assert_eq!(
        ISOLATED,
        provision::Nic {
            port_isolated: true,
            ipv4: None,
            ipv4_filtered: false,
        }
    );
}

static TOKENS: std::sync::LazyLock<provision::Secret> =
    std::sync::LazyLock::new(|| provision::Secret::new("TEHAS_MODEL_KEY_MAIN=m\n"));

fn sources<'a>(files: &'a [String], from: From<'a>) -> Sources<'a> {
    Sources {
        from,
        instance: Path::new("/repo/factories/acme-web"),
        instance_files: files,
        instance_env: Path::new("/tmp/x/instance.env"),
        models: None,
        instance_dir: Path::new("/tmp/x/instance-dir"),
        env: &TOKENS,
        app_key: None,
        upstream: provision::create::UpstreamClient::Closed,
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
        annexes: None,
        models: Default::default(),
        name: "acme-web".to_owned(),
        dir: dir.clone(),
        tag: "v0.8.0".to_owned(),
        pool: "main".to_owned(),
        size: "small".to_owned(),
        limits: settings::Size {
            cpus: 4,
            memory_gib: 8,
            concurrency: 3,
        },
        cycles: None,
        priority: Priority::Normal,
        wip: None,
        public: false,
        machine: settings::FactoryMachine::default(),
        budget: settings::Budget::default(),
        tickets: None,
        milestones: None,
        release: None,
        alerts: settings::Alerts::default(),
        repo: "acme/web".to_owned(),
        domain: None,
        om_outbox: None,
        sandbox: None,
        adapter_spki: Vec::new(),
        adapter_client_cert: None,
        adapter_client_key: None,
        adapter_origins: None,
        app: None,
    };
    let models = [("PI_ENSEMBLE_MODEL_DEVELOPER".to_owned(), "coder".to_owned())];
    let src = upgrade_files(&f, app_2_1(), None, "TEHAS_X=1\n", &models, &[], None).unwrap();
    let steps = src
        .push_steps(
            &machine(),
            Ids {
                uid: 1001,
                gid: 1002,
            },
        )
        .unwrap();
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
    // The tokens go to the factory's env (issue 972), from this process's
    // memory.
    let tokens = steps.last().unwrap();
    assert_eq!(
        args(tokens),
        "port put acme-web/home/tehas/.config/tehas/env as tehas:tehas mode 0600"
    );
    let Act::Machine {
        act: MachineAct::Put { body, .. },
        ..
    } = &tokens.act
    else {
        panic!("{}: not a put", tokens.what);
    };
    assert_eq!(body.expose(), "TEHAS_X=1\n");
    // The copy with the size's concurrency, in the directory the guard owns:
    // the steps name it only while `src` is alive. The prefix is the temp
    // directory the code under test writes into, which is what `create` uses
    // (crates/provision/src/create.rs:3008): a host with TMPDIR set elsewhere,
    // as a factory's sandbox has, puts the copy there, and naming `/tmp` here
    // fails on where the file was rather than on what it holds.
    let owned = format!(
        "{}/industry-create-acme-web-",
        std::env::temp_dir().display()
    );
    let (copy, _, _) = push_of(&steps[0]);
    assert!(copy.starts_with(&owned), "{copy}");
    let sized = std::fs::read_to_string(&copy).unwrap();
    assert_eq!(
        sized,
        format!(
            "{ENV}# Set by industry from [models].\nPI_ENSEMBLE_MODEL_DEVELOPER=coder\n\
             {HOST_LINES}{ID_LINES}# Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=3\n"
        ),
        "the factory's file with industry's lines, the size's last"
    );
    // A file the factory does not have is not pushed, and a symlink out of
    // its directory is not followed into the instance.
    std::fs::remove_file(dir.join("settings.json")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", dir.join("settings.json")).unwrap();
    let what: Vec<String> = upgrade_files(&f, app_2_1(), None, "TEHAS_X=1\n", &[], &[], None)
        .unwrap()
        .push_steps(&machine(), Ids { uid: 1, gid: 1 })
        .unwrap()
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
        annexes: None,
        models: Default::default(),
        name: "acme-web".to_owned(),
        dir: dir.clone(),
        tag: "v0.8.0".to_owned(),
        pool: "main".to_owned(),
        size: "small".to_owned(),
        limits: settings::Size {
            cpus: 4,
            memory_gib: 8,
            concurrency: 3,
        },
        cycles: None,
        priority: Priority::Normal,
        wip: None,
        public: false,
        machine: settings::FactoryMachine::default(),
        budget: settings::Budget::default(),
        tickets: None,
        milestones: None,
        release: None,
        alerts: settings::Alerts::default(),
        repo: "acme/web".to_owned(),
        domain: None,
        om_outbox: None,
        sandbox: None,
        adapter_spki: Vec::new(),
        adapter_client_cert: None,
        adapter_client_key: None,
        adapter_origins: None,
        app: None,
    };
    // The one line industry appends is allowed, and is the whole of what it
    // adds.
    upgrade_files(&f, app_2_1(), None, "TEHAS_X=1\n", &[], &[], None).expect("the plain case");
    // A file that sets the variable itself: the size sets it, so settings
    // would refuse the factory in the end, but the copy reaches the machine
    // first and tehas sources it as shell.
    std::fs::write(
        dir.join("instance.env"),
        format!("{ENV}TEHAS_MAX_CYCLES=99\n"),
    )
    .unwrap();
    let e = match upgrade_files(&f, app_2_1(), None, "TEHAS_X=1\n", &[], &[], None) {
        Ok(_) => panic!("a file that sets the size's own variable is refused"),
        Err(e) => e,
    };
    assert!(
        e.contains("TEHAS_MAX_CYCLES") && e.contains("take it out"),
        "named as the size's variable: {e}"
    );
    // The file is read as the shell reads it. A line of a here document
    // sets nothing, so the copy holds the size's one line; a line that sets
    // another name first still sets the size's variable.
    std::fs::write(
        dir.join("instance.env"),
        format!("{ENV}cat >/dev/null <<EOF\nTEHAS_MAX_CYCLES=99\nEOF\n"),
    )
    .unwrap();
    upgrade_files(&f, app_2_1(), None, "TEHAS_X=1\n", &[], &[], None).expect("a here document");
    std::fs::write(
        dir.join("instance.env"),
        format!("{ENV}TEHAS_X=1 TEHAS_MAX_CYCLES=99\n"),
    )
    .unwrap();
    let e = match upgrade_files(&f, app_2_1(), None, "TEHAS_X=1\n", &[], &[], None) {
        Ok(_) => panic!("a second assignment on a line is read"),
        Err(e) => e,
    };
    assert!(
        e.contains("TEHAS_MAX_CYCLES") && e.contains("take it out"),
        "{e}"
    );
    // A line of the adapter upstream's is industry's to write, after the
    // update alone: the factory's own is refused by its name, never its
    // value, before the copy reaches the machine (#1773).
    for (name, value) in UPSTREAM_LINES {
        std::fs::write(dir.join("instance.env"), format!("{ENV}{name}={value}\n")).unwrap();
        let e = match upgrade_files(&f, app_2_1(), None, "TEHAS_X=1\n", &[], &[], None) {
            Ok(_) => panic!("{name} set by the factory is refused"),
            Err(e) => e,
        };
        assert_eq!(
            e,
            format!(
                "{}: {name} {UPSTREAM_REFUSED}",
                dir.join("instance.env").display()
            )
        );
        assert!(!e.contains(value), "{e}");
    }
}

#[test]
fn the_push_targets_the_instance_with_the_sized_copy_of_instance_env() {
    let files: Vec<String> = ["instance.env", "models.json", "settings.json"]
        .iter()
        .map(|f| (*f).to_owned())
        .collect();
    let steps = instance_push_steps(
        &machine(),
        &InstancePush {
            dir: Path::new("/repo/factories/acme-web"),
            files: &files,
            instance_env: Path::new("/tmp/x/instance.env"),
            models: None,
        },
    )
    .unwrap();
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
        let (_, to, owned) = push_of(step);
        assert_eq!(
            to,
            format!("acme-web{instance}/{file}"),
            "the instance directory tehas reads"
        );
        assert_eq!(owned, "tehas:tehas 0600", "the factory's own user and mode");
    }
    // The pushed source of each: the sized copy for instance.env, the
    // factory's own file for the rest.
    assert_eq!(
        push_of(&steps[0]).0,
        "/tmp/x/instance.env",
        "the copy with the size's concurrency, not the repository's"
    );
    assert_eq!(push_of(&steps[1]).0, "/repo/factories/acme-web/models.json");
    assert_eq!(
        push_of(&steps[2]).0,
        "/repo/factories/acme-web/settings.json"
    );
}

#[test]
fn a_name_that_is_not_an_instance_file_is_never_pushed() {
    // The names reach a push's destination, so an absolute path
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
        &InstancePush {
            dir: Path::new("/repo/factories/acme-web"),
            files: &files,
            instance_env: Path::new("/tmp/x/instance.env"),
            models: None,
        },
    )
    .unwrap();
    let what: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        what,
        ["push instance.env"],
        "only the names the instance reads: {}",
        steps.iter().map(shown).collect::<Vec<_>>().join(" | ")
    );
}

/// The name of the install's step that runs `tehas setup`.
const SETUP_STEP: &str = "tehas setup";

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
    )
    .unwrap();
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
        "port put acme-web/home/tehas/.config/tehas/env \
         as tehas:tehas mode 0600"
    );
    assert_eq!(
        find("push instance.env"),
        "port push /tmp/x/instance.env \
         acme-web/home/tehas/.config/tehas/instance/instance.env as tehas:tehas mode 0600",
        "the copy with the size's concurrency, not the repository's"
    );
    assert_eq!(
        find("push models.json"),
        "port push /repo/factories/acme-web/models.json \
         acme-web/home/tehas/.config/tehas/instance/models.json as tehas:tehas mode 0600"
    );
    assert_eq!(
        find("point tehas at the instance"),
        "port push /tmp/x/instance-dir acme-web/home/tehas/.config/tehas/instance-dir \
         as tehas:tehas mode 0600"
    );
    assert_eq!(
        find("push the platform checkout"),
        "port push --recursive /tmp/x/platform acme-web/home/tehas/tehas/"
    );
    assert_eq!(
        find("bootstrap.sh root"),
        "port exec acme-web in /home/tehas/tehas/platform: ./bootstrap.sh root tehas"
    );
    assert_eq!(
        find("install.sh --check"),
        "port exec acme-web in /home/tehas/tehas/platform as tehas: ./install.sh --check"
    );
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    let tail = &order[order.len() - 9..];
    assert_eq!(
        tail,
        [
            "bootstrap.sh user",
            "bootstrap.sh check",
            "install.sh",
            "enable the cleaner's timer",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            FOLLOW_UPS,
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
    )
    .unwrap();
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        order,
        [
            "make ~/.config/tehas",
            "push instance.env",
            "push models.json",
            "point tehas at the instance",
            "push the tokens",
            SETUP_STEP,
            "enable the cleaner's timer",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            LEVEL_TOOLS,
            FOLLOW_UPS,
            "install.sh --check",
            "restart a running MCP server on the new env",
        ],
        "no checkout; bootstrap.sh user only when the check does not pass"
    );
    let setup_step = steps.iter().find(|s| s.what == SETUP_STEP).unwrap();
    assert_eq!(
        args(setup_step),
        "port exec acme-web in /home/tehas as tehas: /home/tehas/tehas/current/bin/tehas setup \
         --repo acme/web --labelers alice bob \
         --provider local --model small-model --endpoint https://models.example/v1",
        "the release's own command, as a person would run it, with the token already in ~/.config/tehas/env"
    );
    // As the factory's user with its units reachable, tehas's tools on its
    // PATH, and its failure in its own last words.
    let run = run_of(setup_step);
    assert_eq!(
        run.who,
        Who::User {
            name: tehas(),
            session: Some(1001)
        }
    );
    assert_eq!(format!("{}={}", run.env[0].0.as_str(), run.env[0].1), PATH);
    assert_eq!(run.keep, Keep::LastLine);
    assert_eq!(
        args(&steps[steps.len() - 2]),
        "port exec acme-web in /home/tehas/tehas/current as tehas: ./install.sh --check"
    );
}

/// A release is asked for the three tarball files alone: the installer is
/// no loose file of the release, so neither it nor its own signature is
/// ever named among the wanted files.
#[test]
fn a_release_is_asked_for_the_three_tarball_files_only() {
    let tarball = provision::layout::tehas_tarball("v2.1.0");
    assert_eq!(
        release_files("v2.1.0").to_vec(),
        [
            tarball.clone(),
            format!("{tarball}.sha256"),
            format!("{tarball}.minisig")
        ]
        .to_vec(),
    );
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
    let steps = release_steps(
        &machine(),
        Path::new("/tmp/x/tehas-release"),
        "v0.10.0",
        None,
        RELEASE_WORK,
        STAGE_WORK,
    )
    .unwrap();
    let lines: Vec<String> = steps.iter().map(args).collect();
    assert_eq!(lines.len(), 6, "{lines:#?}");
    assert!(
        lines[0].starts_with("port exec acme-web: sh -c w=$1")
            && lines[0].ends_with(&format!(" sh {RELEASE_WORK} /root /")),
        "the check of the fresh directory and its parents: {}",
        lines[0]
    );
    assert_eq!(lines[1], "port exec acme-web: apt-get update -q");
    assert_eq!(
        lines[2],
        format!("port push --recursive /tmp/x/tehas-release acme-web{RELEASE_WORK}/")
    );
    // The staging is opened for the login user before its check, and the
    // check pins root's ownership of it and of every parent: the mode is
    // the user's share of it, nothing else moves (tehas-app/tehas-industry#2796).
    assert_eq!(
        lines[3],
        format!("port exec acme-web: chmod 755 -- {STAGE_WORK}")
    );
    assert!(
        lines[4].starts_with("port exec acme-web: sh -c w=$1")
            && lines[4].ends_with(&format!(" sh {STAGE_WORK} /var/lib /var /")),
        "the check of the staging directory and its parents: {}",
        lines[4]
    );
    assert_eq!(
        lines[5],
        format!(
            "port exec acme-web: sh {RELEASE_FOLDER}/install \
             --version v0.10.0 --from {RELEASE_FOLDER} tehas"
        )
    );
    // The installer stages its unpack under TMPDIR (tehas-app/tehas-industry#2796):
    // the run points it at the fresh staging directory the two steps above
    // made root's open to the machine, never at the release directory,
    // which is and stays of root's alone: the login user's part of the
    // release's bootstrap runs from the tree staged under TMPDIR.
    let staging: Vec<(String, String)> = run_of(&steps[5])
        .env
        .iter()
        .map(|(k, v)| (k.as_str().to_owned(), v.clone()))
        .collect();
    assert_eq!(
        staging,
        vec![("TMPDIR".to_owned(), STAGE_WORK.to_owned())],
        "the installer run's environment"
    );
    // The release directory is not the staging, and the staging is not
    // the release directory: the two fresh names are distinct.
    assert_ne!(STAGE_WORK, RELEASE_WORK);
}

#[test]
fn steps_already_done_are_skipped_and_the_first_failure_stops() {
    let fake = Fake::default();
    fake.exits("id -u", 1, "");
    fake.exits("useradd", 9, "");
    let mut said = Vec::new();
    let e = run_steps(
        &fake,
        &machine_steps(&machine()).unwrap(),
        &mut |l: &str| {
            said.push(l.to_owned());
        },
    )
    .unwrap_err();
    assert_eq!(e, "make the factory user: exit 9");
    assert_eq!(said[0], "make the container: already done");
    assert_eq!(said[1], "start it: already done");
    assert!(fake.port.never(|c| matches!(c, Call::Start(_))));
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

    /// The factory's own settings let it run plugins.
    fn runs_plugins(&self) {
        let file = self.repo.join("factories/acme-web/instance.env");
        let env = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            file,
            format!(
                "{env}TEHAS_PLUGIN=on\nTEHAS_DOMAIN=web.example.org\nTEHAS_PLUGIN_ACCESS=read\n"
            ),
        )
        .unwrap();
    }

    fn settings(&self) -> settings::Settings {
        self.with(settings::Source::Checkout {
            platform: "git@github.com:acme/tehas.git".to_owned(),
        })
    }

    fn release(&self) -> settings::Settings {
        self.with(settings::Source::Release {
            repo: "tehas-app/tehas-factory".to_owned(),
        })
    }

    fn with(&self, source: settings::Source) -> settings::Settings {
        self.over(common::loaded(), source)
    }

    /// `s` as [`Dirs::with`] sets it: what only the loader sets stays.
    fn over(&self, mut s: settings::Settings, source: settings::Source) -> settings::Settings {
        s.models = Default::default();
        s.refused = Default::default();
        s.backend = settings::Backend::Incus {
            user: "tehas".to_owned(),
            image: settings::IMAGE_DEFAULT.to_owned(),
            source,
            project: None,
        };
        s.pools = BTreeMap::from([(
            "main".to_owned(),
            settings::Pool {
                ceiling: Some(2),
                max_wait: 86_400,
                stuck_after: settings::STUCK_AFTER_DEFAULT,
                budget: settings::Budget::default(),
            },
        )]);
        s.sizes = BTreeMap::from([(
            "small".to_owned(),
            settings::Size {
                cpus: 4,
                memory_gib: 8,
                concurrency: 1,
            },
        )]);
        let dir = self.repo.join("factories/acme-web");
        let env = std::fs::read_to_string(dir.join("instance.env")).unwrap_or_default();
        s.factories = BTreeMap::from([(
            "acme-web".to_owned(),
            settings::Factory {
                annexes: None,
                models: Default::default(),
                name: "acme-web".to_owned(),
                dir,
                tag: "v2.0.0".to_owned(),
                pool: "main".to_owned(),
                size: "small".to_owned(),
                limits: settings::Size {
                    cpus: 4,
                    memory_gib: 8,
                    concurrency: 1,
                },
                cycles: None,
                priority: Priority::Normal,
                wip: None,
                public: false,
                machine: settings::FactoryMachine::default(),
                budget: settings::Budget::default(),
                tickets: None,
                milestones: None,
                release: None,
                alerts: settings::Alerts::default(),
                repo: "acme/web".to_owned(),
                domain: settings::env_value(&env, "TEHAS_DOMAIN").filter(|v| !v.is_empty()),
                om_outbox: None,
                sandbox: None,
                adapter_spki: Vec::new(),
                adapter_client_cert: None,
                adapter_client_key: None,
                adapter_origins: None,
                app: None,
            },
        )]);
        s.gateway = None;
        s.millwright = None;
        s.workshop = None;
        s.notes = Vec::new();
        s.github = Some(settings::AdapterApp { app_id: APP_ID });
        s.archive = None;
        s.disk = Default::default();
        s.developers = Default::default();
        s.skills = Default::default();
        s
    }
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
        (INDUSTRY_VERSION, None),
        &mut |l: &str| ran.push(l.to_owned()),
    )
    .unwrap();
    let calls = fake.calls();
    assert!(
        calls[0].starts_with("git clone --quiet --branch v2.0.0 -- git@github.com:acme/tehas.git "),
        "{}",
        calls[0]
    );
    let last = calls.iter().rev().nth(1).unwrap();
    assert!(last.ends_with("as tehas: ./install.sh --check"), "{last}");
    assert!(calls.iter().any(|c| c.starts_with("port launch")));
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
    fake.exits("./install.sh --check", 1, "");
    let e = create(
        &fake,
        &d.settings(),
        &d.repo,
        &d.secrets,
        "acme-web",
        (INDUSTRY_VERSION, None),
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
        (INDUSTRY_VERSION, None),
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
        (INDUSTRY_VERSION, None),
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
        (INDUSTRY_VERSION, None),
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(e.contains("inside the repository"), "{e}");
    assert!(fake.calls().is_empty(), "checked before the clone");
}

/// tehas 1.x spells the option as `TEHAS_ALLOWED_LABELERS` and answers the
/// old `--labellers` with exit 64, so setup names the labelers one way.
#[test]
fn setup_names_the_labelers_as_tehas_1_spells_them() {
    let args = setup().args();
    assert_eq!(&args[3..5], ["--labelers", "alice bob"]);
    assert!(!args.iter().any(|a| a == "--labellers"), "{args:?}");
}

#[test]
fn a_second_run_keeps_the_machine_and_applies_the_rest_again() {
    let d = Dirs::new();
    let fake = Fake::default();
    // Everything is there: each check exits 0.
    let said = run_create(&fake, &d, &d.settings()).unwrap();
    let calls = fake.calls();
    let ran = |start: &str| calls.iter().any(|c| c.starts_with(start));
    assert!(said.contains(&"make the container: already done".to_owned()));
    assert!(!ran("port start"));
    assert!(!ran("port exec acme-web: useradd"));
    assert!(!ran("port push --recursive"), "the checkout is kept");
    let pushed = calls
        .iter()
        .find(|c| c.contains("instance/instance.env"))
        .unwrap();
    assert!(
        !pushed.contains("factories/acme-web/instance.env"),
        "the copy with the size's concurrency: {pushed}"
    );
    assert!(calls.iter().any(|c| c.contains(".config/tehas/env as")));
    assert!(
        calls
            .iter()
            .rev()
            .nth(1)
            .unwrap()
            .ends_with("./install.sh --check")
    );
}

/// A machine that is there is taken as the factory's, so one that is an
/// annex's container is refused before anything of it is changed (#3224). One
/// with no mark is taken as before: no factory's machine has a mark.
#[test]
fn a_create_refuses_the_container_of_an_annex() {
    use provision::Note;
    let d = Dirs::new();
    for settings in [d.settings(), d.release()] {
        let fake = Fake::default();
        publish_signed(&fake, "v2.0.0");
        let create_it = || {
            create(
                &fake,
                &settings,
                &d.repo,
                &d.secrets,
                "acme-web",
                (INDUSTRY_VERSION, None),
                &mut |_: &str| {},
            )
        };
        create_it().unwrap();
        let name = MachineName::new("acme-web").unwrap();
        fake.machines()
            .set_note(&name, Note::Annex, "acme-web")
            .unwrap();
        let before = fake.port.calls().len();
        let why = create_it().unwrap_err();
        assert!(
            why.contains("is the container of annex acme-web, not a factory's"),
            "{why}"
        );
        let after = &fake.port.calls()[before..];
        assert!(
            matches!(after, [Call::Exists(_), Call::Note(_, Note::Annex)]),
            "only asked: {after:#?}"
        );
    }
}

#[test]
fn create_again_keeps_adopted_state() {
    let d = Dirs::new();
    let fake = Fake::default();
    publish_signed(&fake, "v2.0.0");
    for settings in [d.settings(), d.release()] {
        create(
            &fake,
            &settings,
            &d.repo,
            &d.secrets,
            "acme-web",
            (INDUSTRY_VERSION, None),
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
        publish_signed(&fake, "v2.0.0");
        fake.exits("dpkg -s", 1, "");
        create(
            &fake,
            &settings,
            &d.repo,
            &d.secrets,
            "acme-web",
            (INDUSTRY_VERSION, None),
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

/// Files of a user are written as that user: asked of every step of a
/// create, from a checkout and from a release, on the upstream's path and
/// off it, the first time, again over what is there, and where one fails and
/// the previous files go back.
#[test]
fn files_of_a_user_are_written_as_that_user() {
    let d = Dirs::new();
    let with_extra = |mut s: settings::Settings| {
        s.factories.get_mut("acme-web").unwrap().machine = settings::FactoryMachine {
            packages: vec!["sqlite3".into()],
            ssh_keys: vec!["ssh-ed25519 AAAA millwright".into()],
        };
        s
    };
    let on_path = beside(&d, named_listener());
    let kinds = [
        ("a checkout", d.settings(), closed_words()),
        ("a release", d.release(), closed_words()),
        ("a release on the path", on_path, upstream_open()),
    ];
    for (what, s, words) in kinds {
        let s = with_extra(s);
        let setup = "/home/tehas/tehas/current/bin/tehas setup";
        for fails in [None, Some("./bootstrap.sh user"), Some(setup)] {
            for fake in [fresh_machine(), Fake::default()] {
                for tag in ["v2.0.0", s.factories["acme-web"].tag.as_str()] {
                    publish_signed(&fake, tag);
                }
                fake.exits("dpkg -s", 1, "");
                *fake.words.borrow_mut() = Some(words.clone());
                if let Some(step) = fails {
                    fake.exits(step, 1, "refused");
                }
                let _ = run_create(&fake, &d, &s);
                let lines = common::guest_lines(&fake.port);
                assert!(
                    lines
                        .iter()
                        .any(|l| l.join(" ").contains("/home/tehas/.config/tehas/env")),
                    "{what}: the files were not reached: {lines:#?}"
                );
                let roots = common::roots_at_home(&fake.port);
                assert!(roots.is_empty(), "{what}, {fails:?}: {roots:#?}");
            }
        }
    }
}

/// The two scripts that write a file of a user and take one away, as a plain
/// user runs them: the bytes, the mode and the owner are those asked for,
/// over a file that is there and over what a run that was cut left beside
/// it, and nothing else in the folder is touched.
#[test]
fn a_file_of_a_user_has_its_bytes_its_mode_and_its_owner() {
    use std::io::Write as _;
    use std::os::unix::fs::MetadataExt as _;
    let dir = testing::TestDir::new("industry-user-put");
    let home = std::fs::canonicalize(&dir).unwrap();
    let mine = std::fs::metadata(&home).unwrap().uid();
    let at = home.join("a file");
    let beside = home.join(".a file.new");
    for (before, mode) in [(None, 0o600), (Some(0o644), 0o640), (Some(0o400), 0o644)] {
        if let Some(left) = before {
            std::fs::write(&beside, "what a cut run left, longer than the file\n").unwrap();
            std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(left)).unwrap();
        }
        let body = format!("value {mode:o}\n");
        let mut child = Command::new("sh")
            .args(["-c", provision::PUT_AS_USER_SH, "put"])
            .arg(&at)
            .args([format!("{mode:04o}"), body.len().to_string()])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(body.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success(), "{mode:o}");
        let meta = std::fs::metadata(&at).unwrap();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), body);
        assert_eq!((meta.mode() & 0o7777, meta.uid()), (mode, mine));
        assert!(!beside.exists(), "nothing is left beside it");
    }
    std::fs::create_dir_all(home.join("tree/deep")).unwrap();
    std::fs::write(home.join("tree/deep/x"), "x").unwrap();
    let clear_name = |folder: &Path, name: &str| {
        let folder = folder.to_str().unwrap();
        let [sh, args @ ..] = provision::create::clear_cmd(folder, name);
        Command::new(sh).args(args).output().unwrap()
    };
    // Only a name in the folder is taken: each of these is refused in the
    // script's own words, and all of it stands.
    let inner = home.join("tree");
    for name in ["deep/x", "deep/", "./deep", "../a file", "/", "", ".", ".."] {
        let out = clear_name(&inner, name);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(1), "{name:?}: {said}");
        assert!(inner.join("deep/x").exists() && at.exists(), "{name:?}");
        assert!(said.contains(" is no name in "), "{name:?}: {said}");
    }
    let clear = |folder: &Path| clear_name(folder, "tree");
    assert!(clear(&home).status.success());
    assert!(!home.join("tree").exists() && at.exists());
    assert!(
        clear(&home).status.success(),
        "nothing there is nothing to clear"
    );
    assert!(!clear(&home.join("no folder")).status.success());
}

/// A tree of the host in a user's folder keeps its bytes and its modes, and
/// is that user's, a run that sees none of the host's ids.
#[test]
fn a_tree_of_a_user_has_the_modes_of_the_host() {
    let dir = testing::TestDir::new("industry-user-tree");
    let (from, to) = (dir.join("from here/tree"), dir.join("to"));
    std::fs::create_dir_all(from.join("bin")).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    for (name, mode) in [("bin/run", 0o755), ("text", 0o640), ("closed", 0o600)] {
        std::fs::write(from.join(name), name).unwrap();
        std::fs::set_permissions(from.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    std::fs::set_permissions(from.join("bin"), std::fs::Permissions::from_mode(0o750)).unwrap();
    let port = FakeMachines::new();
    port.machine(&target(), Presence::Running);
    let file = GuestFile {
        alone: false,
        after_setup: false,
        path: GuestPath::new(to.to_str().unwrap()).unwrap(),
        owner: Some(Owner::User(tehas())),
        mode: None,
    };
    port.push(&target(), &HostPath::new(&from).unwrap(), &file, true)
        .unwrap();
    let lines = common::guest_lines(&port);
    let [line] = lines.as_slice() else {
        panic!("{lines:#?}");
    };
    // Who runs it in the machine is cut out: the rest runs here.
    let script = line.last().unwrap();
    let (feed, into) = script.split_once(" | ").unwrap();
    let (_, take) = into
        .split_once("'/usr/sbin/runuser' '-u' 'tehas' '--' ")
        .unwrap();
    let here = format!("{feed} | {take}");
    let ended = Command::new("bash")
        .args(["-c", "umask 077; eval \"$1\"", "x", &here])
        .status();
    assert!(ended.unwrap().success(), "{here}");
    let mode = |at: &str| {
        let meta = std::fs::metadata(to.join("tree").join(at)).unwrap();
        meta.permissions().mode() & 0o7777
    };
    assert_eq!(
        std::fs::read_to_string(to.join("tree/text")).unwrap(),
        "text"
    );
    assert_eq!(
        ["bin", "bin/run", "text", "closed"].map(mode),
        [0o750, 0o755, 0o640, 0o600]
    );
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
    for name in ["millwright", "mcp-caller", "concierge"] {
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
        e.contains("industry.env: line 2: ")
            && e.contains("industry.env: line 3: more after the value"),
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
        refused[3].contains("acme-web.env: line 2: a \\, $ or backquote"),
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
fn the_providers_and_the_endpoint_are_read_from_a_models_json() {
    // Industry's copy at the gateway (`settings::view::models` makes it).
    let models = r#"{"providers":{"fleet":{"baseUrl":"http://192.0.2.1:8480/main/v1",
        "apiKey":"$TEHAS_MODEL_KEY_FLEET","models":[{"id":"m"}]}}}"#;
    assert_eq!(settings::view::providers(models).unwrap(), ["fleet"]);
    assert_eq!(
        endpoint(models, "fleet").unwrap(),
        "http://192.0.2.1:8480/main/v1"
    );
    assert!(endpoint(models, "nope").unwrap_err().contains("nope"));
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
        adapter_listen: None,
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: None,
        adapter_cert_next: None,
        adapter_server_spki: Vec::new(),
    });
    let fake = fresh_machine();
    create(
        &fake,
        &s,
        &d.repo,
        &d.secrets,
        "acme-web",
        (INDUSTRY_VERSION, None),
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
        (INDUSTRY_VERSION, None),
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
        adapter_listen: None,
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: None,
        adapter_cert_next: None,
        adapter_server_spki: Vec::new(),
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
        adapter_listen: None,
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: None,
        adapter_cert_next: None,
        adapter_server_spki: Vec::new(),
    });
    let fake = fresh_machine();
    run_create(&fake, &d, &s).unwrap();
}

// --- From a release ---------------------------------------------------------

/// A machine that is not there, and tehas not installed: the release path's
/// fresh machine, with tehas v2.0.0 on the fake code host as the three
/// tarball files only, signed with the fixture key.
fn fresh_release_machine() -> Fake {
    let fake = fresh_machine();
    fake.exits("sh -c test", 1, "");
    publish_signed(&fake, "v2.0.0");
    fake
}

/// The release `tag` of tehas-app/tehas-factory on the fake code host as
/// the three tarball files only, a real gzip tar signed with the fixture
/// key holding the installer. The in-process check of the fetch holds the
/// fixture key under the `fakes` feature beside the vendored one, so no
/// key file is read and no key is asked of the host.
fn publish_signed(fake: &Fake, tag: &str) {
    let (files, _key) = common::signed_release(tag);
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let _ = fake.code.world.clone().release(tag, &files);
}

/// The release `tag`, its three files signed by the seeded key of `seed`:
/// good under the key it returns and refused under another.
fn publish_signed_of_key(fake: &Fake, tag: &str, seed: u8) -> String {
    let (files, key) = provision::layout::signed_tehas_release_of_key(
        seed,
        tag,
        &[(provision::layout::TEHAS_INSTALLER, common::INSTALLER_BYTES)],
    );
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let _ = fake.code.world.clone().release(tag, &files);
    key
}

/// The release v2.0.0 of tehas-app/tehas-factory on the fake code host, carrying
/// `files`, each holding its own name.
fn publish(fake: &Fake, files: &[String]) {
    let files: Vec<(&str, &[u8])> = files.iter().map(|f| (f.as_str(), f.as_bytes())).collect();
    let _ = fake.code.world.clone().release("v2.0.0", &files);
}

/// The calls of `fake` that a create stopping before the machine never
/// makes: no launch, no push, no run of the installer.
fn untouched_machine(fake: &Fake) {
    let calls = fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("port launch") || c.starts_with("port push")),
        "{calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("/install --version")),
        "{calls:#?}"
    );
}

/// How many of the code host's answers went to a stranger with no
/// credential: the view of the repository, the release read twice (its
/// files, then before the download) and each file once.
fn read_as_stranger(fake: &Fake) -> u64 {
    fake.code.world.sent_by(&Actor::Anonymous)
}

fn run_create(fake: &Fake, d: &Dirs, s: &settings::Settings) -> Result<Vec<String>, String> {
    let mut said = Vec::new();
    create(
        fake,
        s,
        &d.repo,
        &d.secrets,
        "acme-web",
        (INDUSTRY_VERSION, None),
        &mut |l: &str| {
            if fake.mark_check.get() && l.starts_with("check the tarball of tehas") {
                fake.keep_said(l);
            }
            said.push(l.to_owned());
        },
    )
    .map(|()| said)
}

#[test]
fn a_fresh_factory_from_a_release_is_downloaded_checked_installed_and_set_up() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.mark_check.set(true);
    let said = run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let find = |start: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(start))
            .unwrap_or_else(|| panic!("{start} not in {calls:#?}"))
    };
    let checked = find("said: check the tarball of tehas v2.0.0");
    let launch = find("port launch");
    let push = find("port push --recursive ");
    let install = find(&format!(
        "port exec acme-web: sh {RELEASE_FOLDER}/install --version v2.0.0 --from {RELEASE_FOLDER} tehas"
    ));
    let setup = calls
        .iter()
        .position(|c| {
            c.contains(
                "as tehas: /home/tehas/tehas/current/bin/tehas setup --repo acme/web \
                 --labelers alice --provider local --model small-model \
                 --endpoint https://models.example/v1",
            )
        })
        .expect("tehas setup with the instance's values");
    assert!(
        checked < launch && launch < push && push < install && install < setup,
        "the check here, then the machine, then the release and the installer on \
         it, then setup: {calls:#?}"
    );
    let download = said
        .iter()
        .position(|l| l == "download tehas v2.0.0 from tehas-app/tehas-factory")
        .expect("the download said");
    let check = said
        .iter()
        .position(|l| l == "check the tarball of tehas v2.0.0")
        .expect("the check said");
    assert!(download < check, "{said:#?}");
    assert!(
        check
            < said
                .iter()
                .position(|l| l == "push the release")
                .expect("the push said"),
        "the check holds before the release goes on the machine: {said:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("ask: cat")),
        "no key file is read: the vendored key is in the binary: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("minisign")),
        "industry checks the tarball in process: {calls:#?}"
    );
    assert!(
        calls[push].ends_with(&format!("acme-web{RELEASE_WORK}/")),
        "{}",
        calls[push]
    );
    assert_eq!(
        read_as_stranger(&fake),
        release_files("v2.0.0").len() as u64 + 2,
        "every file once, and the release twice: once for the names it carries, once \
         inside the download that takes them, all read as a stranger with no credential"
    );
    assert_eq!(
        fake.code.world.sent_by(&Actor::Ours(Scope::Files)),
        0,
        "no read of the release carries a token"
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
    // Past the check go the MCP server's restart and the one record
    // question of the create (tehas-app/tehas-factory#5226): the check
    // holds the last place among the install's own steps, and its line
    // the last two of what the run said.
    let check = calls.iter().rev().nth(2).unwrap();
    assert!(check.ends_with("as tehas: ./install.sh --check"), "{check}");
    assert_eq!(said[said.len() - 2], "install.sh --check");
}

/// A release publishing the three tarball files alone makes a factory:
/// the installer root runs is the member `host/release/install` of the
/// checked tarball, and the bytes pushed as `install` are its bytes, byte
/// for byte. No minisign of a loose installer runs.
#[test]
fn a_release_of_the_three_tarball_files_installs_from_the_checked_tarball() {
    let d = Dirs::new();
    // Bytes of this law alone: the port record of the run is its own,
    // and these bytes name the law whose tarball packs them.
    let installer =
        b"#!/bin/sh\n# the installer of the three tarball files law, bytes of this law alone\n";
    let fake = fresh_machine();
    fake.exits("sh -c test", 1, "");
    let (files, _key) = provision::layout::signed_tehas_release(
        "v2.0.0",
        &[(provision::layout::TEHAS_INSTALLER, installer)],
    );
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let _ = fake.code.world.clone().release("v2.0.0", &files);
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.starts_with("minisign")),
        "{calls:#?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("port push --recursive ") && c.contains("/tehas-release ")),
        "the release is pushed in: {calls:#?}"
    );
    // What this run's own port received as `install` of the release
    // folder: its bytes are that run's checked tarball's member, byte
    // for byte. Nothing outside the port answers here.
    let pushes = fake.port.pushed();
    let got: Vec<&[u8]> = pushes
        .iter()
        .filter(|(to, path, _)| {
            to.name() == "acme-web" && path.as_str() == format!("{RELEASE_FOLDER}/install")
        })
        .map(|(_, _, bytes)| bytes.as_slice())
        .collect();
    assert_eq!(
        got,
        vec![installer.as_slice()],
        "the installer pushed as install is the tarball's member",
    );
}

/// A tarball whose SHA-256 is not the one its `.sha256` names stops the
/// create before any machine step runs and before anything is pushed.
#[test]
fn a_tarball_whose_sum_does_not_match_stops_before_any_machine_step() {
    let d = Dirs::new();
    let fake = fresh_machine();
    fake.exits("sh -c test", 1, "");
    let tarball = provision::layout::tehas_tarball("v2.0.0");
    let (files, _key) = provision::layout::signed_tehas_release_with_sum(
        format!("{}  {tarball}\n", "0".repeat(64)).as_bytes(),
        "v2.0.0",
        &[(provision::layout::TEHAS_INSTALLER, common::INSTALLER_BYTES)],
    );
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let _ = fake.code.world.clone().release("v2.0.0", &files);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("SHA-256") && e.contains(&tarball), "{e}");
    untouched_machine(&fake);
}

/// A tarball signed by a fixture key that is not the vendored one stops
/// the create before any machine step runs and before anything is pushed:
/// the vendored key the binary carries is the only one that holds outside
/// the tests, no key is read from a file or from the download, and a
/// signature of a third key holds under neither.
#[test]
fn a_release_signed_by_another_key_stops_before_any_machine_step() {
    let d = Dirs::new();
    let fake = fresh_machine();
    fake.exits("sh -c test", 1, "");
    let _other = publish_signed_of_key(&fake, "v2.0.0", 23);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("the signature does not hold"), "{e}");
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.starts_with("ask: cat")),
        "no key file is read: {calls:#?}"
    );
    untouched_machine(&fake);
}

/// A trusted comment naming another tag, or another file, stops the create
/// before any machine step runs and before anything is pushed: the
/// signature holds only as the tarball of this tag.
#[test]
fn a_trusted_comment_of_another_tag_or_file_stops_before_any_machine_step() {
    let tarball = provision::layout::tehas_tarball("v2.0.0");
    for comment in [
        format!("tehas v2.0.1 {tarball}"),
        "tehas v2.0.0 other-file".to_string(),
    ] {
        let d = Dirs::new();
        let fake = fresh_machine();
        fake.exits("sh -c test", 1, "");
        let (files, _key) = provision::layout::signed_tehas_release_under_comment(
            &comment,
            "v2.0.0",
            &[(provision::layout::TEHAS_INSTALLER, common::INSTALLER_BYTES)],
        );
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let _ = fake.code.world.clone().release("v2.0.0", &files);
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(e.contains("signed as") && e.contains(&comment), "{e}");
        untouched_machine(&fake);
    }
}

/// A checked tarball with no `host/release/install` stops the create
/// before any machine step runs and before anything is pushed: the refusal
/// names the member that is not there.
#[test]
fn a_tarball_without_the_installer_stops_before_any_machine_step() {
    let d = Dirs::new();
    let fake = fresh_machine();
    fake.exits("sh -c test", 1, "");
    let (files, _key) = provision::layout::signed_tehas_release("v2.0.0", &[]);
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let _ = fake.code.world.clone().release("v2.0.0", &files);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains(provision::layout::TEHAS_INSTALLER),
        "{e} names the member",
    );
    untouched_machine(&fake);
}

/// What `~/tehas/current` points at is a link under the factory's own
/// home: a create does not read it to decide whether to install, because
/// nothing a login user can write decides what root runs
/// (tehas-app/tehas-industry#2667). A link that claims the tag changes
/// nothing: the release is fetched, checked, pushed into the fresh
/// directory root made, and its installer run from there, as on any other
/// create.
#[test]
fn the_create_runs_the_installer_whatever_the_current_link_claims() {
    let d = Dirs::new();
    // A machine that is entirely there, tehas at the tag among it: each
    // question about the machine answers as a machine in place does, the
    // link of the release among them.
    let fake = Fake::default();
    publish_signed(&fake, "v2.0.0");
    let said = run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("gh ") || c.starts_with("minisign "))
    );
    assert!(
        calls.iter().any(|c| {
            c.contains(&format!(
                "sh {RELEASE_FOLDER}/install --version v2.0.0 --from {RELEASE_FOLDER} tehas"
            ))
        }),
        "the installer runs over the link's claim of the tag: {calls:#?}"
    );
    assert!(
        said.iter()
            .any(|l| l == "check the tarball of tehas v2.0.0"),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|l| l == "tehas v2.0.0 is installed"),
        "the link decides nothing: {said:?}"
    );
    assert!(
        calls.iter().any(|c| c.contains("instance/instance.env")),
        "the files are applied again"
    );
    assert!(
        calls.iter().any(|c| c.contains("/bin/tehas setup ")),
        "and setup, which changes nothing that is right"
    );
    // Past the check go the MCP server's restart and the one record
    // question of the create (tehas-app/tehas-factory#5226): the check
    // holds the last place among the install's own steps.
    assert!(
        calls
            .iter()
            .rev()
            .nth(2)
            .unwrap()
            .ends_with("./install.sh --check")
    );
}

// --- The factory's own check of instance.env (#809) ------------------------

/// The end of the line that hands the console of the machine's release the
/// values to check.
const VALID_ASKED: &str = "/home/tehas/tehas/current/libexec/console settings valid";

/// The rules a tehas release prints, cut to what these tests
/// use: the shape is host/docs/api.md's "Settings rules".
const RULES: &str = r#"{"api":1,"required":["TEHAS_REPO"],"roles":["DEVELOPER"],"settings":[
{"name":"TEHAS_REPO","rule":"repo","when":"required","default":null,"reason":"expected owner/name"},
{"name":"TEHAS_INDEXING","rule":"one-of","when":"always","default":"0","words":["0","1"],"reason":"expected 0 or 1"}]}"#;

/// A machine already at the tag, whose release answers `rules` for its
/// settings rules.
fn machine_with_rules(rules: &str) -> Fake {
    let fake = Fake::default();
    // The create always installs the release: the default tag's release is
    // on the fake code host, and its installer runs over the machine in
    // place.
    publish_signed(&fake, "v2.0.0");
    fake.answers_with(RULES_ASKED, ran(0, rules.as_bytes(), ""));
    fake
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
        stderr_bytes: 0,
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
        .any(|c| c.starts_with("port push ") && c.contains("instance/instance.env"))
}

#[test]
fn a_release_with_settings_rules_checks_the_pushed_instance_env_with_its_console_first() {
    let d = Dirs::new();
    let fake = machine_with_rules(RULES);
    fake.valid(takes_all);
    let said = run_create(&fake, &d, &d.release()).unwrap();
    assert!(
        said.contains(&"tehas v2.0.0 takes instance.env".to_owned()),
        "{said:?}"
    );
    let calls = fake.calls();
    let valid = calls
        .iter()
        .position(|c| c.contains(" with input: ") && c.ends_with(VALID_ASKED))
        .expect("the console is asked");
    let push = calls
        .iter()
        .position(|c| c.starts_with("port push ") && c.contains("instance/instance.env"))
        .expect("the file is pushed");
    assert!(valid < push, "checked before it is pushed: {calls:#?}");
    assert!(
        calls[valid].contains(" as tehas "),
        "as the factory's user: {}",
        calls[valid]
    );
    let pairs = pairs_of(&fake.input_of(VALID_ASKED).unwrap());
    // The values of the file as pushed: the factory's own and the lines
    // industry adds, each once.
    for want in [
        ("TEHAS_REPO", "acme/web"),
        ("TEHAS_ALLOWED_LABELERS", "alice"),
        ("TEHAS_MAX_CYCLES", "1"),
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
    fake.valid(refuses_repo);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.ends_with("instance.env: tehas v2.0.0 refuses: TEHAS_REPO: \"expected owner/name\""),
        "{e}"
    );
    assert!(!the_instance_env_was_pushed(&fake), "{:#?}", fake.calls());
    assert!(!fake.calls().iter().any(|c| c.contains("/bin/tehas setup ")));
}

#[test]
fn a_setting_the_factorys_rules_require_and_the_file_leaves_out_stops_the_create() {
    let d = Dirs::new();
    let rules = RULES.replace(
        r#""required":["TEHAS_REPO"]"#,
        r#""required":["TEHAS_REPO","TEHAS_NEW_REQUIRED"]"#,
    );
    let fake = machine_with_rules(&rules);
    fake.valid(takes_all);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.ends_with("tehas v2.0.0 refuses: TEHAS_NEW_REQUIRED is not set"),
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

/// The environment the console was asked `settings valid` on, as
/// `NAME=value`.
fn console_env(fake: &Fake) -> Vec<String> {
    fake.port
        .calls()
        .iter()
        .find_map(|c| match c {
            Call::Exec(_, run, Some(_)) if command_line(run).ends_with(VALID_ASKED) => Some(
                run.env
                    .iter()
                    .map(|(k, v)| format!("{}={v}", k.as_str()))
                    .collect(),
            ),
            _ => None,
        })
        .expect("the console is asked")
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
        fake.valid(refuses_a_gate_in_a_tree);
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(
            e.ends_with(
                "tehas v2.0.0 refuses: TEHAS_LOW_GATE: \"expected a command outside the tehas home, the instance directory and the work repository\""
            ),
            "{tree}: {e}"
        );
        assert!(!the_instance_env_was_pushed(&fake), "{tree}");
        let env = console_env(&fake);
        for (name, path) in TREES {
            assert!(
                env.contains(&format!("{name}={path}")),
                "{name} on the console's environment: {env:?}"
            );
        }
    }
}

#[test]
fn the_factorys_own_trees_in_instance_env_are_the_ones_the_console_is_told() {
    let d = Dirs::new();
    with_instance_lines(&d, "TEHAS_WORK_REPO=/srv/web\n");
    let fake = machine_with_rules(RULES);
    fake.valid(takes_all);
    run_create(&fake, &d, &d.release()).unwrap();
    let env = console_env(&fake);
    for want in ["TEHAS_WORK_REPO=/srv/web", "TEHAS_HOME=/home/tehas/tehas"] {
        assert!(env.contains(&want.to_owned()), "{want} in {env:?}");
    }
}

#[test]
fn a_home_of_its_own_carries_into_the_work_repository_and_the_instance_dir_is_its_own() {
    let d = Dirs::new();
    with_instance_lines(&d, "TEHAS_HOME=/srv/tehas\nTEHAS_INSTANCE_DIR=/srv/inst/\n");
    let fake = machine_with_rules(RULES);
    fake.valid(takes_all);
    run_create(&fake, &d, &d.release()).unwrap();
    let env = console_env(&fake);
    for want in [
        "TEHAS_HOME=/srv/tehas",
        "TEHAS_INSTANCE_DIR=/srv/inst",
        "TEHAS_WORK_REPO=/srv/tehas/repos/web",
    ] {
        assert!(env.contains(&want.to_owned()), "{want} in {env:?}");
    }
}

#[test]
fn a_tree_industry_cannot_name_stops_the_create_before_the_console_is_asked() {
    let d = Dirs::new();
    with_instance_lines(&d, "TEHAS_WORK_REPO=$HOME/repos/web\n");
    let fake = machine_with_rules(RULES);
    fake.valid(takes_all);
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
        fake.valid(takes_all);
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
        fake.valid(takes_all);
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
    fake.valid(answers_short);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("check instance.env with tehas's rules: "), "{e}");
    assert!(!the_instance_env_was_pushed(&fake));

    let d = Dirs::new();
    let fake = machine_with_rules(RULES);
    fake.exits(VALID_ASKED, 1, "console: broken");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("check instance.env with tehas's rules: "), "{e}");
    assert!(!the_instance_env_was_pushed(&fake));
}

#[test]
fn a_console_without_the_rules_verb_stops_the_create_before_the_push() {
    let d = Dirs::new();
    let fake = Fake::default();
    publish_signed(&fake, "v2.0.0");
    fake.exits(RULES_ASKED, 64, "");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("ask tehas for its settings rules: "), "{e}");
    assert!(!fake.calls().iter().any(|c| c.ends_with(VALID_ASKED)));
    assert!(!the_instance_env_was_pushed(&fake));
    assert!(!fake.calls().iter().any(|c| c.contains("/bin/tehas setup ")));
}

#[test]
fn a_console_that_will_not_say_its_rules_stops_the_create() {
    let d = Dirs::new();
    let fake = Fake::default();
    publish_signed(&fake, "v2.0.0");
    fake.exits(RULES_ASKED, 1, "console: cannot read");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("ask tehas for its settings rules: "), "{e}");
    assert!(!the_instance_env_was_pushed(&fake));
}

/// A release lacking one of the three tarball files stops the create with
/// that file named, and nothing is touched: industry installs from a
/// release tarball with its sum and signature, and never asks again for a
/// loose installer or its signature.
#[test]
fn a_release_lacking_a_tarball_file_names_it_and_touches_no_machine() {
    let tarball = provision::layout::tehas_tarball("v2.0.0");
    let three = [
        tarball.clone(),
        format!("{tarball}.sha256"),
        format!("{tarball}.minisig"),
    ];
    for missing in &three {
        let d = Dirs::new();
        let fake = fresh_machine();
        fake.exits("sh -c test", 1, "");
        let present: Vec<String> = three.iter().filter(|f| *f != missing).cloned().collect();
        publish(&fake, &present);
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(
            e.contains(&format!("lacks {missing};"))
                && e.contains("industry installs from a release tarball"),
            "{e}"
        );
        assert!(
            !e.contains("install.minisig") && !e.contains("lacks install"),
            "never a loose installer: {e}"
        );
        untouched_machine(&fake);
    }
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

/// The signed rc.1 does not require the retired control-issue setting, and
/// industry renders no line for it: a new factory without one creates and
/// is pushed without one.
#[test]
fn a_new_factory_without_the_retired_control_issue_setting_is_pushed_without_it() {
    let d = Dirs::new();
    std::fs::write(
        d.repo.join("factories/acme-web/instance.env"),
        ENV.replace("TEHAS_CONTROL_ISSUE=1\n", ""),
    )
    .unwrap();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    assert!(!env.contains("TEHAS_CONTROL_ISSUE"), "{env}");
    assert!(env.contains("TEHAS_REPO=acme/web"), "{env}");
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
        adapter_listen: None,
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: None,
        adapter_cert_next: None,
        adapter_server_spki: Vec::new(),
    });
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    assert!(
        calls.iter().any(|c| c.contains(
            "tehas setup --repo acme/web --labelers alice --provider local \
             --model small-model --endpoint http://192.0.2.1:8480/main/v1"
        )),
        "{calls:#?}"
    );
    assert!(!calls.iter().any(|c| c.contains(GATEWAY_KEY)));
}

#[test]
fn a_tokens_file_readable_by_root_alone_is_private() {
    use provision::create::readable_by_others;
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
        std::fs::write(&own, format!("{}={key}\n", settings::GITHUB_APP_KEY)).unwrap();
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
        fake.pushed()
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
    setup.app_key = Some(provision::create::app_key_for_setup("tehas"));
    let key = provision::Secret::new(APP_KEY);
    let mut src = sources(&files, From::Release { setup: &setup });
    src.app_key = Some(&key);
    let steps = install_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &src,
    )
    .unwrap();
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        order,
        [
            "make ~/.config/tehas",
            "push instance.env",
            "point tehas at the instance",
            "push the tokens",
            "push the app's key",
            SETUP_STEP,
            "remove the app key setup was given",
            "enable the cleaner's timer",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            LEVEL_TOOLS,
            FOLLOW_UPS,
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
        "port put acme-web/home/tehas/.config/tehas/github-app.pem.setup \
         as tehas:tehas mode 0600"
    );
    let rm = steps
        .iter()
        .find(|s| s.what == "remove the app key setup was given")
        .unwrap();
    assert_eq!(
        args(rm),
        "port exec acme-web in /home/tehas as tehas: rm -f -- /home/tehas/.config/tehas/github-app.pem.setup"
    );
    // On the upstream path setup is given no key, so none is pushed and
    // none removed (#1773).
    setup.app_key = None;
    let mut src = sources(&files, From::Release { setup: &setup });
    src.app_key = None;
    let steps = install_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &src,
    )
    .unwrap();
    assert!(
        !steps.iter().any(|s| s.what.contains("key")),
        "{:?}",
        steps.iter().map(|s| &s.what).collect::<Vec<_>>()
    );
    assert!(!setup.args().iter().any(|a| a.starts_with("--app")));
}

#[test]
fn from_a_checkout_the_apps_key_goes_where_tehas_reads_it() {
    let files = ["instance.env".to_owned()];
    let key = provision::Secret::new(APP_KEY);
    let mut src = sources(&files, checkout());
    src.app_key = Some(&key);
    let steps = install_steps(
        &machine(),
        Ids {
            uid: 1001,
            gid: 1002,
        },
        &src,
    )
    .unwrap();
    let push = steps
        .iter()
        .find(|s| s.what == "push the app's key")
        .unwrap();
    assert_eq!(
        args(push),
        "port put acme-web/home/tehas/.config/tehas/github-app.pem \
         as tehas:tehas mode 0600"
    );
    assert!(
        !steps
            .iter()
            .any(|s| s.what.starts_with("remove the app key"))
    );
}

#[test]
fn the_apps_key_is_never_pushed_to_a_factory_as_a_variable() {
    assert!(settings::secrets::is_industry_env(settings::GITHUB_APP_KEY));
    // On the upstream path the key reaches the factory in no form: no file
    // pushed holds its name, its text or its base64 (#1773).
    let d = Dirs::new();
    let (fake, r) = create_held_to(&d, &beside(&d, named_listener()), Some(upstream_open()));
    r.unwrap();
    let pushed = fake.pushed();
    assert!(!pushed.is_empty());
    let body: String = APP_KEY
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .collect();
    for (to, text) in pushed {
        for key in [settings::GITHUB_APP_KEY, body.as_str(), &b64(APP_KEY)] {
            assert!(!text.contains(key), "{to} holds the App key");
        }
        // The one key a factory on the path is given is its client key, to
        // root's file for it alone (#2634).
        if to != format!("acme-web{CLIENT_KEY}") {
            assert!(!text.contains("PRIVATE KEY"), "{to} holds a key");
        }
    }
}

/// The lines `settings::view::instance_env` writes before the size's: the app
/// industry acts as.
const ID_LINES: &str = "# Set by industry: the app it acts as.\n\
                        TEHAS_GITHUB_APP_ID=5452597\n";

/// [`ID_LINES`] for a tag that reads the app under tehas 2.2's name, such
/// as [`PAST_THE_KIT`] (tehas-app/tehas-industry#3181).
const ID_LINES_2_2: &str = "# Set by industry: the app it acts as.\n\
                            TEHAS_ADAPTER_APP_ID=5452597\n";

/// The line industry writes for a factory whose own `instance.env` sets no
/// TEHAS_HOST_ADDR, so the host's front proxy reaches its dashboard (#2941).
const HOST_LINES: &str = "# Set by industry: the dashboard listens on every address of the machine.\n\
                          TEHAS_HOST_ADDR=0.0.0.0\n";

#[test]
fn create_writes_the_host_address_a_factory_does_not_set() {
    let d = Dirs::new();
    let own = std::fs::read_to_string(d.repo.join("factories/acme-web/instance.env")).unwrap();
    assert!(!own.contains("TEHAS_HOST_ADDR"), "{own}");
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    assert!(env.contains(HOST_LINES), "{env}");
    let set: Vec<&str> = env
        .lines()
        .filter(|l| l.starts_with("TEHAS_HOST_ADDR="))
        .collect();
    assert_eq!(set, ["TEHAS_HOST_ADDR=0.0.0.0"], "{env}");
    // The settings repository's file stays as the person wrote it.
    assert_eq!(
        std::fs::read_to_string(d.repo.join("factories/acme-web/instance.env")).unwrap(),
        own
    );
}

/// The copy `upgrade_files` would push for the factory acme-web of `d`
/// whose own `instance.env` is `own`.
fn upgrade_copy(d: &Dirs, own: &str) -> String {
    let path = d.repo.join("factories/acme-web/instance.env");
    std::fs::write(&path, own).unwrap();
    let f = d.release().factories["acme-web"].clone();
    let src = upgrade_files(&f, app_2_1(), None, "TEHAS_X=1\n", &[], &[], None).unwrap();
    let steps = src
        .push_steps(
            &machine(),
            Ids {
                uid: 1001,
                gid: 1002,
            },
        )
        .unwrap();
    let copy = std::fs::read_to_string(push_of(&steps[0]).0).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        own,
        "the upgrade never writes the settings repository's file"
    );
    copy
}

#[test]
fn an_upgrade_adds_the_host_address_when_it_is_missing() {
    let d = Dirs::new();
    let copy = upgrade_copy(&d, ENV);
    assert!(copy.starts_with(&format!("{ENV}{HOST_LINES}")), "{copy}");
    assert_eq!(copy.matches("TEHAS_HOST_ADDR").count(), 1, "{copy}");
}

#[test]
fn an_upgrade_keeps_a_host_address_set_by_hand_byte_for_byte() {
    let d = Dirs::new();
    for line in [
        "TEHAS_HOST_ADDR=198.51.100.40\n",
        "export TEHAS_HOST_ADDR=\"192.0.2.7\"   # the host's own bridge\n",
        "TEHAS_HOST_ADDR=\n",
    ] {
        let own = format!("{ENV}{line}");
        let copy = upgrade_copy(&d, &own);
        assert!(
            copy.starts_with(&format!("{own}# Set by industry: the app it acts as.\n")),
            "the hand line as it was, and no line of industry's beside it: {copy}"
        );
        assert_eq!(copy.matches("TEHAS_HOST_ADDR").count(), 1, "{copy}");
    }
}

#[test]
fn an_upgrade_writes_nothing_for_a_host_address_already_there() {
    let d = Dirs::new();
    let own = format!("{ENV}TEHAS_HOST_ADDR=0.0.0.0\n");
    let copy = upgrade_copy(&d, &own);
    assert_eq!(
        copy,
        format!("{own}{ID_LINES}# Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n"),
    );
    assert!(!copy.contains(HOST_LINES), "{copy}");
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
    // The copy pushed names the industry's app alone: tehas looks the
    // installation up itself.
    assert!(env.contains(ID_LINES), "{env}");
    for gone in ["other-app", "GH_TOKEN", "older than"] {
        assert!(!env.contains(gone), "{gone} in {env}");
    }
    let pushed = fake.pushed();
    let (_, tokens) = pushed
        .iter()
        .find(|(k, _)| k.ends_with(".config/tehas/env"))
        .expect("the tokens");
    assert!(!tokens.contains("GH_TOKEN"), "{tokens}");
    let calls = fake.calls();
    let key = calls
        .iter()
        .find(|c| c.starts_with("port put ") && c.contains("github-app.pem.setup"))
        .expect("the key is pushed");
    assert!(key.ends_with("mode 0600"), "{key}");
}

/// The create pushes the app under the name the factory's tag reads: the
/// 2.1 name for a 2.1 tag, which reads it alone, and tehas 2.2's from the
/// first release that reads it, which warns on every call that reads the
/// old one. One name each, never both (tehas-app/tehas-industry#3181).
#[test]
fn a_create_names_the_app_as_the_factorys_tag_reads_it() {
    for (tag, name, not) in [
        ("v2.1.3", OLD_APP_ID, "TEHAS_ADAPTER_APP_ID"),
        ("v2.2.0-alpha.9", OLD_APP_ID, "TEHAS_ADAPTER_APP_ID"),
        ("v2.2.0-alpha.10", "TEHAS_ADAPTER_APP_ID", OLD_APP_ID),
        ("v2.2.1", "TEHAS_ADAPTER_APP_ID", OLD_APP_ID),
    ] {
        let d = Dirs::new();
        let fake = fresh_machine();
        fake.exits("sh -c test", 1, "");
        publish_signed(&fake, tag);
        let mut s = d.release();
        s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
        run_create(&fake, &d, &s).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let env = Dirs::instance_env_pushed(&fake);
        let line = format!("# Set by industry: the app it acts as.\n{name}=5452597\n");
        assert!(env.contains(&line), "{tag}: {env}");
        assert!(!env.contains(not), "{tag}: {env}");
    }
}

#[test]
fn create_passes_app_id_and_key_to_setup() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    assert!(
        calls.iter().any(|c| c.contains(
            "tehas setup --repo acme/web --labelers alice --provider local \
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

/// The release read carries no credential: every answer went to a
/// stranger, none to the operator or to a minted token, and no token of
/// any kind reaches a command line.
#[test]
fn a_release_is_read_as_a_stranger_with_no_token() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    assert!(read_as_stranger(&fake) > 0, "read as a stranger");
    assert_eq!(
        fake.code.world.sent_by(&Actor::Operator),
        0,
        "never as the operator"
    );
    assert_eq!(
        fake.code.world.sent_by(&Actor::Ours(Scope::Files)),
        0,
        "never with a token"
    );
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
    assert!(e.contains("INDUSTRY_ADAPTER_APP_KEY"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());

    d.with_key(&b64("not a key"));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("not an RSA private key"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

/// A create gives the machine the app's key whole and byte for byte. While it
/// runs, and once it is over or has died at its last step, no file of the
/// host's temporary folder holds a part of the key, and no file that holds it
/// is pushed. Nothing the create says or asks shows it.
#[test]
fn a_create_keeps_the_app_key_out_of_every_file_here() {
    if !common::alone("create::a_create_keeps_the_app_key_out_of_every_file_here") {
        return;
    }
    let to = "acme-web/home/tehas/.config/tehas/github-app.pem";
    for (release, dies) in [(true, false), (true, true), (false, false), (false, true)] {
        let case = format!("from a release {release}, dies {dies}");
        let d = Dirs::new();
        let own = d.repo.parent().unwrap();
        let (fake, s, to) = match release {
            true => (fresh_release_machine(), d.release(), format!("{to}.setup")),
            false => (fresh_machine(), d.settings(), to.to_owned()),
        };
        if dies {
            fake.exits("./install.sh --check", 1, "");
        }
        let looks = common::look_for_key(&fake.port, own, APP_KEY);
        let r = run_create(&fake, &d, &s);
        assert_eq!(r.is_err(), dies, "{case}: {r:?}");
        let (all, with_key, found) = looks.lock().unwrap().clone();
        assert!(found.is_empty(), "{case}: the key is in {found:#?}");
        let left = common::files_with_key(&std::env::temp_dir(), own, APP_KEY);
        assert!(left.is_empty(), "{case}: the key is left in {left:#?}");
        for (_, to, body) in fake.port.pushed() {
            let from_a_file = common::holds_key(&body, APP_KEY);
            assert!(!from_a_file, "{case}: pushed from a file: {to:?}");
        }
        let whole = fake.pushed().get(&to).is_some_and(|k| k == APP_KEY);
        assert!(whole, "{case}: {to} is the whole key and nothing more");
        assert!(
            all > with_key && with_key > 0,
            "{case}: {all} looks, {with_key}"
        );
        let shown = format!("{r:?} {:?} {:?}", fake.calls(), fake.port.calls());
        let is_shown = common::holds_key(shown.as_bytes(), APP_KEY);
        assert!(!is_shown, "{case}: the key is shown");
        if dies {
            // The next create goes through, and gives the whole key again.
            let again = if release {
                fresh_release_machine()
            } else {
                fresh_machine()
            };
            let r = run_create(&again, &d, &s);
            assert!(r.is_ok(), "{case}: the create after it: {r:?}");
            let whole = again.pushed().get(&to).is_some_and(|k| k == APP_KEY);
            assert!(whole, "{case}: the create after it gives the whole key");
            let left = common::files_with_key(&std::env::temp_dir(), own, APP_KEY);
            assert!(left.is_empty(), "{case}: the key is left in {left:#?}");
        }
    }
}

/// A create on the adapter upstream's path gives the machine the factory's
/// tokens and the client's key whole, at their places. While it runs, and once
/// it is over or has died at its last step, no file of the host's temporary
/// folder holds a part of either, no file that holds one is pushed, and
/// nothing the create says or asks shows one.
#[test]
fn a_create_keeps_the_tokens_and_the_client_key_out_of_every_file_here() {
    if !common::alone("create::a_create_keeps_the_tokens_and_the_client_key_out_of_every_file_here")
    {
        return;
    }
    for (release, dies) in [(true, false), (true, true), (false, false), (false, true)] {
        let d = Dirs::new();
        let token = format!("TEHAS_MODEL_KEY_MAIN={}\n", common::TOKEN);
        d.layer("acme-web.env", &format!("{}{token}", own_layer()));
        let own = d.repo.parent().unwrap();
        let mut s = beside(&d, named_listener());
        let fake = if release {
            fresh_release_machine()
        } else {
            s.backend = d.settings().backend;
            fresh_machine()
        };
        publish_checked(&fake);
        *fake.words.borrow_mut() = Some(upstream_open());
        if dies {
            fake.exits("./install.sh --check", 1, "");
        }
        let keys = [common::TOKEN, common::CLIENT_KEY_PEM];
        let looks = keys.map(|key| common::look_for_key(&fake.port, own, key));
        let r = run_create(&fake, &d, &s);
        assert_eq!(r.is_err(), dies, "from a release {release}: {r:?}");
        let shown = format!("{r:?} {:?} {:?}", fake.calls(), fake.port.calls());
        let files = [format!("{CONFIG}/env"), CLIENT_KEY.to_owned()];
        for ((key, looks), to) in keys.into_iter().zip(looks).zip(&files) {
            let case = format!("{to}, from a release {release}, dies {dies}");
            let (all, with_key, found) = looks.lock().unwrap().clone();
            assert!(found.is_empty(), "{case}: it is in {found:#?}");
            assert!(all > with_key && with_key > 0, "{case}: {all}, {with_key}");
            let left = common::files_with_key(&std::env::temp_dir(), own, key);
            assert!(left.is_empty(), "{case}: it is left in {left:#?}");
            for (_, at, body) in fake.port.pushed() {
                let from_a_file = common::holds_key(&body, key);
                assert!(!from_a_file, "{case}: pushed from a file: {at:?}");
            }
            let put = fake.pushed()[&format!("acme-web{to}")].clone();
            if key == common::TOKEN {
                assert!(put.contains(&token), "{case}: not whole");
            } else {
                assert!(put == key, "{case}: not whole, or more");
            }
            let is_shown = common::holds_key(shown.as_bytes(), key);
            assert!(!is_shown, "{case}: it is shown");
        }
    }
}

/// A machine that refuses the tokens or the client's key, or whose answer to
/// one is lost, has its previous files back byte for byte, and the create's
/// words name the step and show neither.
#[test]
fn a_machine_that_refuses_the_tokens_or_the_client_key_has_what_it_had() {
    let tokens = ("push the tokens", "a put of a user's file");
    let key = (
        "push the adapter upstream's client key",
        "a put of a file of root's",
    );
    for (release, order) in [(true, [key, tokens]), (false, [tokens, key])] {
        for (n, (what, bound)) in order.into_iter().enumerate() {
            for lost in [false, true] {
                let case = format!("{what}, from a release {release}, lost {lost}");
                let d = Dirs::new();
                let (fake, mut s) = on_the_key_path_to_install(&d, true);
                if !release {
                    s.backend = d.settings().backend;
                }
                let held = || [CONFIG, CLIENT_DIR].map(|at| fake.files_under(at));
                let before = held();
                if lost {
                    fake.port
                        .lose_answer(MachineOp::Put, Times::Nth(n), LostAs::NoAnswer);
                } else {
                    let full =
                        MachineFault::Refused(Refusal::Invalid, Said::new("the disk is full"));
                    fake.port.fail(MachineOp::Put, Times::Nth(n), full);
                }
                let e = run_create(&fake, &d, &s).unwrap_err();
                assert!(e.contains(&format!("{what}: ")), "{case}: {e}");
                let slow = format!("no answer in 120s, the bound on {bound}");
                assert_eq!(e.contains(&slow), lost, "{case}: {e}");
                let back = [
                    "previous files are back",
                    "files are as they were before the run",
                ];
                assert!(back.iter().any(|b| e.contains(b)), "{case}: {e}");
                assert_eq!(held(), before, "{case}");
                let shown = common::holds_key(e.as_bytes(), common::CLIENT_KEY_PEM);
                assert!(!shown, "{case}: shown");
            }
        }
    }
}

/// A machine that refuses the app's key, or whose answer to it is lost, has
/// its previous files back byte for byte, the key it had among them, and the
/// create's words name the step and show no key.
#[test]
fn a_machine_that_refuses_the_app_key_has_the_one_it_had() {
    for (release, lost) in [(true, false), (true, true), (false, false), (false, true)] {
        let case = format!("from a release {release}, the answer lost {lost}");
        let d = Dirs::new();
        let fake = running_factory();
        fake.file(&format!("{CONFIG}/github-app.pem"), "the key it had\n");
        let before = fake.files_under(CONFIG);
        // What a put that was killed left goes with the files of this run.
        for part in [".github-app.pem.new", ".github-app.pem.setup.new"] {
            fake.file(&format!("{CONFIG}/{part}"), APP_KEY);
        }
        if lost {
            let how = LostAs::NoAnswer;
            fake.port.lose_answer(MachineOp::Put, Times::Nth(1), how);
        } else {
            let full = MachineFault::Refused(Refusal::Invalid, Said::new("the disk is full"));
            fake.port.fail(MachineOp::Put, Times::Nth(1), full);
        }
        let s = if release { d.release() } else { d.settings() };
        let e = run_create(&fake, &d, &s).unwrap_err();
        assert!(e.starts_with("push the app's key: "), "{case}: {e}");
        let slow = "no answer in 120s, the bound on a put of a user's file";
        assert_eq!(e.contains(slow), lost, "{case}: {e}");
        assert!(e.contains("previous files are back"), "{case}: {e}");
        assert_eq!(fake.files_under(CONFIG), before, "{case}");
        assert!(!common::holds_key(e.as_bytes(), APP_KEY), "{case}: shown");
    }
}

/// The steps of an install show no part of the app's key, of the tokens or of
/// the client's key.
#[test]
fn the_steps_of_an_install_show_no_key() {
    let files = ["instance.env".to_owned()];
    let key = provision::Secret::new(APP_KEY);
    let mut src = sources(&files, checkout());
    src.app_key = Some(&key);
    let ids = Ids {
        uid: 1001,
        gid: 1002,
    };
    let steps = install_steps(&machine(), ids, &src).unwrap();
    let tokens = provision::Secret::new(common::TOKEN);
    src.env = &tokens;
    let (_files, up) = common::example_upstream();
    src.upstream = provision::create::UpstreamClient::On {
        upstream: &up,
        cert: Path::new("/tmp/x/client.pem"),
    };
    let on = install_steps(&machine(), ids, &src).unwrap();
    let whats: Vec<&str> = on.iter().map(|s| s.what.as_str()).collect();
    for what in ["push the tokens", "push the adapter upstream's client key"] {
        assert!(whats.contains(&what), "{what} not in {whats:#?}");
    }
    let shown = format!(
        "{:?} {steps:?} {:?} {:?} {on:?}",
        src.app_key, src.env, src.upstream
    );
    for key in [common::TOKEN, common::CLIENT_KEY_PEM] {
        assert!(!common::holds_key(shown.as_bytes(), key), "it is shown");
    }
    assert!(shown.contains("Secret(..)"), "the key is among them");
    assert!(!common::holds_key(shown.as_bytes(), APP_KEY), "it is shown");
}

/// The user and the group that run this, as `chown` takes them.
fn me() -> String {
    let id = |flag: &str| {
        let out = Command::new("id").arg(flag).output().unwrap().stdout;
        String::from_utf8(out).unwrap().trim().to_owned()
    };
    format!("{}:{}", id("-u"), id("-g"))
}

/// The line that writes [`APP_KEY`] at `at` for `owner` from standard input,
/// from its `sh` on: who runs it in the machine is cut out, and the rest runs
/// here. Only root gives a file to root: here it is given to who runs this.
fn put_line(at: &std::path::Path, owner: &Owner) -> Vec<String> {
    let port = FakeMachines::new();
    port.machine(&target(), Presence::Running);
    let to = provision::PutFile {
        alone: false,
        path: GuestPath::new(at.to_str().unwrap()).unwrap(),
        owner: owner.clone(),
        mode: provision::Mode::new(0o600).unwrap(),
    };
    port.put(&target(), &to, &provision::Secret::new(APP_KEY))
        .unwrap();
    let mut line = common::guest_lines(&port).remove(0);
    let sh = line.iter().position(|w| w == "sh").unwrap();
    let line = line.split_off(sh).into_iter();
    line.map(|w| if w == "root:root" { me() } else { w })
        .collect()
}

/// A user's file that cannot be written whole, on a disk that takes no more,
/// or that has a folder in its place, is refused: what was there stays as it
/// was, and nothing of the new one is left, beside it or in the folder.
#[test]
fn a_put_that_cannot_be_done_leaves_no_part_of_the_file() {
    let names = |dir: &std::path::Path| -> Vec<_> {
        let all = std::fs::read_dir(dir).unwrap();
        all.map(|e| e.unwrap().file_name()).collect()
    };
    for folder in [false, true] {
        let dir = testing::TestDir::new("industry-user-put-refused");
        let home = std::fs::canonicalize(&dir).unwrap();
        let (at, input) = (
            home.join("key"),
            testing::TestDir::new("industry-user-put-in"),
        );
        let input = input.path().join("in");
        std::fs::write(&input, APP_KEY).unwrap();
        // With the signal ignored, a write past the limit fails as one on a
        // full disk does.
        let limit = if folder {
            std::fs::create_dir(&at).unwrap();
            ""
        } else {
            std::fs::write(&at, "the key it had\n").unwrap();
            "trap '' XFSZ; ulimit -f 1; "
        };
        let out = Command::new("sh")
            .args(["-c", &format!("{limit}exec \"$@\""), "sh"])
            .args(put_line(&at, &Owner::User(tehas())))
            .stdin(std::fs::File::open(&input).unwrap())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(names(&home), ["key"], "folder {folder}: {said}");
        if folder {
            assert!(names(&at).is_empty(), "it is put in the folder");
        } else {
            assert_eq!(std::fs::read_to_string(&at).unwrap(), "the key it had\n");
            let why = format!("not the {} bytes expected", APP_KEY.len());
            assert!(said.contains(&why), "{said}");
        }
        assert!(!out.status.success(), "folder {folder}: {said}");
    }
}

/// The lines that write a user's file and root's from standard input, as a
/// plain user runs them: what is written is readable by its owner alone from
/// the first byte, the file that is there stays whole until all of the new one
/// is there, and stays for good when the input ends early, at nothing or half
/// way. A link at the place is replaced, and what it points to is not
/// touched.
#[test]
fn a_put_that_ends_early_leaves_the_file_that_was_there() {
    use std::io::Write as _;
    use std::os::unix::fs::MetadataExt as _;
    let dir = testing::TestDir::new("industry-user-put-cut");
    let home = std::fs::canonicalize(&dir).unwrap();
    let mine = std::fs::metadata(&home).unwrap().uid();
    let (at, beside) = (home.join("key"), home.join(".key.new"));
    let elsewhere = home.join("elsewhere");
    let lines = [Owner::User(tehas()), Owner::Root].map(|owner| put_line(&at, &owner));
    for (line, (sent, link)) in lines.iter().flat_map(|line| {
        let half = APP_KEY.len() / 2;
        [(0, false), (half, false), (APP_KEY.len(), true)].map(|case| (line, case))
    }) {
        std::fs::write(&elsewhere, "the key it had\n").unwrap();
        let _ = std::fs::remove_file(&at);
        if link {
            std::os::unix::fs::symlink(&elsewhere, &at).unwrap();
        } else {
            std::fs::write(&at, "the key it had\n").unwrap();
        }
        let mut child = Command::new("sh")
            .args(&line[1..])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(&APP_KEY.as_bytes()[..sent]).unwrap();
        let there = |len: usize| std::fs::metadata(&beside).is_ok_and(|m| m.len() == len as u64);
        for _ in 0..1000 {
            if there(sent) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let meta = std::fs::metadata(&beside).unwrap();
        assert_eq!((meta.mode() & 0o7777, meta.uid()), (0o600, mine), "{sent}");
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "the key it had\n");
        drop(pipe);
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        let whole = sent == APP_KEY.len();
        let now = std::fs::read_to_string(&at).unwrap();
        let want = if whole { APP_KEY } else { "the key it had\n" };
        assert!(now == want, "{sent} bytes came: {} are there", now.len());
        assert_eq!(out.status.success(), whole, "{sent}: {said}");
        let why = format!("not the {} bytes expected", APP_KEY.len());
        assert_eq!(said.contains(&why), !whole, "{said}");
        assert!(!beside.exists(), "nothing is left beside it");
        if whole {
            let meta = std::fs::symlink_metadata(&at).unwrap();
            assert_eq!((meta.mode() & 0o7777, meta.uid()), (0o600, mine));
        }
        let other = std::fs::read_to_string(&elsewhere).unwrap();
        assert_eq!(other, "the key it had\n", "what a link points to stays");
    }
}

/// Stands for the `incus` client, run by `sh`: what the line runs in the
/// machine runs here, by the shell `$GUEST`, and has the first `$COMES` bytes
/// of the input and then `$MORE`.
const CLIENT: &str = "while [ \"$1\" != sh ]; do shift; done; shift
{ head -c \"$COMES\"; printf %s \"$MORE\"; } | \"$GUEST\" \"$@\"
";

/// How a file comes to a machine by a shell there: put by root, put by the
/// user it belongs to, or pushed from a file of the host.
#[derive(Clone, Copy, Debug)]
enum Way {
    Root,
    User,
    Pushed,
}

/// A body on its way to `at`, whose line is told of all of `body`: `comes` of
/// its bytes come, and `more` after them.
fn sent_by(
    way: Way,
    guest: &str,
    at: &std::path::Path,
    body: &str,
    (comes, more): (usize, &str),
) -> std::process::Output {
    use std::io::Write as _;
    let work = testing::TestDir::new("industry-put-client");
    let (client, from) = (work.join("client"), work.join("the body"));
    std::fs::write(&client, CLIENT).unwrap();
    std::fs::write(&from, body).unwrap();
    let port = FakeMachines::new();
    port.machine(&target(), Presence::Running);
    let path = GuestPath::new(at.to_str().unwrap()).unwrap();
    let mode = provision::Mode::new(0o640).unwrap();
    let owner = match way {
        Way::Root => Owner::Root,
        Way::User | Way::Pushed => Owner::User(tehas()),
    };
    if let Way::Pushed = way {
        let (owner, mode) = (Some(owner), Some(mode));
        let to = GuestFile {
            path,
            owner,
            mode,
            alone: false,
            after_setup: false,
        };
        port.push(&target(), &HostPath::new(&from).unwrap(), &to, false)
            .unwrap();
    } else {
        let to = provision::PutFile {
            path,
            owner,
            mode,
            alone: false,
        };
        port.put(&target(), &to, &provision::Secret::new(body))
            .unwrap();
    }
    let line: Vec<String> = common::guest_lines(&port)
        .remove(0)
        .into_iter()
        // Only root gives a file to root: here it is given to who runs this.
        .map(|w| if w == "root:root" { me() } else { w })
        .collect();
    let mut run = match line[0].as_str() {
        "bash" => {
            let here = format!("exec sh '{}' ", client.display());
            assert_eq!(line[2].matches("exec incus ").count(), 1, "{line:?}");
            let mut run = Command::new("bash");
            run.args([&line[1], &line[2].replace("exec incus ", &here)]);
            run
        }
        _ => {
            let mut run = Command::new("sh");
            run.arg(&client).args(&line[1..]);
            run
        }
    };
    let mut child = run
        .env("GUEST", guest)
        .env("COMES", comes.to_string())
        .env("MORE", more)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A pushed file is opened by its line, which reads nothing from here.
    let mut pipe = child.stdin.take().unwrap();
    if !matches!(way, Way::Pushed) {
        pipe.write_all(body.as_bytes()).unwrap();
    }
    drop(pipe);
    child.wait_with_output().unwrap()
}

/// Bodies that a count or a shell could get wrong: nothing, one with a NUL,
/// one with no newline at its end, one of several lines.
const BODIES: [&str; 4] = ["", "one\0two\n", "no newline", "KEY=one\nKEY_TWO=two\n"];

/// A folder with the file `key` in it, and at the place beside it that a put
/// writes first a link to that file.
fn with_a_file(before: &str) -> (testing::TestDir, std::path::PathBuf) {
    let dir = testing::TestDir::new("industry-put-whole");
    let at = std::fs::canonicalize(&dir).unwrap().join("key");
    std::fs::write(&at, before).unwrap();
    std::os::unix::fs::symlink("key", at.with_file_name(".key.new")).unwrap();
    (dir, at)
}

fn names_in(dir: &testing::TestDir) -> Vec<std::ffi::OsString> {
    let all = std::fs::read_dir(dir).unwrap();
    all.map(|e| e.unwrap().file_name()).collect()
}

/// Each way a file is written in a machine by a shell writes a body whole and
/// byte for byte, with its mode and its owner, and leaves nothing beside it.
#[test]
fn a_body_of_any_kind_arrives_whole() {
    use std::os::unix::fs::MetadataExt as _;
    for (way, guest) in [Way::Root, Way::User, Way::Pushed]
        .into_iter()
        .flat_map(|w| [(w, "sh"), (w, "bash")])
    {
        for body in BODIES {
            let (dir, at) = with_a_file("the one before, longer than each of the new ones\n");
            let mine = std::fs::metadata(&dir).unwrap().uid();
            let out = sent_by(way, guest, &at, body, (body.len(), ""));
            let case = format!("{way:?} by {guest}, {body:?}: {out:?}");
            assert!(out.status.success(), "{case}");
            assert_eq!(std::fs::read(&at).unwrap(), body.as_bytes(), "{case}");
            let meta = std::fs::metadata(&at).unwrap();
            assert_eq!((meta.mode() & 0o7777, meta.uid()), (0o640, mine), "{case}");
            assert_eq!(names_in(&dir), ["key"], "{case}");
        }
    }
}

/// A body that comes short, or with more than its line was told of, is refused
/// by each way: the file that was there stays, nothing is left beside it, and
/// the words name the file and the bytes expected, and show none of the body.
#[test]
fn a_body_of_another_length_is_refused_and_leaves_the_file_that_was_there() {
    let old = "the key it had\n";
    for (way, guest) in [Way::Root, Way::User, Way::Pushed]
        .into_iter()
        .flat_map(|w| [(w, "sh"), (w, "bash")])
    {
        for body in BODIES {
            let len = body.len();
            let all = [(0, ""), (len / 2, ""), (len.max(1) - 1, ""), (len, "+")];
            for sent in all.into_iter().filter(|s| *s != (len, "")) {
                let (dir, at) = with_a_file(old);
                let out = sent_by(way, guest, &at, body, sent);
                let said = String::from_utf8_lossy(&out.stderr).into_owned();
                let case = format!("{way:?} by {guest}, {sent:?} of {body:?}: {said}");
                assert_eq!(std::fs::read_to_string(&at).unwrap(), old, "{case}");
                assert_eq!(names_in(&dir), ["key"], "{case}");
                assert_eq!(out.status.code(), Some(1), "{case}");
                let why = format!("{}: not the {len} bytes expected\n", at.display());
                assert_eq!(said, why, "{case}");
            }
        }
    }
}

/// A folder where root's file is to go is refused, and so is a link to one: the
/// run fails, what stands there stays, and nothing is left in the folder or
/// beside it.
#[test]
fn a_folder_or_a_link_to_one_takes_no_file_of_root_s() {
    for guest in ["sh", "bash"] {
        for link in [false, true] {
            let dir = testing::TestDir::new("industry-put-folder");
            let home = std::fs::canonicalize(&dir).unwrap();
            let (at, folder) = (home.join("key"), home.join("folder"));
            if link {
                std::fs::create_dir(&folder).unwrap();
                std::os::unix::fs::symlink("folder", &at).unwrap();
            } else {
                std::fs::create_dir(&at).unwrap();
            }
            let out = sent_by(Way::Root, guest, &at, "a body\n", (7, ""));
            let case = format!("by {guest}, a link {link}: {out:?}");
            assert_eq!(std::fs::read_dir(&at).unwrap().count(), 0, "{case}");
            assert_eq!(out.status.code(), Some(1), "{case}");
            assert_eq!(at.is_symlink(), link, "{case}");
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(said.contains(at.to_str().unwrap()), "{case}");
            assert_eq!(names_in(&dir).len(), 1 + usize::from(link), "{case}");
        }
    }
}

#[test]
fn an_industry_without_github_creates_nothing() {
    let d = Dirs::new();
    let mut s = d.release();
    s.github = None;
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    // The refusal names the settings repository, the one place the app's
    // ID is added now that no command writes it.
    assert!(e.contains("settings repository"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

/// The app's ID is `[adapter] app_id` alone: 1.0's secret, which `industry
/// upgrade` moves into the setting, is not read.
#[test]
fn without_github_the_old_app_id_secret_creates_nothing() {
    let d = Dirs::new();
    d.layer(
        SHARED,
        &format!("INDUSTRY_GITHUB_APP_ID={APP_ID}\n{}", own_layer()),
    );
    let mut s = d.release();
    s.github = None;
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    // The refusal names the settings repository, the one place the app's
    // ID is added now that no command writes it.
    assert!(e.contains("settings repository"), "{e}");
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn a_user_token_stops_the_create_before_any_command() {
    for (file, name) in [("acme-web.env", "GH_TOKEN"), (SHARED, "GH_TOKEN")] {
        let d = Dirs::new();
        let text = format!("{}{name}=ghp_x\n", own_layer());
        d.layer(file, &text);
        let fake = fresh_release_machine();
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(e.contains(&format!("{name} is refused")), "{e}");
        assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
    }
}

/// Industry manages tehas 2.x only: `create` refuses a release older than
/// `factory_api::LOWEST` before it touches anything. The v2.0.0
/// prereleases order by stage, then by number, so the floor,
/// v2.0.0-rc.1, takes rc.1 and the later ones. A branch
/// of a checkout is no release; it is the owner's to place.
#[test]
fn a_tehas_older_than_lowest_is_refused_before_anything_is_touched() {
    use provision::lifecycle::check_supported;
    assert_eq!(factory_api::LOWEST, "v2.0.0-rc.1");
    for ok in ["v2.0.0-rc.1", "v2.0.0-rc.2", "v2.0.0", "v2.1.0", "main"] {
        assert!(check_supported(ok).is_ok(), "{ok}");
    }
    for old in [
        "v0.37.0",
        "v0.8.0",
        "v1.0.0",
        "v1.2.0-beta.2",
        "v1.99.0",
        "v2.0.0-alpha.1",
        "v2.0.0-beta.1",
    ] {
        let e = check_supported(old).unwrap_err();
        assert!(e.contains(old) && e.contains(factory_api::LOWEST), "{e}");
    }

    let d = Dirs::new();
    let mut s = d.release();
    s.factories.get_mut("acme-web").unwrap().tag = "v0.37.0".to_owned();
    let fake = fresh_release_machine();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(
        e.contains("v0.37.0") && e.contains(factory_api::LOWEST),
        "{e}"
    );
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
}

#[test]
fn a_release_read_that_fails_touches_no_machine() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    *fake.code.fault.borrow_mut() = Some((Op::CodeHost(CodeHostOp::Release), Fault::SignedOut));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains("tehas-app/tehas-factory") && e.contains("no longer good"),
        "{e}"
    );
    assert!(
        fake.port
            .calls()
            .iter()
            .all(|c| matches!(c, Call::Exec(..))),
        "only the question whether it runs the tag: {:#?}",
        fake.calls()
    );
}

// --- The first reads of a create, asked again (tehas-app/tehas-industry#3214) ---

fn seconds(of: &[u64]) -> Vec<Duration> {
    of.iter().map(|s| Duration::from_secs(*s)).collect()
}

/// What a host answers for a call its upstream did not serve.
fn unreachable_site() -> Outcome {
    Outcome::Unavailable {
        why: tehas_ports::Passing::Unreachable,
        sent: tehas_ports::Sent::Maybe,
    }
}

/// Two passing failures of the release's read lead to a create that goes
/// on, with a line and a wait for each.
#[test]
fn a_release_read_that_fails_and_passes_leads_to_a_create_that_goes_on() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    *fake.code.fault.borrow_mut() = Some((
        Op::CodeHost(CodeHostOp::Release),
        Fault::Server { applied: false },
    ));
    fake.code.times.set(Some(2));
    let said = run_create(&fake, &d, &d.release()).unwrap();
    let again: Vec<&str> = said
        .iter()
        .map(String::as_str)
        .filter(|l| l.contains("trying again"))
        .collect();
    assert_eq!(again.len(), 2, "{said:#?}");
    let what = "the release v2.0.0 of tehas-app/tehas-factory: the site failed";
    for (line, end) in again.iter().zip([
        "trying again in 30s (2 of 4)",
        "trying again in 60s (3 of 4)",
    ]) {
        assert!(line.starts_with(what) && line.ends_with(end), "{line}");
    }
    assert_eq!(*fake.pauses.borrow(), seconds(&[30, 60]));
    assert!(!fake.pushed().is_empty(), "the create went on");
}

/// The gateway road's calls: each cause that passes is said in the host's
/// own words, and the reads of one create share their tries, so two that
/// fail wait no longer than one that fails as often.
#[test]
fn a_busy_upstream_on_the_road_is_asked_again_with_its_cause() {
    let d = Dirs::new();
    let s = beside(&d, named_listener());
    let fake = road_fake(&s, login_open());
    fake.cred_fails.borrow_mut().extend([
        Some((unreachable_site(), Some("upstream busy"))),
        Some((unreachable_site(), Some("upstream error"))),
    ]);
    *fake.code.fault.borrow_mut() = Some((Op::CodeHost(CodeHostOp::Download), Fault::Unreachable));
    fake.code.times.set(Some(1));
    let said = run_create(&fake, &d, &s).unwrap();
    let again: Vec<&String> = said.iter().filter(|l| l.contains("trying again")).collect();
    let road = format!("the adapter's app of the gateway road on {ROAD_REPO}");
    assert_eq!(again.len(), 3, "{said:#?}");
    assert_eq!(
        *again[0],
        format!("{road}: upstream busy; trying again in 30s (2 of 4)")
    );
    assert_eq!(
        *again[1],
        format!("{road}: upstream error; trying again in 60s (3 of 4)")
    );
    assert!(
        again[2].ends_with("the site could not be reached; trying again in 90s (4 of 4)"),
        "{}",
        again[2]
    );
    assert_eq!(*fake.pauses.borrow(), seconds(&[30, 60, 90]));
}

/// The question about the app is answered and the proof token's mint
/// fails: a busy upstream is asked again, a mint that failed is not.
#[test]
fn a_mint_that_fails_after_the_apps_facts_goes_by_its_cause() {
    let failing = |cause| {
        let d = Dirs::new();
        let s = beside(&d, named_listener());
        let fake = road_fake(&s, login_open());
        let mint = Some((unreachable_site(), Some(cause)));
        fake.cred_fails.borrow_mut().extend([None, mint]);
        let got = run_create(&fake, &d, &s);
        assert_eq!(fake.cred_asks()[0], "app", "the app's facts were answered");
        (fake, got)
    };
    let (fake, got) = failing("upstream busy");
    let line = format!(
        "a token of the adapter's app for {ROAD_REPO}: upstream busy; trying again in 30s (2 of 4)"
    );
    assert!(got.unwrap().contains(&line));
    assert_eq!(*fake.pauses.borrow(), seconds(&[30]));
    assert_eq!(fake.cred_asks(), ["app", "app", "mint"]);

    let (fake, got) = failing("mint failed");
    let e = got.unwrap_err();
    assert!(e.contains("a token of the adapter's app"), "{e}");
    assert!(!e.contains("tries"), "{e}");
    assert_eq!(fake.cred_asks(), ["app"], "nothing was asked again");
    assert!(fake.pauses.borrow().is_empty());
    assert!(fake.pushed().is_empty());
}

/// A cause that stays ends the tries within three minutes, with the cause and the word that the command can be run again, and nothing
/// of the machine changed.
#[test]
fn the_tries_of_the_first_reads_end_within_three_minutes() {
    let d = Dirs::new();
    let s = beside(&d, named_listener());
    let fake = road_fake(&s, login_open());
    fake.cred_fails.borrow_mut().extend(
        std::iter::repeat_with(|| Some((unreachable_site(), Some("upstream busy")))).take(20),
    );
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(
        e.contains("(the last of 4 tries ended in: upstream busy); the command can be run again"),
        "{e}"
    );
    assert_eq!(fake.cred_fails.borrow().len(), 16, "four tries and no more");
    assert_eq!(
        fake.pauses.borrow().iter().sum::<Duration>(),
        Duration::from_secs(180)
    );
    assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
    assert!(fake.pushed().is_empty());
}

/// An interrupt that meets a wait, or the read before it, ends the tries: the
/// create asks nothing again, says what it did not ask, and has changed
/// nothing.
#[test]
fn an_interrupt_ends_the_tries_of_the_first_reads() {
    for in_pause in [true, false] {
        let d = Dirs::new();
        let s = beside(&d, named_listener());
        let fake = road_fake(&s, login_open());
        fake.cred_fails.borrow_mut().extend(
            std::iter::repeat_with(|| Some((unreachable_site(), Some("upstream busy")))).take(20),
        );
        fake.cut_in_pause.set(in_pause);
        fake.guest.lock().unwrap().interrupted = !in_pause;
        let e = run_create(&fake, &d, &s).unwrap_err();
        let said = format!(
            "interrupted before: another try of the adapter's app of the gateway road on {ROAD_REPO}: upstream busy"
        );
        assert!(e.starts_with(&said), "{e}");
        let waits = usize::from(in_pause);
        assert_eq!(fake.pauses.borrow().len(), waits);
        assert_eq!(fake.cred_fails.borrow().len(), 19, "one try and no more");
        assert!(fake.calls().is_empty(), "{:#?}", fake.calls());
        assert!(fake.pushed().is_empty());
    }
}

/// The gateway refuses a token for settings it has not read yet by the cause
/// of an app that may not do this: a create says what to do in both cases, and
/// of no other cause.
#[test]
fn a_refused_token_says_that_a_new_repository_may_need_a_moment() {
    for (cause, new) in [
        ("the app is installed and may not do this", true),
        ("the app is not installed on this project", false),
    ] {
        let d = Dirs::new();
        let s = beside(&d, named_listener());
        let fake = road_fake(&s, login_open());
        // The App answers, and its token is refused.
        let refused = Some((Outcome::Forbidden, Some(cause)));
        fake.cred_fails.borrow_mut().extend([None, refused]);
        let e = run_create(&fake, &d, &s).expect_err(cause);
        assert!(e.contains("may not do what this road needs"), "{e}");
        let again = "only just added to the settings, run the command again in ten seconds";
        assert_eq!(e.contains(again), new, "{cause}: {e}");
        assert_eq!(e.contains("journalctl -u industry-gateway"), new, "{e}");
        assert!(fake.pauses.borrow().is_empty(), "{cause} waited");
        assert!(fake.pushed().is_empty(), "{cause}");
    }
}

/// What a person or an hour must cure is asked once: a refusal, a fault of
/// the key or the certificate, a spent budget, a call out of its time and a
/// host that is not there.
#[test]
fn a_refusal_of_the_first_reads_is_not_asked_again() {
    let spent = Outcome::Spent {
        pool: Pool::Calls,
        until: At::new(1_800_000_600),
    };
    let late = Outcome::Unavailable {
        why: tehas_ports::Passing::Timeout,
        sent: tehas_ports::Sent::Maybe,
    };
    for (o, cause) in [
        (
            Outcome::Forbidden,
            Some("the app is not installed on this project"),
        ),
        (
            Outcome::Forbidden,
            Some("the app is installed and may not do this"),
        ),
        (unreachable_site(), Some("upstream key mismatch")),
        (unreachable_site(), Some("client certificate expired")),
        (unreachable_site(), Some("a word this copy does not know")),
        (unreachable_site(), None),
        (late, Some("upstream busy")),
        (spent, None),
    ] {
        let d = Dirs::new();
        let s = beside(&d, named_listener());
        let fake = road_fake(&s, login_open());
        let name = format!("{o:?} {cause:?}");
        fake.cred_fails.borrow_mut().push_back(Some((o, cause)));
        let e = run_create(&fake, &d, &s).expect_err(&name);
        assert!(!e.contains("tries"), "{name}: {e}");
        assert!(fake.pauses.borrow().is_empty(), "{name} waited");
        assert!(fake.pushed().is_empty(), "{name}");
    }
}

// --- The MCP server of a factory in [workshop] -----------------------------------

const MCP_KEY: &str = "mcpkey0123456789abcdefghijklmnopqrstuv";

fn chat_of(factories: &[&str]) -> settings::Workshop {
    settings::Workshop {
        annexes: Vec::new(),
        listen: "127.0.0.1:8490".parse().unwrap(),
        factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        pass_minutes: 10,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        model: "m".to_owned(),
        pool: "main".to_owned(),
        public_text: false,
        url: None,
        tickets: settings::Tickets::Labels,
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
const ENABLE: &str = "as tehas: systemctl --user enable tehas-mcp.service";
const RESTART: &str = "as tehas: systemctl --user restart tehas-mcp.service";
const TRY_RESTART: &str = "as tehas: sh -c systemctl --user is-active --quiet \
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
        // Quoted, as the secrets file's grammar takes a value with a space.
        let all = format!("INDUSTRY_MCP_KEY_ACME_WEB='{bad}'\n");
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
        )
        .unwrap();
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
            format!("port exec acme-web in /home/tehas {ENABLE}")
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
    )
    .unwrap();
    assert!(!steps.iter().any(|s| s.what.contains("switch the MCP")));
    assert!(!steps.iter().any(|s| s.what.contains("start the MCP")));
}

/// A factory that left `[workshop]` has an env with no keys, and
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
        )
        .unwrap();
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
    let env = fake.pushed()[ENV_AT].clone();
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
        .position(|c| c.contains(&format!("{ENV_AT} as")))
        .unwrap();
    let check = at("./install.sh --check");
    assert!(tokens < check && check < at(ENABLE) && at(ENABLE) < at(RESTART));
    // The one record question of the create (tehas-app/tehas-factory#5226)
    // goes after the switch: the restart holds the last place among the
    // run's own steps, and the question the last place of all.
    assert_eq!(at(RESTART), calls.len() - 2);
    assert!(calls[calls.len() - 1].contains(SCRIPT_API), "{calls:#?}");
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

#[test]
fn a_factory_taken_out_of_the_workshop_has_its_server_restarted_without_the_keys() {
    let d = Dirs::new();
    d.mcp_key(MCP_KEY);
    let s = d.release();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let env = fake.pushed()[ENV_AT].clone();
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
    let env = fake.pushed()[ENV_AT].clone();
    assert!(!env.contains("TEHAS_MCP"), "{env}");
    assert!(!fake.calls().iter().any(|c| c.ends_with(ENABLE)));
    assert!(!fake.calls().iter().any(|c| c.ends_with(RESTART)));
}

// --- A refused setup puts the previous files back ---------------------------

const CONFIG: &str = "/home/tehas/.config/tehas";
const LIVE_ENV: &str = "/home/tehas/.config/tehas/instance/instance.env";
const REFUSED: &str =
    "TEHAS_MILLWRIGHT_LOGIN is not valid: expected one GitHub login (see instance.env)";

/// The start of the release's setup command.
const SETUP: &str = "/home/tehas/tehas/current/bin/tehas setup";

/// A factory made before: the user is there, tehas at the tag, and the files
/// an earlier create left.
fn running_factory() -> Fake {
    let fake = Fake::default();
    // The create always installs the release, so the default tag's
    // release is on the fake code host: a machine in place is installed
    // over again, as the installer is built to do.
    publish_signed(&fake, "v2.0.0");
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
    fake.exits(SETUP, 78, REFUSED);
    let mut said = Vec::new();
    let e = create(
        &fake,
        &d.release(),
        &d.repo,
        &d.secrets,
        "acme-web",
        (INDUSTRY_VERSION, None),
        &mut |l: &str| said.push(l.to_owned()),
    )
    .unwrap_err();
    assert!(
        e.starts_with(&format!(
            "tehas setup: exit 78: the machine said \"{REFUSED}\""
        )),
        "{e}"
    );
    assert!(e.contains("previous files are back"), "{e}");
    assert_eq!(
        fake.files_under(CONFIG),
        before,
        "the files tehas accepted last, and nothing kept beside them"
    );
    assert!(
        fake.pushed()[&format!("acme-web{LIVE_ENV}")].contains("TEHAS_REPO"),
        "the new one was pushed before setup refused it"
    );
    let calls = fake.calls();
    let setup = calls
        .iter()
        .position(|c| c.contains(&format!(": {SETUP}")))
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

/// A push that gets no answer may have been made: the files are put back as
/// for a refused setup, and nothing after the push runs.
#[test]
fn a_push_that_times_out_puts_the_previous_files_back() {
    let d = Dirs::new();
    let fake = running_factory();
    let before = fake.files_under(CONFIG);
    fake.port
        .lose_answer(MachineOp::Push, Times::Nth(1), LostAs::NoAnswer);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.starts_with("push instance.env: incus: no answer in 1800s"),
        "{e}"
    );
    assert!(e.contains("previous files are back"), "{e}");
    assert!(
        fake.pushed()[&format!("acme-web{LIVE_ENV}")].contains("TEHAS_REPO"),
        "the push was made before its answer was lost"
    );
    assert_eq!(fake.files_under(CONFIG), before);
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.contains(&format!(": {SETUP}")))
    );
}

/// A setup that outlives its bound may have taken the files: it is killed,
/// its step fails as one that may have happened, and the previous files are
/// put back, as for a setup that refused them.
#[test]
fn a_setup_past_its_bound_puts_the_previous_files_back() {
    let setup_at = |fake: &Fake| {
        fake.port
            .calls()
            .iter()
            .filter(|c| matches!(c, Call::Exec(..)))
            .position(|c| told(c).contains(&format!(": {SETUP}")))
            .expect("setup runs")
    };
    let whole = running_factory();
    let d = Dirs::new();
    run_create(&whole, &d, &d.release()).unwrap();
    let at = setup_at(&whole);

    let d = Dirs::new();
    let fake = running_factory();
    let before = fake.files_under(CONFIG);
    fake.port
        .lose_answer(MachineOp::Exec, Times::Nth(at), LostAs::NoAnswer);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.starts_with("tehas setup: incus: no answer in 10800s"),
        "{e}"
    );
    assert!(e.contains("previous files are back"), "{e}");
    assert_eq!(fake.files_under(CONFIG), before);
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.ends_with("./install.sh --check")),
        "nothing after setup runs"
    );
    let Call::Exec(_, run, _) = fake
        .port
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::Exec(..)))
        .nth(at)
        .unwrap()
    else {
        unreachable!()
    };
    assert_eq!(run.within, provision::Bound::Within(provision::SETUP_BOUND));
}

/// A setup past its limit in the machine is ended there, before the host
/// stops waiting: nothing of it is left to write the files the install then
/// puts back, and nothing after it runs.
#[test]
fn a_setup_past_its_limit_in_the_machine_puts_the_previous_files_back() {
    let d = Dirs::new();
    let fake = running_factory();
    let before = fake.files_under(CONFIG);
    fake.answers_with(
        SETUP,
        Ran {
            ended: Ended::GuestLimit,
            stdout: Vec::new(),
            said: "building the sandbox image".to_owned(),
        },
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.starts_with(
            "tehas setup: ended by its limit: the machine said \"building the sandbox image\"; "
        ),
        "{e}"
    );
    assert!(e.contains("previous files are back"), "{e}");
    assert_eq!(fake.files_under(CONFIG), before);
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.ends_with("./install.sh --check")),
        "nothing after setup runs"
    );
    let setup = fake
        .port
        .calls()
        .into_iter()
        .find_map(|c| match c {
            Call::Exec(_, run, _) if command_line(&run).starts_with(SETUP) => Some(run),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        setup.guest_limit,
        provision::guest_limit(provision::SETUP_BOUND)
    );
}

/// A state the port cannot read is neither running nor stopped: the create
/// stops before it changes the machine.
#[test]
fn an_odd_state_stops_the_create_before_the_machine_is_touched() {
    let d = Dirs::new();
    let fake = running_factory();
    let before = fake.files_under(CONFIG);
    fake.port.fail(
        MachineOp::State,
        Times::Always,
        odd(MachineOp::State, "Thawing"),
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.starts_with("read the state of acme-web: ") && e.contains("Thawing"),
        "{e}"
    );
    assert!(
        fake.port.never(|c| matches!(
            c,
            Call::Launch(..)
                | Call::Start(_)
                | Call::Resize(..)
                | Call::Push(..)
                | Call::Put(..)
                | Call::SetNic(..)
        )),
        "{:#?}",
        fake.calls()
    );
    assert_eq!(fake.files_under(CONFIG), before);
}

#[test]
fn a_refused_setup_of_a_first_create_leaves_no_instance_files() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.starts_with(&format!(
            "tehas setup: exit 78: the machine said \"{REFUSED}\""
        )),
        "{e}"
    );
    assert!(e.contains("nothing was there before"), "{e}");
    assert!(
        fake.pushed().contains_key(&format!("acme-web{LIVE_ENV}")),
        "pushed, then removed"
    );
    assert_eq!(fake.files_under(CONFIG), [], "nothing half-made is left");
}

/// The end of what a create says that keeps no previous file aside any more.
fn may_have_started() -> String {
    let look = provision::units_in(None, "acme-web", "tehas");
    format!("; `tehas setup` may have started its timers: `{look}` shows them")
}

/// The end of what a create says that put everything back once setup had begun.
fn create_again() -> String {
    let may = may_have_started();
    format!("{may}. Next: sudo industry factory create acme-web")
}

/// The question a create asks before it makes the instance home.
const HOME_ASKED: &str = "test -e /home/tehas/.config/tehas";
/// The listing that shows the instance home gone after its removal.
const HOME_LISTED: &str = "find /home/tehas/.config -mindepth 1 -maxdepth 1";
/// The removal of the instance home itself, as the calls show it.
const HOME_REMOVED: &str = "rm -rf -- /home/tehas/.config/tehas";

/// A first create whose machine had no instance home before it: the
/// machine answers the create's question so.
fn homeless_release_machine() -> Fake {
    let fake = fresh_release_machine();
    fake.exits(HOME_ASKED, 1, "");
    fake
}

#[test]
fn a_refused_setup_removes_the_instance_home_the_create_made() {
    let again = create_again();
    let d = Dirs::new();
    let fake = homeless_release_machine();
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.ends_with(&format!(
            "tehas setup: exit 78: the machine said \"{REFUSED}\"; nothing was there before, so the files \
             pushed and ~/.config/tehas are removed{again}"
        )),
        "{e}"
    );
    let calls = fake.calls();
    let at = |part: &str| {
        calls
            .iter()
            .position(|c| c.contains(part))
            .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
    };
    let removed = calls
        .iter()
        .position(|c| c.ends_with(HOME_REMOVED))
        .unwrap_or_else(|| panic!("no removal of the home in {calls:#?}"));
    assert!(
        at(HOME_ASKED) < at("install -d -m 700"),
        "asked before made"
    );
    assert!(at(": rm -rf -- /home/tehas/.config/tehas/instance ") < removed);
    assert!(removed < at(HOME_LISTED), "listed after the removal");
    assert!(
        calls[removed].contains(" as tehas: "),
        "removed as the factory's user: {}",
        calls[removed]
    );
    assert!(
        !fake.paths().iter().any(|p| p.starts_with(CONFIG)),
        "{:#?}",
        fake.paths()
    );
}

#[test]
fn a_refused_setup_keeps_an_instance_home_that_was_there_before() {
    let again = create_again();
    let d = Dirs::new();
    // The machine answers the question as a home that is there.
    let fake = fresh_release_machine();
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.ends_with(&format!(
            "nothing was there before, so the files pushed are removed{again}"
        )),
        "{e}"
    );
    let calls = fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.ends_with(HOME_REMOVED) || c.contains(HOME_LISTED)),
        "{calls:#?}"
    );
}

#[test]
fn an_instance_home_still_listed_after_its_removal_is_a_failure() {
    let again = create_again();
    let d = Dirs::new();
    let fake = homeless_release_machine();
    fake.exits(SETUP, 78, REFUSED);
    fake.answers_with(HOME_LISTED, ran(0, b"systemd\ntehas\n", ""));
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.ends_with(&format!(
            "tehas setup: exit 78: the machine said \"{REFUSED}\"; removing the files pushed failed too \
             ({CONFIG} on acme-web is still there after its removal){again}"
        )),
        "{e}"
    );
}

#[test]
fn an_instance_home_that_cannot_be_listed_after_its_removal_is_a_failure() {
    let again = create_again();
    let d = Dirs::new();
    let fake = homeless_release_machine();
    fake.exits(SETUP, 78, REFUSED);
    fake.exits(HOME_LISTED, 1, "find: permission denied");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.ends_with(&format!(
            "removing the files pushed failed too (list ~/.config after the removal: \
             exit 1: the machine said \"find: permission denied\"){again}"
        )),
        "{e}"
    );
}

#[test]
fn a_machine_that_cannot_say_whether_the_instance_home_is_there_is_not_touched() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.exits(HOME_ASKED, 2, "test: odd");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.starts_with("ask whether ~/.config/tehas is there: ") && e.contains("test: odd"),
        "{e}"
    );
    assert!(
        !fake.calls().iter().any(|c| c.contains("install -d -m 700")),
        "the home is not made"
    );
    assert!(
        fake.pushed()
            .keys()
            .all(|to| to.starts_with(&format!("acme-web{RELEASE_WORK}"))),
        "{:#?}",
        fake.pushed()
    );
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
    assert!(fake.paths().iter().all(|p| !p.contains("industry-kept")));
    let live = files.iter().find(|(p, _)| p == LIVE_ENV).unwrap();
    assert!(live.1.contains("TEHAS_MAX_CYCLES=1"), "the new one");
    let calls = fake.calls();
    let at = |part: &str| {
        calls
            .iter()
            .position(|c| c.contains(part))
            .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
    };
    assert!(
        at(": cp -a --") < at(&format!("acme-web{LIVE_ENV}")),
        "copied aside before the push"
    );
}

/// Interrupt `run` at each command it runs on the machine in turn, once with
/// the command ended, once with it done, and once with a command on the files
/// done and answered as ended, on a machine of its own from
/// `machine`; `after` gets what came of it.
fn cut_everywhere(
    machine: impl Fn() -> Fake,
    run: impl Fn(&Fake) -> Result<(), String>,
    after: impl Fn(&Fake, &str, Result<(), String>),
) {
    for (ends, unheard) in [(true, false), (false, false), (false, true)] {
        for at in 1.. {
            let fake = machine();
            fake.guest.lock().unwrap().cut = Some((at, ends));
            fake.guest.lock().unwrap().unheard = unheard;
            let done = run(&fake);
            {
                let mut g = fake.guest.lock().unwrap();
                if !g.interrupted {
                    assert!(at > 10, "the run has commands to cut");
                    break;
                }
                (g.cut, g.interrupted) = (None, false);
            }
            let left = fake.paths();
            let context = format!("cut at {at}, ended {ends}, unheard {unheard}: {done:?}");
            assert!(
                left.iter().all(|p| !p.contains("industry-kept")),
                "{context}: {left:#?}"
            );
            after(&fake, &context, done);
        }
    }
}

/// The push of a create or an upgrade of `fake`, which holds a factory
/// already.
fn push_again(fake: &Fake, d: &Dirs, upgrade: bool) -> Result<(), String> {
    if !upgrade {
        return run_create(fake, d, &d.release()).map(|_| ());
    }
    install(
        fake,
        &d.release(),
        &d.repo,
        &d.secrets,
        "acme-web",
        true,
        true,
        INDUSTRY_VERSION,
        None,
        None,
        None,
        &mut |_: &str| {},
    )
    .map(drop)
}

/// tehas-app/tehas-industry#3322: wherever an interrupt meets a create or an
/// upgrade, nothing is left that stops the same command run again.
#[test]
fn a_create_or_upgrade_cut_anywhere_is_finished_by_the_next_run() {
    let d = Dirs::new();
    for upgrade in [false, true] {
        cut_everywhere(
            running_factory,
            |fake| push_again(fake, &d, upgrade),
            |fake, context, _| {
                let again = push_again(fake, &d, upgrade);
                assert_eq!(again, Ok(()), "{context}");
            },
        );
    }
}

/// Once interrupted, no further step of the work begins.
#[test]
fn an_interrupt_begins_no_further_step() {
    let d = Dirs::new();
    for upgrade in [false, true] {
        let fake = running_factory();
        fake.guest.lock().unwrap().cut = Some((1, false));
        let e = push_again(&fake, &d, upgrade).unwrap_err();
        assert!(e.contains("interrupted before: "), "{e}");
        let calls = fake.calls();
        assert!(!calls.iter().any(|c| c.contains(SETUP)), "{calls:#?}");
    }
}

/// An interrupt that meets the putting back does not stop it.
#[test]
fn an_interrupt_does_not_cut_the_putting_back() {
    let d = Dirs::new();
    let before = running_factory().files_under(CONFIG);
    for upgrade in [false, true] {
        cut_everywhere(
            || {
                let fake = running_factory();
                fake.exits(SETUP, 78, REFUSED);
                fake
            },
            |fake| push_again(fake, &d, upgrade),
            |fake, context, done| {
                assert!(done.is_err(), "{context}");
                assert_eq!(fake.files_under(CONFIG), before, "{context}");
            },
        );
    }
}

#[test]
fn a_copy_left_from_a_create_that_did_not_finish_stops_before_the_push() {
    let d = Dirs::new();
    let fake = running_factory();
    fake.file(&format!("{CONFIG}/industry-kept/env"), "GH_TOKEN=older\n");
    let before = fake.files_under(CONFIG);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains(&format!("{CONFIG}/industry-kept")), "{e}");
    // The release's own files are on the machine: the installer ran. What
    // must not go on is anything of the factory's, with that copy held.
    assert!(
        fake.pushed()
            .keys()
            .all(|to| to.starts_with(&format!("acme-web{RELEASE_WORK}"))),
        "{:#?}",
        fake.pushed()
    );
    assert_eq!(fake.files_under(CONFIG), before);
}

#[test]
fn a_machine_whose_files_cannot_be_listed_is_not_touched() {
    let d = Dirs::new();
    let fake = running_factory();
    fake.exits("find", 1, "find: permission denied");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("permission denied"), "{e}");
    // The release was installed, as the create always does; nothing of
    // the factory's own files went on, which is the listing for.
    assert!(
        fake.pushed()
            .keys()
            .all(|to| to.starts_with(&format!("acme-web{RELEASE_WORK}"))),
        "{:#?}",
        fake.pushed()
    );
}

#[test]
fn a_failure_after_setup_accepted_the_files_keeps_them() {
    let d = Dirs::new();
    let fake = running_factory();
    fake.exits("./install.sh --check", 1, "");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert_eq!(e, "install.sh --check: exit 1");
    let files = fake.files_under(CONFIG);
    let live = files.iter().find(|(p, _)| p == LIVE_ENV).unwrap();
    assert!(live.1.contains("TEHAS_MAX_CYCLES=1"), "tehas took it");
    assert!(!files.iter().any(|(p, _)| p.contains("industry-kept")));
}

#[test]
fn a_refused_setup_of_an_app_removes_the_key_it_was_given() {
    let d = Dirs::new();
    let fake = running_factory();
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains(REFUSED), "{e}");
    assert!(
        !fake
            .paths()
            .contains(&format!("{CONFIG}/github-app.pem.setup")),
        "{:#?}",
        fake.paths()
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
        .unwrap()
        .into_iter()
        .chain(restore_steps(&machine(), ids, &kept).unwrap())
        .chain(forget_steps(&machine(), ids, &kept).unwrap())
        .collect();
    assert!(!steps.is_empty());
    for s in &steps {
        assert!(s.env.is_empty() && s.stdin.is_none(), "{}", s.what);
        let run = run_of(s);
        assert!(
            matches!(&run.who, Who::User { name, .. } if *name == tehas()),
            "as the factory's user: {}",
            s.what
        );
        assert!(run.stdin.is_none(), "{}", s.what);
        assert!(
            !run.cmd
                .args()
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
        let steps = install_steps(&machine(), ids, &src).unwrap();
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
        assert!(l.contains("'tehas-*.timer' 'tehas-*.path' |"));
        assert!(
            !l.contains("energy"),
            "energy use left tehas core in 2.0: {l}"
        );
        assert!(
            !l.contains("tehas-top"),
            "the host panel left tehas core in 2.0: {l}"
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
        let steps = install_steps(&machine(), ids, &src).unwrap();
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
    )
    .unwrap();
    let at = |what: &str| steps.iter().position(|s| s.what == what).unwrap();
    let router = at("start the edge router where it is wanted");
    assert!(at("start the enabled timers and paths") < router);
    assert!(router < at("install.sh --check"));
    let script = run_of(&steps[router]).cmd.args().last().unwrap();
    let (gate, start) = script.split_once("|| exit 0;").expect("a gate");
    assert!(gate.contains("is-enabled -q tehas-preview.timer"));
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
    assert!(
        machine_extra_steps(&machine(), IDS, &none)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn packages_are_installed_once_and_never_upgraded() {
    let extra = settings::FactoryMachine {
        packages: vec!["sqlite3".into(), "zstd".into()],
        ssh_keys: Vec::new(),
    };
    let steps = machine_extra_steps(&machine(), IDS, &extra).unwrap();
    let order: Vec<&str> = steps.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(
        order,
        [
            "refresh the package index",
            "install the factory's packages"
        ]
    );
    let there = Run::new(
        Who::Root,
        GuestCommand::new("dpkg", &["-s", "sqlite3", "zstd"]).unwrap(),
        ASK_BOUND,
    );
    for s in &steps {
        assert_eq!(
            s.unless,
            Some(Probe::Machine {
                on: "acme-web".to_owned(),
                run: there.clone(),
            }),
            "{}",
            s.what
        );
    }
    assert!(
        args(&steps[1]).ends_with(
            ": env DEBIAN_FRONTEND=noninteractive apt-get install -y -q -- sqlite3 zstd"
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
    let steps = machine_extra_steps(&machine(), IDS, &extra).unwrap();
    let step = |what: &str| steps.iter().find(|s| s.what == what).unwrap();
    assert!(
        args(step("install the factory's packages")).ends_with("-- sqlite3 openssh-server"),
        "sshd comes with the keys"
    );
    // What each run is given, as the machine is given it.
    let fake = Fake::default();
    run_steps(&fake, &steps, &mut |_: &str| {}).unwrap();
    let given = |part: &str| String::from_utf8(fake.input_of(part).unwrap()).unwrap();
    let rules = given("tee /etc/ssh/sshd_config.d/10-industry.conf");
    for line in [
        "PasswordAuthentication no",
        "KbdInteractiveAuthentication no",
        "PermitRootLogin no",
        "AllowUsers tehas",
    ] {
        assert!(rules.lines().any(|l| l == line), "{line} in {rules}");
    }
    let keys = step("write the keys that may log in");
    assert_eq!(
        given("tee -- /home/tehas/.ssh/authorized_keys"),
        "ssh-ed25519 AAAA millwright\n"
    );
    assert!(!args(keys).contains(key), "the keys go on standard input");
    for what in [
        "make ~/.ssh",
        "write the keys that may log in",
        "close the keys file",
    ] {
        assert!(
            args(step(what)).contains(" as tehas"),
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
    let steps = machine_extra_steps(&machine(), IDS, &extra).unwrap();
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
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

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
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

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

use crate::common::ended as state;

const NO_BUS: &str =
    "Failed to connect to system scope bus via local transport: No such file or directory";

/// The wait and the steps after it, none of them skipped.
fn after_the_wait() -> Vec<Step> {
    let mut steps = machine_steps(&machine()).unwrap();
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
        Boot::Waiting("none, exit 1: it said \"Error: Instance is not running\"".to_owned())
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
    let out = provision::create::System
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
                s.spawn(|| timed(|| provision::create::System.ask("sleep", &line(&["61"])))),
            ),
            (
                "ask_env",
                "62",
                s.spawn(|| {
                    timed(|| provision::create::System.ask_env("sleep", &line(&["62"]), &env))
                }),
            ),
            (
                "input",
                "63",
                s.spawn(|| {
                    timed(|| provision::create::System.input("sleep", &line(&["63"]), &payload))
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
    let out = provision::create::System
        .ask("sh", &line(&["-c", "printf 'one\\ntwo\\n'"]))
        .unwrap();
    assert_eq!(out.status, Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "one\ntwo\n");
    assert!(out.stderr.is_empty());

    let out = provision::create::System
        .ask_env(
            "sh",
            &line(&["-c", "printf '%s' \"$ANSWER\""]),
            &[(ANSWER.0.to_owned(), ANSWER.1.to_owned())],
        )
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "the answer");

    let out = provision::create::System
        .input("cat", &line(&[]), b"a secret\n")
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a secret\n");

    let out = provision::create::System
        .ask("sh", &line(&["-c", "echo no good >&2; exit 3"]))
        .unwrap();
    assert_eq!(out.status, Some(3));
    assert_eq!(out.stderr, "no good");
}

/// A run of the real runner is answered as before: its exit status is the
/// answer, and a command that answers at once is not ended by the bound on
/// a run. The wait is the one a streamed run already takes
/// (`local_kills_a_streamed_run_at_its_bound` ends it at a bound of its
/// own); what this pins is that the plain `run` and `run_env` of the real
/// runner go through it, since a command that never answers can no longer
/// run on for ever.
#[test]
fn a_run_of_the_real_runner_is_still_answered() {
    let out = provision::create::System.run("true", &line(&[])).unwrap();
    assert_eq!(out.status, Some(0));

    let out = provision::create::System
        .run_env("sh", &line(&["-c", "exit 3"]), &[])
        .unwrap();
    assert_eq!(out.status, Some(3));

    let out = provision::create::System
        .run_env(
            "sh",
            &line(&["-c", "printf '%s' \"$ANSWER\""]),
            &[(ANSWER.0.to_owned(), ANSWER.1.to_owned())],
        )
        .unwrap();
    assert_eq!(out.status, Some(0));
}

/// The bound ends the child's whole group, not the child alone, when no
/// terminal is there: a shell that starts a `sleep` does not live on past
/// the bound, and neither does the `sleep`. Killing the child alone was
/// what a bound did first, and a grandchild (an `sh -c` child's program, a
/// `timeout`'s child) ran on past it, which is what millwright's
/// `Kill::Group` is for (crates/millwright/src/bounded.rs). The runs are
/// made by this test binary again under `setsid`, in a session with no
/// terminal, whichever terminal the tests have.
#[test]
fn a_bounded_run_ends_the_whole_group_at_the_bound() {
    let out = Command::new("setsid")
        .arg("-w")
        .args(again())
        .env(SESSION, "group")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{said}");
    assert!(said.contains("1 passed"), "the runs were made: {said}");
}

/// A child on a terminal keeps the caller's group, so it is in the
/// terminal's foreground group: it reads the terminal, as ssh asks for a
/// host key or a password there, where a group of its own would be stopped
/// at that read; and the Ctrl-C the terminal sends reaches it. Both are
/// made under `script`, which gives this test binary run again a terminal
/// of its own.
#[test]
fn a_child_on_a_terminal_reads_it_and_hears_its_ctrl_c() {
    let mut read = Pty::start("tty-read", &[]);
    read.type_in(b"hello\n");
    assert!(
        read.saw("got:hello", Duration::from_secs(8)),
        "the child read the terminal: {}",
        read.said()
    );
    drop(read);

    let dir = testing::TestDir::new("provision-ctrl-c");
    let mark = dir.join("heard");
    let mut int = Pty::start("tty-int", &[(MARK, &mark.display().to_string())]);
    assert!(
        int.saw("ready", Duration::from_secs(8)),
        "the child started: {}",
        int.said()
    );
    int.type_in(b"\x03");
    hears_the_ctrl_c(&int, &mark);
}

/// The Ctrl-C half of the two terminal laws, after the key was typed: the
/// child's own signal that it heard the Ctrl-C is its mark on disk, and,
/// when the terminal still lives to carry it, the word it says. The word
/// alone is not enough for either law: it can be lost while the mark
/// stays. Under the plain law the key ends this test binary's other half,
/// the session leader that owns the terminal, and the terminal can go
/// before the child's line is on its way. Under the law that ignores
/// SIGINT that half inherits the ignore and lives on until the child's
/// trap runs or the child's bound ends, so the terminal goes later, on
/// the run's way out. A loaded host can also be late with the key and
/// slow to run the trap, so the wait carries the 8 second bound the waits
/// above use, not the five the child's old ten second timer left room
/// for. When neither signal comes by that bound the wait keeps going on
/// the mark alone, bounded inside the child's own 30 second run bound,
/// and fails by name: a key that came late, or one that never reached the
/// child's trap, said with whether the child entered with its SIGINT
/// ignored.
fn hears_the_ctrl_c(int: &Pty, mark: &Path) {
    let began = Instant::now();
    let first = Duration::from_secs(8);
    let extra = Duration::from_secs(10);
    while !int.said().contains("heard") && !mark.exists() && began.elapsed() < first {
        std::thread::sleep(Duration::from_millis(50));
    }
    if int.said().contains("heard") || mark.exists() {
        assert!(mark.exists(), "the child made its mark: {}", int.said());
        return;
    }
    // Neither signal came by the first bound. Keep waiting on the mark,
    // bounded, inside the child's own 30 second run bound, to tell a key
    // that came late apart from one that never reached the child's trap.
    while !mark.exists() && began.elapsed() < first + extra {
        std::thread::sleep(Duration::from_millis(50));
    }
    if mark.exists() {
        panic!(
            "the key came late: the mark appeared after {} ms, more than the 8 s bound: {}",
            began.elapsed().as_millis(),
            int.said(),
        );
    }
    let said = int.said();
    let entry = if said.contains("ready sigint=yes") {
        "the child's SIGINT was ignored at its start"
    } else if said.contains("ready sigint=no") {
        "the child's SIGINT was at its default at its start"
    } else {
        "the child's ready line said nothing about its SIGINT"
    };
    panic!(
        "the key never reached the child's trap: no mark by the end of the extra wait, and {entry}: {said}",
    );
}

/// The same terminal check when the run that starts it ignores the Ctrl-C:
/// an ignored signal survives exec, so the terminal child starts with
/// SIGINT ignored too, and a shell that is not interactive cannot trap a
/// signal it entered ignored (POSIX). Any `cmd &` from a shell that is not
/// interactive starts its run that way, so the child must meet SIGINT at
/// its default before its script sets the trap. The mode is started under
/// `sh` with SIGINT ignored, as that `cmd &` does.
#[test]
fn a_child_on_a_terminal_hears_its_ctrl_c_when_the_run_ignores_sigint() {
    let dir = testing::TestDir::new("provision-ctrl-c-ignored");
    let mark = dir.join("heard");
    let mut int = Pty::start_ignoring_sigint("tty-int", &[(MARK, &mark.display().to_string())]);
    assert!(
        int.saw("ready", Duration::from_secs(8)),
        "the child started: {}",
        int.said()
    );
    int.type_in(b"\x03");
    hears_the_ctrl_c(&int, &mark);
}

/// Names what [`in_a_session_of_its_own`] does when it is run again.
const SESSION: &str = "PROVISION_SESSION_TEST";
/// The file the child that hears a Ctrl-C makes.
const MARK: &str = "PROVISION_SESSION_MARK";

/// This test binary's line to run [`in_a_session_of_its_own`] alone.
fn again() -> Vec<String> {
    vec![
        std::env::current_exe().unwrap().display().to_string(),
        "--exact".to_owned(),
        "create::in_a_session_of_its_own".to_owned(),
        "--nocapture".to_owned(),
        "--test-threads=1".to_owned(),
    ]
}

/// This test binary run again under `script`, on a terminal of its own:
/// what it prints is kept, and what is typed reaches the terminal.
struct Pty {
    child: std::process::Child,
    out: Arc<Mutex<Vec<u8>>>,
}

impl Pty {
    fn start(mode: &str, env: &[(&str, &str)]) -> Pty {
        let line = again()
            .iter()
            .map(|w| format!("'{w}'"))
            .collect::<Vec<_>>()
            .join(" ");
        Pty::spawn(
            Command::new("script").args(["-q", "-e", "-c", &line, "/dev/null"]),
            mode,
            env,
        )
    }

    /// `start`, with the run's SIGINT ignored at its entry, as a `cmd &`
    /// from a shell that is not interactive does: what the child on the
    /// terminal inherits then is what
    /// [`a_child_on_a_terminal_hears_its_ctrl_c_when_the_run_ignores_sigint`]
    /// checks the child does not depend on.
    fn start_ignoring_sigint(mode: &str, env: &[(&str, &str)]) -> Pty {
        let line = again()
            .iter()
            .map(|w| format!("'{w}'"))
            .collect::<Vec<_>>()
            .join(" ");
        // `line` travels as $0: putting it in the script text would ask
        // the shell there to read its quotes a second time.
        let outer = "trap '' INT; exec script -q -e -c \"$0\" /dev/null";
        Pty::spawn(Command::new("sh").args(["-c", outer, &line]), mode, env)
    }

    fn spawn(command: &mut Command, mode: &str, env: &[(&str, &str)]) -> Pty {
        command
            .env(SESSION, mode)
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let out: Arc<Mutex<Vec<u8>>> = Arc::default();
        let (mut pipe, kept) = (child.stdout.take().unwrap(), Arc::clone(&out));
        std::thread::spawn(move || {
            let mut chunk = [0u8; 1024];
            while let Ok(n) = io::Read::read(&mut pipe, &mut chunk) {
                if n == 0 {
                    break;
                }
                kept.lock().unwrap().extend_from_slice(&chunk[..n]);
            }
        });
        Pty { child, out }
    }

    fn type_in(&mut self, bytes: &[u8]) {
        let stdin = self.child.stdin.as_mut().unwrap();
        io::Write::write_all(stdin, bytes).unwrap();
        io::Write::flush(stdin).unwrap();
    }

    fn said(&self) -> String {
        String::from_utf8_lossy(&self.out.lock().unwrap()).into_owned()
    }

    /// Whether the terminal showed `text` within `bound`.
    fn saw(&self, text: &str, bound: Duration) -> bool {
        let began = Instant::now();
        while began.elapsed() < bound {
            if self.said().contains(text) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The side of the tests above that runs in a session of its own, under
/// `setsid` or `script`: it does what [`SESSION`] names. Run as one of the
/// tests, with no [`SESSION`], it does nothing.
#[test]
fn in_a_session_of_its_own() {
    let bound = Duration::from_secs(1);
    match std::env::var(SESSION).as_deref() {
        Ok("group") => {
            // Each sleep is named for this run alone, a length no other
            // test asks for and this process's id, so a count of them on
            // the whole host sees no other worktree's.
            let me = std::process::id();
            let system = provision::create::System;
            let run = |length: &str, cmd: &str| {
                let cmd = line(&["-c", cmd]);
                match length {
                    "77" => system.run_env_within("sh", &cmd, &[], bound),
                    "78" => system.ask_within("sh", &cmd, bound),
                    _ => system.run_last_error_within("sh", &cmd, &[], bound),
                }
                .unwrap_err()
            };
            for length in ["77", "78", "79"] {
                let sleep = format!("sleep {length}.{me}");
                let e = run(length, &format!("{sleep} & wait"));
                assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
                std::thread::sleep(Duration::from_millis(200));
                assert_eq!(running_anywhere(&sleep), 0, "a grandchild ran on: {sleep}");
            }
        }
        Ok("tty-read") => {
            let out = provision::create::System
                .run_env_within(
                    "sh",
                    &line(&["-c", "read x </dev/tty; echo got:$x >/dev/tty"]),
                    &[],
                    Duration::from_secs(10),
                )
                .unwrap();
            assert_eq!(out.status, Some(0));
        }
        Ok("tty-int") => {
            // The Ctrl-C ends this process too, and the terminal hangs up
            // after it: the child keeps out of the hangup, so its mark says
            // whether the Ctrl-C reached it, not who went first. It says
            // the word after the mark, so the test can wait on the child's
            // own signal rather than guess when the key arrived. It keeps
            // listening until the run's own bound ends it: a child that
            // stopped listening on a timer of its own could miss a Ctrl-C
            // a loaded host delivers late, and no waiting by the test could
            // bring the mark back then.
            // The ready line carries whether the shell entered with its
            // SIGINT ignored, from the SIGINT bit of its SigIgn mask
            // (value 2: signal N sits at bit N minus 1): the wait names
            // that in its failure, so a child that never heard the key
            // says why it could not have heard it. Only the last hex
            // digit of the mask is read, since signal 2 is value 2 of the
            // lowest hex digit: a mask with bit 63 set cannot saturate
            // dash's 64 bit arithmetic then. A mask that is not hex
            // digits leaves ign=unknown, rather than killing the shell
            // before its ready line.
            let script = "trap 'touch \"$PROVISION_SESSION_MARK\"; \
                          echo heard >/dev/tty; exit 0' INT; \
                          trap '' HUP; \
                          ign=unknown; \
                          mask=$(grep SigIgn /proc/$$/status 2>/dev/null | awk '{print $2}'); \
                          case \"$mask\" in \
                            '' | *[!0-9a-fA-F]*) : ;; \
                            *) \
                              d=${mask#\"${mask%?}\"}; \
                              case \"$d\" in \
                                2|3|6|7|a|b|e|f|A|B|E|F) ign=yes ;; \
                                *) ign=no ;; \
                              esac ;; \
                          esac; \
                          echo \"ready sigint=$ign\" >/dev/tty; \
                          while :; do sleep 0.1; done";
            // `env --default-signal` (GNU coreutils 8.31 and later)
            // resets SIGINT to its default before the exec: a shell
            // that is not interactive cannot trap a signal it entered
            // ignored, and an ignored signal survives exec, so the child
            // of a run started with SIGINT ignored (any `cmd &` from a
            // shell that is not interactive) would never hear the Ctrl-C.
            // `env` execs `sh` in its place, so the child still keeps the
            // caller's group, which is the other half of what this law
            // checks.
            // The bound is 30 s, longer than the law's worst case from the
            // child's start: up to 8 s for the ready line, then 8 s of
            // first wait and 10 s of extra wait after the key, 26 s in
            // all. A bound nearer 20 s would end the child while the wait
            // is still going, and name a key that came late as one that
            // never reached the trap.
            let _ = provision::create::System.run_env_within(
                "env",
                &line(&["--default-signal=INT", "sh", "-c", script]),
                &[],
                Duration::from_secs(30),
            );
        }
        _ => {}
    }
}

/// How many processes answer to exactly `args`, read from `ps`. This counts
/// beyond this test's own children: the grandchild is the child of a
/// child, and the group is what the bound must end. The first letter in
/// brackets keeps the probe's own `grep` line from matching itself.
fn running_anywhere(args: &str) -> usize {
    let (head, tail) = args.split_at(1);
    let probe = format!("ps -eo args= | grep -c '^[{head}]{tail}$'");
    let out = provision::create::System
        .ask("sh", &line(&["-c", &probe]))
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(usize::MAX)
}

/// `input_within` waits its own bound, not [`ASK_BOUND`]: a shorter one ends
/// the command sooner, and a longer one lets it run past the bound on a
/// question.
#[test]
fn input_within_waits_its_own_bound() {
    let short = Duration::from_secs(1);
    let began = Instant::now();
    let e = provision::create::System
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
    let out = provision::create::System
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
    let out = provision::create::System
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
    let out = provision::create::System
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
    let steps = machine_steps(&machine()).unwrap();
    let reload = steps.last().unwrap();
    assert_eq!(
        reload.act,
        Act::Machine {
            on: "acme-web".to_owned(),
            act: MachineAct::Exec(Run::streamed(
                Who::Root,
                GuestCommand::new("systemctl", &["daemon-reload"]).unwrap(),
                RELOAD_BOUND
            )),
        }
    );
    assert!(reload.unless.is_none(), "applied on every run");
}

/// A machine that is there and runs, with the user made: the create
/// installs the default tag's release over it, as it does everywhere.
fn made_machine() -> Fake {
    let fake = Fake::default();
    publish_signed(&fake, "v2.0.0");
    fake
}

/// The machine has `cpus` and `memory_mib`, not its size.
fn sized(fake: &Fake, cpus: u16, memory_mib: u32) {
    fake.port
        .sized(&target(), Size::new(cpus, memory_mib).unwrap());
}

/// The resize to the factory's size, 4 CPUs and 8 GiB.
const RESIZED: &str = "port resize acme-web 4 8192MiB";

#[test]
fn a_running_machine_below_its_size_is_given_it_and_systemd_reloaded() {
    let d = Dirs::new();
    let fake = made_machine();
    sized(&fake, 2, 4096);
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let at = |start: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(start))
            .unwrap_or_else(|| panic!("no {start} in {calls:#?}"))
    };
    let set = at(RESIZED);
    let reload = at("port exec acme-web: systemctl daemon-reload");
    let slice = at("port exec acme-web: systemctl show tehas.slice -p MemoryMax --value");
    let timers = calls
        .iter()
        .position(|c| c.contains("start the enabled") || c.contains("list-unit-files"))
        .unwrap();
    assert!(
        set < reload && reload < slice && slice < timers,
        "{calls:#?}"
    );
}

#[test]
fn a_machine_at_its_size_is_left_as_it_is() {
    let d = Dirs::new();
    let fake = made_machine();
    let said = run_create(&fake, &d, &d.release()).unwrap();
    assert!(
        fake.port.never(|c| matches!(c, Call::Resize(..))),
        "nothing to set"
    );
    assert!(said.iter().any(|l| l == "the machine is at its size"));
}

#[test]
fn a_running_machine_is_never_given_less_memory() {
    let d = Dirs::new();
    let fake = made_machine();
    sized(&fake, 4, 16384);
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains("16GiB") && e.contains("industry factory drain acme-web"),
        "{e}"
    );
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.starts_with("port resize") || c.contains(SETUP)),
        "stopped before the machine was touched"
    );
}

#[test]
fn a_stopped_machine_is_given_a_smaller_size_before_it_starts() {
    let d = Dirs::new();
    let fake = made_machine();
    sized(&fake, 4, 16384);
    // A stopped machine cannot say which tehas it has, so the release is
    // installed again.
    fake.port.machine(&target(), Presence::Stopped);
    publish_signed(&fake, "v2.0.0");
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let set = calls.iter().position(|c| c == RESIZED).unwrap();
    let start = calls
        .iter()
        .position(|c| c == "port start acme-web")
        .unwrap();
    assert!(set < start, "{calls:#?}");
}

#[test]
fn a_limit_that_cannot_be_read_stops_the_create() {
    let d = Dirs::new();
    let fake = made_machine();
    fake.port.fail(
        MachineOp::Size,
        Times::Always,
        MachineFault::Refused(
            Refusal::Invalid,
            Said::new("read limits.cpu of acme-web: no such key"),
        ),
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("limits.cpu") && e.contains("no such key"), "{e}");
    assert!(fake.port.never(|c| matches!(c, Call::Resize(..))));
}

// --- factory grow ------------------------------------------------------------

/// The machine's copy of instance.env, as create pushed it with `n` cycles.
fn pushed_cycles(fake: &Fake, n: u32) {
    let path = GuestPath::new(&format!("{}/instance.env", instance_on_machine("tehas"))).unwrap();
    fake.port.file(
        &target(),
        &path,
        format!("TEHAS_REPO=acme/web\nTEHAS_MAX_CYCLES={n}\n").as_bytes(),
    );
}

fn grown(fake: &Fake, concurrency: u32) -> (Result<bool, String>, Vec<String>) {
    let mut said = Vec::new();
    let got = grow(fake, &machine(), concurrency, &mut |l: &str| {
        said.push(l.to_owned())
    });
    (got, said)
}

/// A running machine below its size is given it while it runs, systemd
/// reloaded and the slice checked; nothing else runs on it.
#[test]
fn grow_gives_a_running_machine_its_larger_size() {
    let fake = made_machine();
    sized(&fake, 2, 4096);
    pushed_cycles(&fake, 3);
    let (got, said) = grown(&fake, 3);
    assert_eq!(got, Ok(true), "{said:?}");
    let calls = fake.calls();
    let at = |start: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(start))
            .unwrap_or_else(|| panic!("no {start} in {calls:#?}"))
    };
    let set = at(RESIZED);
    let reload = at("port exec acme-web: systemctl daemon-reload");
    let slice = at("port exec acme-web: systemctl show tehas.slice -p MemoryMax --value");
    assert!(set < reload && reload < slice, "{calls:#?}");
    assert!(
        !calls
            .iter()
            .any(|c| c.contains(SETUP) || c.contains("drain")),
        "no setup and no drain: {calls:#?}"
    );
    assert!(
        said[0].starts_with("grow the machine while it runs"),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|l| l.contains("cycles at once")),
        "{said:?}"
    );
}

/// The cycles tehas runs at once reach it only at setup: a grow says they
/// follow at the next create.
#[test]
fn grow_says_the_cycles_follow_at_the_next_create() {
    let fake = made_machine();
    sized(&fake, 2, 4096);
    pushed_cycles(&fake, 2);
    let (got, said) = grown(&fake, 4);
    assert_eq!(got, Ok(true));
    assert!(
        said.iter().any(|l| l
            == "it runs 2 cycles at once and its size has 4: tehas takes them at setup, so they follow at `industry factory create acme-web`"),
        "{said:?}"
    );
    assert_eq!(cycles_behind(&fake, &machine(), 2), Ok(None));
}

/// The machine's copy is read as the shell reads it: a line of a here
/// document after the real one sets nothing, so the cycles are not behind.
#[test]
fn cycles_behind_reads_the_copy_as_the_shell_does() {
    let fake = made_machine();
    let path = GuestPath::new(&format!("{}/instance.env", instance_on_machine("tehas"))).unwrap();
    fake.port.file(
        &target(),
        &path,
        b"TEHAS_REPO=acme/web\nTEHAS_MAX_CYCLES=4\ncat >/dev/null <<EOF\nTEHAS_MAX_CYCLES=1\nEOF\n",
    );
    assert_eq!(cycles_behind(&fake, &machine(), 4), Ok(None));
    assert!(cycles_behind(&fake, &machine(), 5).unwrap().is_some());
}

/// A machine at its size, larger on one limit, stopped or not made is left
/// alone without a word: a smaller size waits for a drain and a create.
#[test]
fn grow_leaves_a_shrink_and_a_machine_at_its_size_alone() {
    for (cpus, mib) in [(4, 8192), (4, 16384), (8, 8192), (2, 16384)] {
        let fake = made_machine();
        sized(&fake, cpus, mib);
        let (got, said) = grown(&fake, 3);
        assert_eq!(got, Ok(false), "{cpus} {mib}");
        assert!(said.is_empty(), "{cpus} {mib}: {said:?}");
        assert!(
            fake.port.never(|c| matches!(c, Call::Resize(..))),
            "{cpus} {mib}"
        );
    }
    let fake = made_machine();
    sized(&fake, 2, 4096);
    fake.port.machine(&target(), Presence::Stopped);
    assert_eq!(grown(&fake, 3).0, Ok(false));
    assert!(fake.port.never(|c| matches!(c, Call::Resize(..))));
}

#[test]
fn a_slice_behind_the_size_stops_the_create_before_the_timers_start() {
    let d = Dirs::new();
    let fake = made_machine();
    fake.port.answer(
        &target(),
        &Who::Root,
        &GuestCommand::new("systemctl", &SLICE_MEMORY_MAX).unwrap(),
        &[ran(0, b"4294967296\n", "")],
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

/// A run as the factory's user in the release's tree.
const RELEASE_CHECK: &str = "in /home/tehas/tehas/current as tehas";

#[test]
fn a_create_over_a_release_whose_check_fails_levels_the_tools_first() {
    let d = Dirs::new();
    let fake = running_factory();
    // The check fails until the tools are level, then passes.
    fake.port.answer(
        &target(),
        &Who::User {
            name: tehas(),
            session: Some(1001),
        },
        &GuestCommand::new("./install.sh", &["--check"]).unwrap(),
        &[ran(1, b"", ""), ran(0, b"", "")],
    );
    let said = run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    let at = |end: &str| {
        calls
            .iter()
            .rposition(|c| c.starts_with("port exec acme-web") && c.ends_with(end))
            .unwrap_or_else(|| panic!("{end} not in {calls:#?}"))
    };
    let bootstrap = at("as tehas: ./bootstrap.sh user");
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

/// The command that runs what the install left owed, as the create runs it.
const PENDING: &str =
    "bash -c . /home/tehas/tehas/env.sh; exec /home/tehas/tehas/bin/tehas update --pending";

/// The machine's `install.sh --check` fails while a follow-up is owed, so the
/// follow-ups run after everything that can record or need one, and before
/// the last check (tehas-app/tehas-industry#2872).
#[test]
fn a_first_create_runs_the_follow_ups_before_the_check_that_decides() {
    let d = Dirs::new();
    for (fake, settings, installer) in [
        (fresh_machine(), d.settings(), "./install.sh"),
        (fresh_release_machine(), d.release(), SETUP),
    ] {
        // Owed until the follow-ups ran: each check before that exits 1.
        let before = if installer == SETUP { 1 } else { 0 };
        let mut checks = vec![ran(1, b"", "Follow-ups: NOT DONE"); before];
        checks.push(ran(0, b"", ""));
        fake.port.answer(
            &target(),
            &Who::User {
                name: tehas(),
                session: Some(1001),
            },
            &GuestCommand::new("./install.sh", &["--check"]).unwrap(),
            &checks,
        );
        run_create(&fake, &d, &settings).unwrap();
        let calls = fake.calls();
        let all = |part: &str| -> Vec<usize> {
            (0..calls.len())
                .filter(|&i| calls[i].starts_with("port exec") && calls[i].contains(part))
                .collect()
        };
        let pending = all(PENDING);
        assert_eq!(pending.len(), 1, "one call: {calls:#?}");
        let pending = pending[0];
        assert_eq!(
            calls[pending],
            format!("port exec acme-web in /home/tehas as tehas: {PENDING}")
        );
        assert!(all(installer)[0] < pending, "{calls:#?}");
        let bootstrap = all("as tehas: ./bootstrap.sh user");
        assert!(*bootstrap.last().unwrap() < pending, "{calls:#?}");
        assert!(
            pending < *all("./install.sh --check").last().unwrap(),
            "{calls:#?}"
        );
    }
}

#[test]
fn a_follow_up_that_fails_stops_the_create_with_its_reason() {
    const WHY: &str = "labels: tehas labels exited 1; the step is not done";
    let d = Dirs::new();
    for (fake, settings) in [
        (fresh_machine(), d.settings()),
        (fresh_release_machine(), d.release()),
    ] {
        fake.exits(PENDING, 1, WHY);
        let e = run_create(&fake, &d, &settings).unwrap_err();
        assert_eq!(
            e,
            format!("{FOLLOW_UPS}: exit 1: the machine said \"{WHY}\"")
        );
        let calls = fake.calls();
        assert!(calls.last().unwrap().ends_with(PENDING), "{calls:#?}");
    }
}

/// `tehas update --pending` ending 78 is the factory's refusal, such as a
/// mint its adapter host refused: the create stops with the factory's own
/// line and says to fix it first. 75 alone says to run it again. A factory
/// before tehas 2.2.1 ends 75 with this one line for a refused mint and for
/// a host that is not there, so the words say where the two are told apart
/// (tehas-app/tehas-factory#5725).
#[test]
fn a_follow_up_that_ends_78_is_a_refusal_to_fix_and_75_a_word_to_run_again() {
    // The factory's own last lines: tehas 2.2.1's for a refused mint, and
    // the one of every tehas 2.2 for ids that are still owed.
    const REFUSED: &str = "tehas update: no token was minted through the upstream: the mint was \
                           refused, so the ids of the accounts were not recorded and nothing \
                           moved: fix what the refusal above names, then run tehas update \
                           --pending again";
    const OWED: &str = "tehas update: the ids of the accounts are still owed: no token was minted \
                        through the upstream, so nothing was recorded and no follow-up ran; once \
                        the adapter host answers, run tehas update --pending again";
    let d = Dirs::new();
    for (code, why, means) in [
        (78, REFUSED, FOLLOW_UPS_REFUSED),
        (75, OWED, FOLLOW_UPS_AGAIN),
    ] {
        let fake = fresh_release_machine();
        fake.exits(PENDING, code, why);
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert_eq!(
            e,
            format!("{FOLLOW_UPS}: exit {code}: the machine said \"{why}\"; {means}")
        );
        let calls = fake.calls();
        assert!(calls.last().unwrap().ends_with(PENDING), "{calls:#?}");
    }
    for means in [FOLLOW_UPS_REFUSED, FOLLOW_UPS_AGAIN] {
        assert!(means.contains("run tehas update --pending as the factory's user"));
        assert!(means.contains("the lines above the last"));
    }
    assert!(!FOLLOW_UPS_REFUSED.contains("once one does"));
    assert!(FOLLOW_UPS_AGAIN.contains("run the command again once one does"));
    assert!(FOLLOW_UPS_AGAIN.contains("before tehas 2.2.1"));
    assert!(FOLLOW_UPS_AGAIN.contains("the line does not tell which"));
}

/// A factory that is up owes nothing: the create asks once, and tehas
/// answers that nothing is owed.
#[test]
fn a_create_over_a_healthy_factory_asks_for_the_follow_ups_once() {
    let d = Dirs::new();
    let fake = running_factory();
    run_create(&fake, &d, &d.release()).unwrap();
    let asked = fake.calls().iter().filter(|c| c.ends_with(PENDING)).count();
    assert_eq!(asked, 1, "{:#?}", fake.calls());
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
    use provision::create::with_industry_version;
    assert_eq!(
        with_industry_version(
            "GH_TOKEN=gh\nTEHAS_INDUSTRY_VERSION=v0.0.1\nTEHAS_MANAGER_VERSION=v0.0.2\n",
            "0.9.4"
        ),
        "GH_TOKEN=gh\nTEHAS_INDUSTRY_VERSION=v0.0.1\n\
         # Set by industry: the industry that runs this factory.\n\
         TEHAS_MANAGER_VERSION=v0.9.4\n",
        "industry's line alone, under the name tehas 1.x reads; the old name it ignores"
    );
}

#[test]
fn create_hands_the_factory_industrys_version() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let env = fake.pushed()[ENV_AT].clone();
    assert!(
        env.ends_with(&format!(
            "# Set by industry: the industry that runs this factory.\nTEHAS_MANAGER_VERSION=v{0}\n",
            INDUSTRY_VERSION
        )),
        "{env}"
    );
}

/// An install writes the version it is given, the binary's, and never its
/// own crate's `CARGO_PKG_VERSION`, which becomes 0.1.0 once create moves
/// out of the binary's crate (I7). The version given is no crate's, so a
/// read of the crate's own fails here.
#[test]
fn an_install_writes_the_version_it_is_given() {
    let version = INDUSTRY_VERSION;
    let d = Dirs::new();
    let fake = fresh_release_machine();
    create(
        &fake,
        &d.release(),
        &d.repo,
        &d.secrets,
        "acme-web",
        (version, None),
        &mut |_: &str| {},
    )
    .unwrap();
    let env = fake.pushed()[ENV_AT].clone();
    assert!(env.ends_with("\nTEHAS_MANAGER_VERSION=v9.8.7\n"), "{env}");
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
    assert_eq!(
        env,
        format!(
            "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
             # Set by industry from [models].\nPI_ENSEMBLE_SUBAGENT_MODEL=coder\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=big\nPI_ENSEMBLE_MODEL_OPS=small-model\n\
             PI_ENSEMBLE_PROVIDER_OPS=local\n\
             {HOST_LINES}{ID_LINES}# Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n"
        ),
        "the size's line stays last"
    );
    assert!(
        fake.calls()
            .iter()
            .any(|c| c.contains("--provider big --model coder --endpoint https://big.example/v1")),
        "tehas setup is given the default of [models]: {:#?}",
        fake.calls()
    );
}

// --- A factory's own app ------------------------------------------------------

/// The ID of a factory's own app in these tests, and the key of another
/// app: the two offline checks of the own-App arm tell a factory's own
/// pair from industry's by key and ID alike.
const FACTORY_APP_ID: u64 = 77;
const OWN_APP_KEY: &str = include_str!("../../fixtures/test-own-app-key.pem");
/// The login the site knows that app by, the slug of [`with_factory_app`].
const OWN_APP_LOGIN: &str = "acme-web-app[bot]";

/// Settings whose factory acts as an app of its own at `tag`, its key in
/// its own layer beside industry's.
fn with_factory_app(d: &Dirs, tag: &str, key: bool) -> settings::Settings {
    let mut s = d.release();
    let f = s.factories.get_mut("acme-web").unwrap();
    f.app = Some(settings::FactoryAdapter {
        app_id: FACTORY_APP_ID,
        slug: "acme-web-app".to_owned(),
    });
    f.tag = tag.to_owned();
    let own = if key {
        format!(
            "{}INDUSTRY_FACTORY_APP_KEY={}\n",
            own_layer(),
            b64(OWN_APP_KEY)
        )
    } else {
        own_layer()
    };
    d.layer("acme-web.env", &own);
    s
}

#[test]
fn a_factory_app_without_its_key_names_the_command_that_sets_it() {
    let d = Dirs::new();
    let s = with_factory_app(&d, "v2.0.0", false);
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

/// The create of a factory with an app of its own, refused before anything
/// is touched: the error.
fn own_app_refused(fake: &Fake, d: &Dirs, s: &settings::Settings) -> String {
    let e = run_create(fake, d, s).expect_err("the create stops");
    assert!(fake.calls().is_empty(), "nothing ran: {:#?}", fake.calls());
    assert!(fake.pushed().is_empty(), "no byte is pushed");
    for line in OWN_APP_KEY.lines().filter(|l| !l.starts_with("-----")) {
        assert!(!e.contains(line), "the key stands in the refusal");
    }
    e
}

/// The site is asked, with the key the factory's secrets hold and as the app
/// its settings name, whose key it is, for the factory's repository, and a
/// key of another app stops the create before anything is touched, both apps
/// named (tehas-app/tehas-industry#3125).
#[test]
fn a_key_of_another_app_than_the_settings_name_stops_the_create() {
    let d = Dirs::new();
    let s = with_factory_app(&d, "v2.0.0", true);
    let fake = fresh_release_machine();
    *fake.own_app.says.lock().unwrap() = Ok("other-app[bot]".to_owned());
    let e = own_app_refused(&fake, &d, &s);
    assert_eq!(
        e,
        "acme-web: the key in its secrets is of the app other-app[bot], and its factory.toml \
         names acme-web-app[bot] (ID 77): put the slug and the key of one app; nothing was touched"
    );
    assert_eq!(
        *fake.own_app.asks.lock().unwrap(),
        ["acme/web as the app 77"]
    );
    assert!(fake.cred_asks().is_empty(), "and nothing is asked after it");
}

/// The site takes no assertion that another app's key signed, and does not
/// say whose the key is: the refusal names the app the settings name and
/// says that the key is not its own. One ID the site does not know is said
/// as that.
#[test]
fn a_key_the_site_does_not_take_for_the_id_stops_the_create() {
    for (o, why) in [
        (Outcome::SignedOut, "the key is of another app"),
        (Outcome::NotFound, "the site knows no app of the ID"),
    ] {
        let d = Dirs::new();
        let s = with_factory_app(&d, "v2.0.0", true);
        let fake = fresh_release_machine();
        *fake.own_app.says.lock().unwrap() = Err(o);
        let e = own_app_refused(&fake, &d, &s);
        assert!(e.contains(why), "{e}");
        assert!(e.contains("acme-web-app[bot] (ID 77)"), "{e}");
        assert!(!e.contains("could not be asked"), "{e}");
    }
}

/// A question that got no answer says nothing of the key: it is said as a
/// question that could not be asked, and stops the create too.
#[test]
fn a_key_that_cannot_be_asked_about_stops_the_create_as_that() {
    let down = Outcome::Unavailable {
        why: tehas_ports::Passing::Unreachable,
        sent: tehas_ports::Sent::No,
    };
    let refused = [
        (Err(down), None, "the site could not be reached"),
        (Err(Outcome::Forbidden), None, "this actor may not do this"),
        (
            Ok(OWN_APP_LOGIN.to_owned()),
            Some("no child host stands here"),
            "no child host stands here",
        ),
    ];
    for (says, shut, why) in refused {
        let d = Dirs::new();
        let s = with_factory_app(&d, "v2.0.0", true);
        let fake = fresh_release_machine();
        *fake.own_app.says.lock().unwrap() = says;
        *fake.own_app.shut.lock().unwrap() = shut.map(str::to_owned);
        let e = own_app_refused(&fake, &d, &s);
        assert!(e.contains("could not be asked"), "{e}");
        assert!(e.contains(why), "{e}");
        assert!(!e.contains("of another app"), "{e}");
    }
}

/// What can be said without the site is said without it: industry's own key
/// in the factory's secrets, and industry's own app in its settings.
#[test]
fn industrys_own_key_or_app_as_the_factorys_own_is_refused_unasked() {
    let d = Dirs::new();
    let mut s = with_factory_app(&d, "v2.0.0", true);
    let fake = fresh_release_machine();
    s.factories
        .get_mut("acme-web")
        .unwrap()
        .app
        .as_mut()
        .unwrap()
        .app_id = APP_ID;
    let e = own_app_refused(&fake, &d, &s);
    assert!(
        e.contains(&format!(
            "names the adapter's app of industry (ID {APP_ID})"
        )),
        "{e}"
    );
    let s = with_factory_app(&d, "v2.0.0", true);
    let copied = format!("{}INDUSTRY_FACTORY_APP_KEY={}\n", own_layer(), b64(APP_KEY));
    d.layer("acme-web.env", &copied);
    let e = own_app_refused(&fake, &d, &s);
    assert!(
        e.contains("the key of the factory's app in its secrets is industry's key"),
        "{e}"
    );
    assert!(fake.own_app.asks.lock().unwrap().is_empty());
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

/// The secrets `secret_names` lists, which `config-check --render` writes
/// as `env.redacted`, are exactly those the push writes into a factory's
/// `~/.config/tehas/env`, in its order: the push and the render's list
/// cannot drift (tehas-backlog #1828). Read on the render's own fixture, a
/// factory on the gateway that the chat reads, with
/// stand-in secrets: a pushed line names a secret when its value is one.
#[test]
fn the_pushed_secrets_are_the_render_s_secret_names() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../xtask/tests/fixtures/config-check/acme");
    let root = testing::TestDir::new("provision-secret-names");
    let copy = root.join("acme");
    settings::copy(&fixture, &copy, true).unwrap();
    let s = settings::load(&copy).unwrap();
    let mut checked = 0;
    for f in s.factories.values() {
        let gateway = format!("gk-{}", "a".repeat(32));
        let chat = format!("mcp-chat-{}", "b".repeat(32));
        let all = format!(
            "{}={gateway}\n{}={chat}\n",
            settings::gateway_key_env(&f.name),
            settings::mcp_key_env(&f.name),
        );
        let env = provision::create::upgrade_tokens(&s, f, &all, "2.0.0", None, &[]).unwrap();
        let stand_ins = [&gateway, &chat];
        let pushed: Vec<String> = env
            .lines()
            .filter_map(|l| l.split_once('='))
            .filter(|(_, v)| stand_ins.iter().any(|s| s.as_str() == *v))
            .map(|(n, _)| n.to_owned())
            .collect();
        let names = settings::view::secret_names(&s, f).unwrap();
        assert_eq!(pushed, names, "{}", f.name);
        checked += names.len();
    }
    assert!(
        checked >= 2,
        "a gateway key and the MCP key were checked: {checked}"
    );
}

/// The read server is switched on for a release that has the interface, and for
/// one alone: any other stops every command on the setting.
#[test]
fn the_read_server_is_industrys_to_switch_on() {
    use provision::create::{takes_reads, with_read_server};
    let kit = [factory_read::FEATURE];
    for (tag, words, takes) in [
        ("v2.4.0", &kit[..], true),
        ("v2.4.0-alpha.5", &kit, true),
        // These have the unit, and refuse the setting with every command.
        ("v2.4.0-alpha.1", &kit, false),
        ("v2.4.0-alpha.3", &kit, false),
        ("v2.4.0-alpha.4", &kit, false),
        ("v2.5.1", &kit, true),
        ("v2.4.0", &[], false),
        ("v2.3.1", &kit, false),
        ("main", &kit, false),
    ] {
        assert_eq!(takes_reads(tag, words), takes, "{tag} {words:?}");
    }
    let own = "A=1\nTEHAS_READ_SERVER=off\nexport TEHAS_READ_SERVER=on\nB=2\n";
    assert_eq!(with_read_server(own, false), "A=1\nB=2\n");
    let on = with_read_server(own, true);
    assert_eq!(on.matches(factory_read::SETTING).count(), 1, "{on}");
    assert!(on.ends_with("\nTEHAS_READ_SERVER=on\n"), "{on}");
}

/// A step on the machine takes no environment, input, last line or host
/// bound: one given them is refused before anything runs, never run without
/// them. The bound a machine step waits belongs to the `Run` its act
/// carries.
#[test]
fn a_machine_step_with_a_secret_is_refused() {
    let base = provision::create::boot_step("acme-web");
    let with_env = {
        let mut s = base.clone();
        s.env = vec![("TOKEN".to_owned(), "x".to_owned())];
        s
    };
    let last = Step {
        last_error: true,
        ..base.clone()
    };
    let bounded = Step {
        within: Some(Duration::from_secs(60)),
        ..base.clone()
    };
    for step in [
        base.clone().input("secret".to_owned()),
        with_env,
        last,
        bounded,
    ] {
        let fake = Fake::default();
        let e = run_steps(&fake, &[step], &mut |_| {}).unwrap_err();
        assert_eq!(
            e,
            "wait for systemd: a step on the machine takes no environment, input, last line or bound"
        );
        assert!(fake.calls().is_empty(), "{:?}", fake.calls());
    }
}

/// The bound a host step's own test gives it: past the bound on a run, as a
/// step that means to do work is given.
const OWN_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// A bound is given to a run: a host command keeps it for the runner, a run
/// on the machine in its `Run`. A step on the machine that is no run, here
/// the wait for systemd, has none to give, and is refused.
#[test]
fn a_bound_is_given_to_a_run_and_refused_elsewhere() {
    let host = Step::new("build the image", "sh", line(&["/x"]))
        .within(OWN_BOUND)
        .unwrap();
    assert_eq!(host.within, Some(OWN_BOUND));

    let e = provision::create::boot_step("acme-web")
        .within(OWN_BOUND)
        .unwrap_err();
    assert_eq!(e, "wait for systemd: only a run takes a bound");
}

/// What the runner was given, for the tests of a host step's own bound:
/// the fake has no clock, so this is where the bound is seen.
#[derive(Default)]
struct Bounds {
    plain: RefCell<Vec<String>>,
    bounded: RefCell<Vec<(String, Duration)>>,
    /// The runs that keep their last line, with the bound each was given.
    last_line: RefCell<Vec<(String, Duration)>>,
}

impl Runner for Bounds {
    fn machines(&self) -> impl Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
        unreachable!("these steps ask no question")
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.plain.borrow_mut().push(Fake::line(program, args));
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }

    fn run_env_within(
        &self,
        program: &str,
        args: &[String],
        _env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        self.bounded
            .borrow_mut()
            .push((Fake::line(program, args), bound));
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }

    fn run_last_error_within(
        &self,
        program: &str,
        args: &[String],
        _env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        self.last_line
            .borrow_mut()
            .push((Fake::line(program, args), bound));
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }
}

/// A host step that carries a bound of its own reaches the runner through
/// `run_env_within` with it, the way a step on the machine carries its
/// limit in its `Run`. A step without one stays a plain run.
#[test]
fn a_step_with_a_bound_of_its_own_reaches_the_runner_with_it() {
    let runner = Bounds::default();
    let plain = Step::new("make a directory", "install", line(&["-d", "/tmp/x"]));
    let build = Step::new("build the image", "sh", line(&["/x"]))
        .within(OWN_BOUND)
        .unwrap();
    run_steps(&runner, &[plain, build], &mut |_| {}).unwrap();
    assert_eq!(*runner.plain.borrow(), ["install -d /tmp/x"]);
    assert_eq!(
        *runner.bounded.borrow(),
        [("sh /x".to_owned(), OWN_BOUND)],
        "only the step that carries one is bounded"
    );
}

/// The runner of the test below: a bounded run gives no answer within its
/// bound, and every other run fails the same way with no bound to name.
#[derive(Default)]
struct NeverAnswers;

impl Runner for NeverAnswers {
    fn machines(&self) -> impl Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
        unreachable!("these steps ask no question")
    }

    fn run(&self, program: &str, _args: &[String]) -> io::Result<Output> {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("{program}: no answer"),
        ))
    }

    fn run_env_within(
        &self,
        program: &str,
        _args: &[String],
        _env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("{program}: no answer in {bound:?}"),
        ))
    }
}

/// A host step cut off at its bound is a write whose end no one saw, and
/// must say so: the machine port keeps that truth in `Sent::Maybe`, and the
/// host step says it in its line, so a retry or a rollback after a bound
/// starts from "it may still be running or done", never from "it did not
/// happen". A plain run's failure keeps its plain words: the bound a step
/// carries is what adds the truth.
#[test]
fn a_bounded_write_at_its_bound_says_it_may_still_be_running() {
    let step = Step::new("build the image", "sh", line(&["/x"]))
        .within(OWN_BOUND)
        .unwrap();
    let e = run_steps(&NeverAnswers, &[step], &mut |_| {}).unwrap_err();
    assert_eq!(
        e,
        format!("build the image: sh: no answer in {OWN_BOUND:?}: it may still be running or done")
    );

    let plain = Step::new("make a directory", "install", line(&["-d", "/tmp/x"]));
    let e = run_steps(&NeverAnswers, &[plain], &mut |_| {}).unwrap_err();
    assert_eq!(e, "make a directory: install: no answer");
}

/// A step given both its input and a bound of its own is refused before
/// anything runs: the steps' runner gives `input` no bound, so the pair
/// would run with the bound silently dropped. A caller that wants both
/// says which one it means. The refusal reads as the one for a step on the
/// machine does.
#[test]
fn a_bound_given_with_input_is_refused() {
    let step = Step::new("write the rules", "tee", line(&["/tmp/rules"]))
        .input("a secret".to_owned())
        .within(OWN_BOUND)
        .unwrap();
    let fake = Bounds::default();
    let e = run_steps(&fake, &[step], &mut |_| {}).unwrap_err();
    assert_eq!(
        e,
        "write the rules: a step with a bound of its own takes no input"
    );
    assert!(fake.plain.borrow().is_empty() && fake.bounded.borrow().is_empty());
    assert!(fake.last_line.borrow().is_empty());
}

/// A step that keeps its last line is ended at its own bound, or at the
/// bound on a run, 30 minutes, when it has none: no way of running a host
/// step goes on for ever.
#[test]
fn a_last_line_step_is_bounded_with_or_without_a_bound_of_its_own() {
    let fake = Bounds::default();
    let own = Step::new("move the state", "sh", line(&["/x"]))
        .within(OWN_BOUND)
        .unwrap()
        .last_line();
    let flat = Step::new("unpack", "sh", line(&["/y"])).last_line();
    run_steps(&fake, &[own, flat], &mut |_| {}).unwrap();
    assert_eq!(
        *fake.last_line.borrow(),
        [
            ("sh /x".to_owned(), OWN_BOUND),
            ("sh /y".to_owned(), Duration::from_secs(30 * 60)),
        ]
    );
    assert!(fake.plain.borrow().is_empty() && fake.bounded.borrow().is_empty());
}

// --- The gateway's adapter upstream (#1773) -----------------------------------

/// The pins of the adapter listener's current and next server keys.
const PIN_NOW: [u8; 32] = [0x11; 32];
const PIN_NEXT: [u8; 32] = [0x22; 32];

/// Industry's gateway, its adapter listener on `listen` named `name` with
/// `pins`, or no adapter listener at all when `listen` is None.
fn adapter_gateway(
    listen: Option<&str>,
    name: Option<&str>,
    pins: &[[u8; 32]],
) -> settings::Gateway {
    settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: main_served(),
        models: r#"{"providers":{"local":{"models":[{"id":"small-model"}]}}}"#.to_owned(),
        catalog: None,
        adapter_listen: listen.map(|l| l.parse().unwrap()),
        adapter_cert: listen.map(|_| "/etc/industry/adapter/cert.pem".into()),
        adapter_cert_key: listen.map(|_| "/etc/industry/adapter/key.pem".into()),
        adapter_name: name.map(str::to_owned),
        adapter_cert_next: None,
        adapter_server_spki: pins.to_vec(),
    }
}

/// A listener named `gw.example.org` on 8481, with the current and the next
/// pin: what a factory gets is
/// `TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481` and both pins.
fn named_listener() -> settings::Gateway {
    adapter_gateway(
        Some("192.0.2.1:8481"),
        Some("gw.example.org"),
        &[PIN_NOW, PIN_NEXT],
    )
}

/// A release past the vendored kit's, which takes what the kit's words
/// open.
const PAST_THE_KIT: &str = "v2.31.0";

/// The release settings of `d`, the factory with its own models.json at
/// [`PAST_THE_KIT`], beside industry's gateway `g`.
fn beside(d: &Dirs, g: settings::Gateway) -> settings::Settings {
    let mut s = d.release();
    s.gateway = Some(g);
    let f = s.factories.get_mut("acme-web").unwrap();
    f.tag = PAST_THE_KIT.to_owned();
    d.client().give(f);
    s
}

impl Dirs {
    /// The factory's client certificate and key for the adapter upstream,
    /// beside the repository (#2634).
    fn client(&self) -> common::ClientFiles {
        common::ClientFiles::at(&self._root.join("client"))
    }
}

/// The kit word that opens the fifth line of the upstream's block, the
/// login the gateway's minted tokens act as. Industry holds no list of
/// it, so the laws below open and close it by its spelled out name.
const ADAPTER_UPSTREAM_LOGIN: &str = "adapter-upstream-login";

/// The vendored kit's words with the adapter upstream's word opened and
/// the login's word held closed: at the kit's pin the kit lists the
/// login's word too, and these laws hold the four-line path with it shut.
pub fn upstream_open() -> Vec<&'static str> {
    let mut words = factory_api::kit_words();
    words.push(factory_api::ADAPTER_UPSTREAM);
    words.retain(|w| *w != ADAPTER_UPSTREAM_LOGIN);
    words
}

/// The vendored kit's words with the adapter upstream's word taken out:
/// the fixture of a kit that keeps the upstream closed, as the vendored
/// kit's own words stood before the tag its PIN names.
pub fn closed_words() -> Vec<&'static str> {
    factory_api::kit_words()
        .into_iter()
        .filter(|w| *w != factory_api::ADAPTER_UPSTREAM)
        .collect()
}

/// A create of a fresh release machine, the push held to `words` (the
/// vendored kit's when None).
fn create_held_to(
    d: &Dirs,
    s: &settings::Settings,
    words: Option<Vec<&'static str>>,
) -> (Fake, Result<Vec<String>, String>) {
    let fake = fresh_release_machine();
    // The factory's own tag is published beside the fixture's, signed
    // with the same fixture key.
    let tag = &s.factories["acme-web"].tag;
    publish_signed(&fake, tag);
    *fake.words.borrow_mut() = words;
    let r = run_create(&fake, d, s);
    (fake, r)
}

/// A factory stands without a plugin that it does not get, and the create
/// says which one, and ends badly (#3309).
#[test]
fn a_create_ends_badly_when_a_plugin_is_not_in_force_after_it() {
    let d = Dirs::new();
    d.runs_plugins();
    let listed: String = ["notes", "review"]
        .map(|name| {
            format!(
                "\n[[plugin]]\nname = {name:?}\nrepo = \"https://example.org/{name}\"\ncommit = \"{}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n",
                "0".repeat(40)
            )
        })
        .concat();
    let s = d.over(
        common::loaded_with(&listed),
        settings::Source::Release {
            repo: "tehas-app/tehas-factory".to_owned(),
        },
    );
    let mut open = factory_api::kit_words();
    open.push(factory_api::PLUGIN_FLEET);
    let (_, r) = create_held_to(&d, &s, Some(open));
    let e = r.unwrap_err();
    assert!(e.contains("acme-web is up"), "{e}");
    assert!(e.contains("plugin review on acme-web: not in force"), "{e}");
    assert!(!e.contains("plugin notes"), "{e}");
}

/// A create puts broken settings on a factory's machine right by itself, but
/// not where the settings have a plugin on for it, which could lose its code.
#[test]
fn a_create_over_broken_settings_stops_only_where_a_plugin_is_on() {
    for (on, stops) in [("[]", false), ("[\"acme-web\"]", true)] {
        let d = Dirs::new();
        d.runs_plugins();
        let entry = format!(
            "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/notes\"\ncommit = \"{}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = {on}\n",
            "0".repeat(40)
        );
        let s = d.over(
            common::loaded_with(&entry),
            settings::Source::Release {
                repo: "tehas-app/tehas-factory".to_owned(),
            },
        );
        let fake = fresh_release_machine();
        publish_signed(&fake, &s.factories["acme-web"].tag);
        let mut open = factory_api::kit_words();
        open.push(factory_api::PLUGIN_FLEET);
        *fake.words.borrow_mut() = Some(open);
        // The file is there, and the factory's first answer is 78.
        fake.exits("test -e", 0, "");
        let r = run_create(&fake, &d, &s);
        if stops {
            let e = r.unwrap_err();
            assert!(e.contains("do not load, so nobody can say"), "{e}");
            let pushed = fake.pushed();
            assert!(
                !pushed.keys().any(|p| p.ends_with("/instance.env")),
                "the factory's settings stay as they are"
            );
        } else {
            r.unwrap();
        }
    }
}

/// A new factory has every listed plugin off unless its entry names the
/// factory, and the create ends with the ones that are off (#3232). With the fleet word closed
/// the push writes no plugin line, and nothing is said of one.
#[test]
fn a_create_names_the_plugins_that_are_off_on_the_new_factory() {
    let d = Dirs::new();
    d.runs_plugins();
    let plugin = |name: &str, yes: &str| {
        format!(
            "\n[[plugin]]\nname = {name:?}\nrepo = \"https://example.org/{name}\"\ncommit = \"{}\"\nceiling = \"view\"\n{yes}",
            "0".repeat(40)
        )
    };
    let listed = [
        plugin("review", ""),
        plugin("floorplan", "grants = \"view\"\n"),
        plugin("notes", "grants = \"view\"\nfactories = [\"acme-web\"]\n"),
    ]
    .concat();
    let s = d.over(
        common::loaded_with(&listed),
        settings::Source::Release {
            repo: "tehas-app/tehas-factory".to_owned(),
        },
    );
    let mut open = factory_api::kit_words();
    open.push(factory_api::PLUGIN_FLEET);
    let (fake, r) = create_held_to(&d, &s, Some(open));
    let said = r.unwrap();
    let off = "plugins off on acme-web: review, floorplan; one is on once its [[plugin]] entry in industry.toml names acme-web under factories";
    assert_eq!(said.last().map(String::as_str), Some(off), "{said:#?}");
    // Its own settings name its own plugins.
    let env = Dirs::instance_env_pushed(&fake);
    assert!(env.contains("TEHAS_PLUGINS=\"notes="), "{env}");
    for other in ["review", "floorplan", "TEHAS_PLUGINS_OFF"] {
        assert!(!env.contains(other), "{env}");
    }
    let (fake, r) = create_held_to(&d, &s, None);
    let said = r.unwrap();
    assert!(!said.iter().any(|l| l.contains("plugins off")), "{said:#?}");
    let env = Dirs::instance_env_pushed(&fake);
    assert!(!env.contains("TEHAS_PLUGINS"), "{env}");
}

/// How the ask of a plugin's repository starts: git, within its bounds.
const ASKS_GIT: &str = "ask: sh -c ulimit ";

/// A plugin's version is held to its commit before a create touches or asks
/// anything (#3232), also where it would tell a person to drain the factory
/// first: nobody drains one for a create that is refused after.
#[tokio::test]
async fn a_create_holds_a_plugins_version_before_it_touches_the_machine() {
    let d = Dirs::new();
    d.runs_plugins();
    let commit = "1".repeat(40);
    let s = d.over(
        common::loaded_with(&format!(
            "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/notes\"\nversion = \"1.2.0\"\ncommit = \"{commit}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n"
        )),
        settings::Source::Release {
            repo: "tehas-app/tehas-factory".to_owned(),
        },
    );
    let open = |fake: &Fake, at: &str| {
        let mut open = factory_api::kit_words();
        open.push(factory_api::PLUGIN_FLEET);
        *fake.words.borrow_mut() = Some(open);
        fake.answer(
            ASKS_GIT,
            0,
            &format!("{at}\tHEAD\n{at}\trefs/tags/v1.2.0\n"),
        );
    };
    let (at_work, mut works) = off_the_path_at(&d, "v2.2.0");
    works.plugins = s.plugins.clone();
    let before = at_work.calls().len();
    open(&at_work, &"2".repeat(40));
    let factory = Answers::at_work();
    let r = command_create(&at_work, &factory, &d, &works).await;
    let Err(provision::lifecycle::Stop::Settings(e)) = r else {
        panic!("{r:?}");
    };
    assert!(e.contains("plugin notes: its version 1.2.0 is at"), "{e}");
    assert_eq!(factory.asked(), Vec::<String>::new());
    assert!(at_work.pushed().is_empty(), "{:?}", at_work.pushed());
    let calls = at_work.calls();
    // But for which release the machine has, which is told first (#3396).
    assert!(
        calls[before..]
            .iter()
            .all(|c| c.starts_with(ASKS_GIT) || c == CURRENT || c.starts_with("port State(")),
        "{calls:#?}"
    );
    // At the commit it goes on, to the question of the drain.
    open(&at_work, &commit);
    let r = command_create(&at_work, &factory, &d, &works).await;
    assert!(
        matches!(&r, Err(provision::lifecycle::Stop::Failed(e)) if e.contains("not drained")),
        "{r:?}"
    );
    // And a new machine is made, at a release that runs plugins.
    let fake = fresh_release_machine();
    let mut s = s;
    s.factories.get_mut("acme-web").unwrap().tag = "v2.1.0".to_owned();
    publish_signed(&fake, "v2.1.0");
    open(&fake, &commit);
    command_create(&fake, &factory, &d, &s).await.unwrap();
}

/// The line that ran `tehas setup`, with its arguments.
fn setup_line(fake: &Fake) -> String {
    fake.calls()
        .into_iter()
        .find(|c| c.contains("/bin/tehas setup "))
        .expect("setup ran")
}

/// With the word closed, as on a kit whose words lack it (the fixture:
/// the vendored kit's words with the word taken out), a named adapter
/// listener changes nothing a create does: the pushed instance.env, the
/// setup arguments, and the App key's push and its removal are those of a
/// gateway with no adapter listener, byte for byte.
#[test]
fn with_the_upstream_word_closed_a_create_keeps_the_app_key_path() {
    assert!(!closed_words().contains(&factory_api::ADAPTER_UPSTREAM));
    let d = Dirs::new();
    let closed = Some(closed_words());
    let (plain, r) = create_held_to(
        &d,
        &beside(&d, adapter_gateway(None, None, &[])),
        closed.clone(),
    );
    r.unwrap();
    let (named, r) = create_held_to(&d, &beside(&d, named_listener()), closed);
    r.unwrap();
    let env = Dirs::instance_env_pushed(&named);
    assert_eq!(env, Dirs::instance_env_pushed(&plain));
    for (to, text) in named.pushed() {
        assert!(!text.contains("TEHAS_ADAPTER_UPSTREAM"), "{to}: {text}");
    }
    let setup = setup_line(&named);
    assert_eq!(setup, setup_line(&plain));
    assert!(
        setup.ends_with(
            "--app-id 5452597 --app-key-file /home/tehas/.config/tehas/github-app.pem.setup"
        ),
        "{setup}"
    );
    for fake in [&plain, &named] {
        let calls = fake.calls();
        assert!(
            calls
                .iter()
                .any(|c| c.starts_with("port put ") && c.contains("github-app.pem.setup")),
            "the key is pushed: {calls:#?}"
        );
        assert!(
            calls
                .iter()
                .any(|c| c.ends_with("rm -f -- /home/tehas/.config/tehas/github-app.pem.setup")),
            "and removed after setup: {calls:#?}"
        );
    }
}

/// The block the push writes with the word open beside [`named_listener`],
/// and the size's line after it.
const UPSTREAM_BLOCK: &str = "# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n\
     TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
     TEHAS_ADAPTER_UPSTREAM_SPKI=\"1111111111111111111111111111111111111111111111111111111111111111 \
     2222222222222222222222222222222222222222222222222222222222222222\"\n\
     TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
     TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n\
     # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n";

/// With the word open, a create writes the pair after the app's line and
/// before the size's, and the App key goes nowhere: setup is given no key
/// and no app, no key is pushed or removed, and the machine holds no key
/// file. The app it acts as stays written: the factory still requires it.
#[test]
fn with_the_upstream_word_open_a_create_writes_the_pair_and_no_app_key() {
    let d = Dirs::new();
    let (fake, r) = create_held_to(&d, &beside(&d, named_listener()), Some(upstream_open()));
    r.unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    assert!(env.ends_with(UPSTREAM_BLOCK), "{env}");
    assert!(env.contains(ID_LINES_2_2), "{env}");
    let setup = setup_line(&fake);
    assert!(
        setup.ends_with("--endpoint https://models.example/v1"),
        "{setup}"
    );
    assert!(!setup.contains("--app-"), "{setup}");
    // The one call that names the key removes any an earlier setup left.
    let calls = fake.calls();
    assert!(
        calls
            .iter()
            .filter(|c| c.contains("github-app.pem"))
            .all(|c| c.ends_with(&key_removal())),
        "{calls:#?}"
    );
    let paths = fake.paths();
    assert!(
        !paths.iter().any(|p| p.contains("github-app.pem")),
        "{paths:#?}"
    );
}

/// The install's own gate on the root step: an upgrade install asked to
/// run the step when this very run saw no `tehas update` of the tag exit
/// 0 refuses by name and touches nothing. The upgrade path brings the
/// exit of its own step, a resumed one included, which runs the update
/// again; the gate holds whatever a caller brings instead
/// (tehas-app/tehas-industry#2667).
#[test]
fn the_install_refuses_the_root_step_when_this_run_saw_no_update_exit_0() {
    let d = Dirs::new();
    let s = beside(&d, named_listener());
    let fake = running_factory();
    publish_checked(&fake);
    *fake.words.borrow_mut() = Some(upstream_open());
    // The release of the factory's tag as its run would have fetched and
    // checked it before the bump, in a folder of this test's own: the
    // missing update exit is then the only guard left in front of the
    // step, and no later refusal can stand in for it.
    let (files, _key) = common::signed_release(PAST_THE_KIT);
    let checked = testing::TestDir::new("industry-create-refusal-checked");
    for (name, bytes) in &files {
        std::fs::write(checked.join(name), bytes).unwrap();
    }
    let e = install(
        &fake,
        &s,
        &d.repo,
        &d.secrets,
        "acme-web",
        true,
        // This run saw no `tehas update` of the tag exit 0: the root
        // step of the release is refused by name, not run.
        false,
        INDUSTRY_VERSION,
        // The upgrade asked the road's calls itself before its bump; this
        // law is not on the road, and its install asks them here.
        None,
        // The folder of checked bytes is there: only the missing exit of
        // this run's own update stops the step.
        Some(&checked),
        None,
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(
        e.contains("ran no `tehas update` of acme-web to")
            && e.contains("root runs no step of the release"),
        "the refusal names the missing update: {e}"
    );
    assert!(
        fake.pushed().is_empty(),
        "nothing pushed: {:?}",
        fake.pushed()
    );
    let calls = fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("mktemp") || c.contains("bootstrap.sh")),
        "root made no work directory and ran no step of the release: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("port ")),
        "no machine command ran after the refusal: {calls:#?}"
    );
}

/// With the word open, a create of a factory whose tag is before the
/// vendored kit's keeps the App key path, byte for byte as with the word
/// closed: the release it puts the factory on would stop on the pair, and
/// needs the key.
#[test]
fn with_the_upstream_word_open_a_create_before_the_kit_keeps_the_app_key_path() {
    let d = Dirs::new();
    let mut s = beside(&d, named_listener());
    s.factories.get_mut("acme-web").unwrap().tag = "v2.0.0".to_owned();
    let (closed, r) = create_held_to(&d, &s, Some(closed_words()));
    r.unwrap();
    let (open, r) = create_held_to(&d, &s, Some(upstream_open()));
    r.unwrap();
    let env = Dirs::instance_env_pushed(&open);
    assert!(!env.contains("TEHAS_ADAPTER_UPSTREAM"), "{env}");
    assert_eq!(env, Dirs::instance_env_pushed(&closed));
    assert_eq!(setup_line(&open), setup_line(&closed));
    assert!(
        setup_line(&open).ends_with(
            "--app-id 5452597 --app-key-file /home/tehas/.config/tehas/github-app.pem.setup"
        ),
        "{}",
        setup_line(&open)
    );
}

/// A factory an earlier setup gave the App key, under both its names, at a release past the kit's,
/// with industry's gateway and its named adapter listener: what a create
/// or an upgrade with the word open moves onto the upstream path.
fn on_the_key_path(d: &Dirs) -> (Fake, settings::Settings) {
    let fake = running_factory();
    for name in ["github-app.pem", "adapter-app.pem"] {
        fake.file(&format!("{CONFIG}/{name}"), APP_KEY);
    }
    publish_checked(&fake);
    (fake, beside(d, named_listener()))
}

/// The work directory root's `mktemp` makes for the root step.
const WORK: &str = "/root/tehas-plugins.k3Jd9QpX2a";

/// The releases [`PAST_THE_KIT`] and v2.0.0 on the fake code host, each
/// the three tarball files signed with the fixture key, the installer
/// inside the tarball: the check of the fetch holds before the root step
/// a create runs at the machine's tag takes the tarball to root.
fn publish_checked(fake: &Fake) {
    for tag in [PAST_THE_KIT, "v2.0.0"] {
        publish_signed(fake, tag);
    }
}

/// With the word open, a create that writes the pair removes the App key
/// an earlier setup installed, before `tehas setup` takes the new files,
/// and the machine ends with no key and no copy of one.
#[test]
fn with_the_upstream_word_open_a_machine_moved_from_the_key_path_ends_with_no_key() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    run_create(&fake, &d, &s).unwrap();
    assert!(Dirs::instance_env_pushed(&fake).ends_with(UPSTREAM_BLOCK));
    let files = fake.files_under(CONFIG);
    assert_eq!(keys_on(&fake), [""; 0]);
    assert!(
        !files.iter().any(|(p, _)| p.contains("industry-kept")),
        "{files:#?}"
    );
    let calls = fake.calls();
    let at = |part: &str| {
        calls
            .iter()
            .position(|c| c.contains(part))
            .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
    };
    let rm = at(&key_removal());
    assert!(at(": cp -a --") < rm, "copied aside first: {calls:#?}");
    assert!(rm < at(SETUP), "before setup: {calls:#?}");
}

/// The step that removes the App key on the upstream path.
fn key_removal() -> String {
    format!(": {}", common::key_removal())
}

/// The key files of machine `fake` that stand in `~/.config/tehas`, or below.
fn keys_on(fake: &Fake) -> Vec<String> {
    let key = |p: &String| p.contains("-app.pem") || p.contains("tehas-key");
    let files = fake.files_under(CONFIG).into_iter().map(|(p, _)| p);
    files.filter(key).collect()
}

/// With the word open, a machine that holds a file of the key, whichever one
/// or all of them, ends the create with none, and so does one that has been on
/// the gateway all along and is at its tag. A key elsewhere, which only the
/// factory's own settings can name, is not touched.
#[test]
fn with_the_upstream_word_open_a_machine_holding_any_key_file_ends_with_none() {
    let each = common::KEY_FILES.iter().map(std::slice::from_ref);
    for (files, moved) in each
        .map(|f| (f, false))
        .chain([(&common::KEY_FILES[..], false), (&common::KEY_FILES, true)])
    {
        let d = Dirs::new();
        let fake = running_factory();
        publish_checked(&fake);
        let own = [
            "/home/tehas/keys/app.pem",
            "/home/tehas/.config/tehas/own.pem",
        ];
        for f in files.iter().map(|f| format!("{CONFIG}/{f}")) {
            fake.file(&f, APP_KEY);
        }
        own.iter().for_each(|f| fake.file(f, APP_KEY));
        if moved {
            fake.file(LIVE_ENV, &format!("TEHAS_REPO=acme/web\n{UPSTREAM_BLOCK}"));
            holding_client_files(&fake);
        }
        let s = beside(&d, named_listener());
        *fake.words.borrow_mut() = Some(upstream_open());
        run_create(&fake, &d, &s).unwrap();
        assert!(Dirs::instance_env_pushed(&fake).ends_with(UPSTREAM_BLOCK));
        let left = keys_on(&fake);
        assert!(left.is_empty(), "{files:?}, moved {moved}: {left:#?}");
        let paths = fake.paths();
        for f in own {
            assert!(paths.iter().any(|p| p == f), "{f} is gone: {paths:#?}");
        }
    }
}

/// With the word open, a create whose setup refuses the new files puts the
/// App key back with the rest, byte for byte: the machine keeps the path
/// that works.
#[test]
fn with_the_upstream_word_open_a_failed_apply_gets_its_key_back() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    let before = fake.files_under(CONFIG);
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("previous files are back"), "{e}");
    assert!(
        fake.calls().iter().any(|c| c.ends_with(&key_removal())),
        "the key was removed, then put back"
    );
    assert_eq!(fake.files_under(CONFIG), before);
}

/// A failed apply puts the key, `github-app.pem`, back, and never the copy
/// an earlier setup was given, `github-app.pem.setup`: the install removes
/// that copy and does not keep it, so a stray copy of the key is gone
/// after the apply, whether it succeeds or not.
#[test]
fn a_failed_apply_puts_the_key_back_and_not_the_copy_given_to_setup() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    let setup_copy = format!("{CONFIG}/github-app.pem.setup");
    fake.file(&setup_copy, APP_KEY);
    *fake.words.borrow_mut() = Some(upstream_open());
    let before = fake.files_under(CONFIG);
    assert!(before.iter().any(|(p, _)| *p == setup_copy), "{before:#?}");
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("previous files are back"), "{e}");
    let after = fake.files_under(CONFIG);
    let want: Vec<_> = before
        .into_iter()
        .filter(|(p, _)| *p != setup_copy)
        .collect();
    assert_eq!(after, want);
    let key = format!("{CONFIG}/github-app.pem");
    assert!(after.contains(&(key, APP_KEY.to_owned())), "{after:#?}");
}

/// The key stays where the pair is not written: with the word closed, and
/// with the word open for a factory whose tag is before the kit's.
#[test]
fn without_the_pair_a_create_leaves_the_app_key_in_place() {
    for (words, tag) in [
        (Some(closed_words()), PAST_THE_KIT),
        (Some(upstream_open()), "v2.0.0"),
    ] {
        let d = Dirs::new();
        let (fake, mut s) = on_the_key_path(&d);
        s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
        *fake.words.borrow_mut() = words;
        run_create(&fake, &d, &s).unwrap();
        assert!(
            !Dirs::instance_env_pushed(&fake).contains("TEHAS_ADAPTER_UPSTREAM"),
            "{tag}"
        );
        let files = fake.files_under(CONFIG);
        for name in ["github-app.pem", "adapter-app.pem"] {
            let key = (format!("{CONFIG}/{name}"), APP_KEY.to_owned());
            assert!(files.contains(&key), "{tag}, {name}: {files:#?}");
        }
        assert!(
            !fake.calls().iter().any(|c| c.contains(&key_removal())
                || c.ends_with(&format!(": rm -f -- {CONFIG}/github-app.pem"))),
            "{tag}"
        );
    }
}

/// The release settings of `d`, the factory at [`PAST_THE_KIT`] beside
/// industry's gateway `g`, with its client pair taken back out of the
/// settings: a factory whose `factory.toml` names neither
/// `adapter_client_cert` nor `adapter_client_key`, which did not ask for
/// the adapter upstream and takes the App key path as on 2.0.
fn beside_no_pair(d: &Dirs, g: settings::Gateway) -> settings::Settings {
    let mut s = beside(d, g);
    let f = s.factories.get_mut("acme-web").unwrap();
    f.adapter_client_cert = None;
    f.adapter_client_key = None;
    s
}

/// A create of a factory that names neither part of the client pair at a
/// release at or past the kit's keeps the App key path, with the fixture
/// words and with the vendored kit's own: the pushed `instance.env` holds
/// no upstream line and no login, setup is given the App id and key as
/// when the word is closed, the key is pushed and removed after setup, no
/// client file is pushed, the installer runs its plain call with none of
/// the four options, and the create runs no plugins root step of the
/// release: its installer renders the root's unit itself.
#[test]
fn a_create_of_a_factory_that_names_neither_pair_part_keeps_the_app_key_path() {
    for words in [Some(upstream_open()), None] {
        let d = Dirs::new();
        let (fake, r) = create_held_to(&d, &beside_no_pair(&d, named_listener()), words.clone());
        r.unwrap();
        let env = Dirs::instance_env_pushed(&fake);
        assert!(!env.contains("TEHAS_ADAPTER_UPSTREAM"), "{env}");
        assert!(!env.contains("TEHAS_BOT_LOGIN"), "{env}");
        assert!(env.contains(ID_LINES_2_2), "{env}");
        let setup = setup_line(&fake);
        assert!(
            setup.ends_with(
                "--app-id 5452597 --app-key-file /home/tehas/.config/tehas/github-app.pem.setup"
            ),
            "{setup}"
        );
        let calls = fake.calls();
        assert!(
            calls
                .iter()
                .any(|c| c.starts_with("port put ") && c.contains("github-app.pem.setup")),
            "the key is pushed: {calls:#?}"
        );
        assert!(
            calls
                .iter()
                .any(|c| c.ends_with("rm -f -- /home/tehas/.config/tehas/github-app.pem.setup")),
            "and removed after setup: {calls:#?}"
        );
        assert!(
            client_pushes(&calls).is_empty(),
            "no client file is pushed: {calls:#?}"
        );
        let install = format!("{RELEASE_FOLDER}/install");
        let ran = argv_of(&fake, &install);
        assert_eq!(ran.len(), 1, "{ran:#?}");
        assert!(
            !ran[0].iter().any(|a| a.starts_with("--upstream")),
            "the installer runs its plain call: {:?}",
            ran[0]
        );
        // With the word open the release's plugins part stands its adapter
        // host, given no upstream: the key path reaches the site through
        // that host too. With the word closed there is no root step.
        let plugins = argv_of(&fake, "bootstrap.sh plugins tehas");
        let want = [
            &format!("{WORK}/tehas-{PAST_THE_KIT}/bootstrap.sh"),
            "plugins",
            "tehas",
            "--upstream",
            "direct",
            "--repo",
            "acme/web",
        ]
        .map(str::to_owned)
        .to_vec();
        assert_eq!(plugins, [want], "{calls:#?}");
    }
}

/// The release settings of `d` for a factory off the gateway's path at
/// `tag`, with the word open, and a machine whose user manager runs.
fn off_the_path_at(d: &Dirs, tag: &str) -> (Fake, settings::Settings) {
    let fake = running_factory();
    publish_signed(&fake, tag);
    *fake.words.borrow_mut() = Some(upstream_open());
    manager_at(&fake, "1001");
    let mut s = beside_no_pair(d, named_listener());
    s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
    (fake, s)
}

/// Every call of a factory of the 2.2 line to its site goes through its
/// adapter host, so a create off the gateway's path runs the release's
/// plugins part too: once, after the instance stands, with no upstream and
/// the repository of the host's settings. The user manager is restarted
/// after the part has made the instance's group and before `tehas setup`
/// starts the dispatcher under it.
#[test]
fn a_create_off_the_path_stands_the_adapter_host_of_a_2_2_release() {
    for tag in [
        "v2.2.0-alpha.9",
        "v2.2.0-beta.1",
        "v2.2.0-rc.1",
        "v2.2.0",
        "v2.3.0-alpha.1",
    ] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, tag);
        run_create(&fake, &d, &s).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let want = [
            &format!("{WORK}/tehas-{tag}/bootstrap.sh"),
            "plugins",
            "tehas",
            "--upstream",
            "direct",
            "--repo",
            "acme/web",
        ]
        .map(str::to_owned)
        .to_vec();
        assert_eq!(
            argv_of(&fake, "bootstrap.sh plugins tehas"),
            [want],
            "{tag}"
        );
        let calls = fake.calls();
        let at = |part: &str| call_at(&calls, part);
        let pointer = at(&format!(" acme-web{CONFIG}/instance-dir"));
        let plugins = at("bootstrap.sh plugins tehas");
        let restart = at(&format!("systemctl restart {MANAGER}"));
        let setup = at("/bin/tehas setup");
        assert!(
            pointer < plugins && plugins < restart && restart < setup,
            "{tag}: {calls:#?}"
        );
    }
}

/// A release that reaches its site with its own client keeps the create it
/// had: no plugins part, and no question of the user manager.
#[test]
fn a_create_off_the_path_of_an_older_release_stays_as_it_was() {
    for tag in ["v2.0.1", "v2.1.3", "v2.2.0-alpha.8"] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, tag);
        run_create(&fake, &d, &s).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let calls = fake.calls();
        for part in [
            "bootstrap.sh plugins",
            "/root/tehas-plugins.",
            "systemctl is-active",
            "systemctl show -p MainPID",
            &format!("systemctl restart {MANAGER}"),
        ] {
            assert!(
                !calls.iter().any(|c| c.contains(part)),
                "{tag}: {part} in {calls:#?}"
            );
        }
    }
}

/// A create that is run again over a factory at work: its manager holds the
/// group since the first, so nothing is restarted and its cycles run on.
/// Where the manager lacks the group, only a restart gives it, which would
/// end them: the create stops, names the project and says to drain it. The
/// same goes for a machine that does not say which cycles run.
#[test]
fn a_create_never_restarts_the_manager_under_a_running_cycle() {
    let cycles = &["tehas-cycle@7.service"];
    for tag in ["v2.2.0-beta.1", "v2.2.0"] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, tag);
        manager_at(&fake, "1001 2002");
        fake.answers_with(CYCLES, look(cycles));
        run_create(&fake, &d, &s).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let restart = format!("systemctl restart {MANAGER}");
        let restarts = |f: &Fake| f.calls().iter().any(|c| c.contains(&restart));
        assert!(!restarts(&fake), "{tag}: {:#?}", fake.calls());

        for (answer, says) in [
            (look(cycles), "industry factory drain acme-web"),
            (look(cycles), "#7 (tehas-cycle@7.service)"),
            // A name that is no unit's is shown as a quote.
            (
                look(&["tehas-cycle@ is over\u{1b}[2J; go on.service"]),
                "\"tehas-cycle@ is over",
            ),
            (ran(1, b"", "no bus"), "no bus"),
        ] {
            let d = Dirs::new();
            let (fake, s) = off_the_path_at(&d, tag);
            fake.answers_with(CYCLES, answer);
            let e = run_create(&fake, &d, &s).expect_err(says);
            assert!(e.contains(says), "{tag}: {e}");
            assert!(!e.contains('\u{1b}'), "{tag}: {e:?}");
            assert!(e.contains(" stop acme-web)"), "{tag}: {e}");
            assert!(e.contains("the previous files are back in place"), "{e}");
            assert!(!restarts(&fake), "{tag}: {:#?}", fake.calls());
            let setup = fake.calls().iter().any(|c| c.contains("/bin/tehas setup"));
            assert!(!setup, "{tag}: {:#?}", fake.calls());
        }
    }
}

/// The factory's own answers to the commands industry runs as its user,
/// by their arguments after `tehas`, and each command it was asked. One it
/// was given no answer for fails, as a factory that cannot answer does.
#[derive(Default)]
struct Answers {
    said: Mutex<BTreeMap<String, Output>>,
    asked: Mutex<Vec<String>>,
}

impl Answers {
    fn says(self, args: &str, status: i32, stdout: &str) -> Answers {
        self.said.lock().unwrap().insert(
            args.to_owned(),
            Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                ..Output::default()
            },
        );
        self
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    /// A factory at work and not drained: its status reads, and it holds
    /// no limit.
    fn at_work() -> Answers {
        Answers::default()
            .says("status --json", 0, FACTORY_STATUS)
            .says("limit --json", 0, r#"{"api":1,"state":"none"}"#)
    }

    /// A factory that holds a drain, with the cycles `running` still at
    /// work: tehas exits 3 while one runs.
    fn drained(running: &[u64]) -> Answers {
        let drain = serde_json::json!({
            "api": 1,
            "drained": running.is_empty(),
            "running": running,
            "limit": {"state": "ok", "cycles": 0, "plan": false, "reason": "draining"},
        });
        Answers::default()
            .says("status --json", 0, FACTORY_STATUS)
            .says(
                "limit --json",
                0,
                r#"{"api":1,"state":"ok","cycles":0,"plan":false,"reason":"draining"}"#,
            )
            .says(
                "drain --wait 5 --json",
                if running.is_empty() { 0 } else { 3 },
                &drain.to_string(),
            )
    }

    /// A factory that holds a limit until cleared which is not industry's
    /// drain, cycles 0 all the same: `limit` is its `tehas limit --json`.
    /// Its `tehas drain` would answer, as tehas places a drain over any
    /// limit, so a create that asked it would replace the limit.
    fn held(limit: &str) -> Answers {
        Answers::drained(&[]).says("limit --json", 0, limit)
    }
}

impl provision::Backend for Answers {
    async fn run(&self, _factory: &str, args: &[String]) -> io::Result<Output> {
        let line = args.join(" ");
        self.asked.lock().unwrap().push(line.clone());
        Ok(self
            .said
            .lock()
            .unwrap()
            .get(&line)
            .cloned()
            .unwrap_or(Output {
                status: Some(1),
                stderr: "no answer".to_owned(),
                ..Output::default()
            }))
    }
}

/// A factory's `tehas status --json`: tehas's own sample of a quiet one.
const FACTORY_STATUS: &str = include_str!("../../../../vendor/tehas/api/status.quiet.json");

/// `industry factory create` of acme-web, as the command runs it, with
/// `factory` answering for the factory.
async fn command_create(
    fake: &Fake,
    factory: &Answers,
    d: &Dirs,
    s: &settings::Settings,
) -> Result<(), provision::lifecycle::Stop> {
    let target = provision::lifecycle::Create {
        repo: &d.repo,
        secrets: &d.secrets,
        name: "acme-web",
        industry_version: INDUSTRY_VERSION,
    };
    provision::lifecycle::create_factory(fake, factory, s, target, &mut |_: &str| {}).await
}

/// No 2.1 release runs behind the gateway in the machine industry makes: a
/// create at one that names the client pair, or half of it, is a setting to
/// fix, with the machine, the factory and the code host asked nothing. The
/// same tag without the pair is created as before, and so is a release that
/// runs there; a 2.0 release keeps the App key whatever the pair says
/// (tehas-app/tehas-industry#3264).
#[tokio::test]
async fn a_create_at_a_2_1_release_refuses_the_client_pair_before_anything_is_asked() {
    let create = async |tag: &str, cert: bool, key: bool| {
        let d = Dirs::new();
        let (fake, _) = off_the_path_at(&d, tag);
        let mut s = beside(&d, named_listener());
        let f = s.factories.get_mut("acme-web").unwrap();
        f.tag = tag.to_owned();
        if !cert {
            f.adapter_client_cert = None;
        }
        if !key {
            f.adapter_client_key = None;
        }
        manager_at(&fake, "1001 2002");
        let factory = Answers::drained(&[]);
        let r = command_create(&fake, &factory, &d, &s).await;
        (r, fake.calls(), factory.asked())
    };
    for tag in [
        "v2.1.0-beta.2",
        "v2.1.0-beta.3",
        "v2.1.7",
        "v2.3.0-alpha.1",
        "v2.3.0-alpha.2",
    ] {
        for (cert, key) in [(true, true), (true, false), (false, true)] {
            let (r, calls, asked) = create(tag, cert, key).await;
            let Err(provision::lifecycle::Stop::Settings(e)) = r else {
                panic!("{tag} {cert} {key}: {r:?}");
            };
            for part in [
                "acme-web: ",
                &format!("tehas {tag} cannot run behind the gateway"),
                "If the factory runs behind the gateway: take adapter_client_cert and adapter_client_key out of factories/acme-web/factory.toml, commit that, run the upgrade, and only then take adapter_spki out and commit that. If it does not: take all three out in one commit. The guide says how to see which, under \"Taking a factory off the gateway\".",
                "v2.2.0 or later, but not v2.3.0-alpha.1 or v2.3.0-alpha.2",
            ] {
                assert!(e.contains(part), "{tag}: no {part:?} in {e}");
            }
            assert_eq!(calls, Vec::<String>::new(), "{tag}: nothing is asked");
            assert_eq!(asked, Vec::<String>::new(), "{tag}: nothing is asked");
        }
    }
    for (tag, pair) in [
        ("v2.1.7", false),
        ("v2.2.0-alpha.1", true),
        ("v2.2.0", true),
        ("v2.0.1", true),
    ] {
        let (r, calls, _) = create(tag, pair, pair).await;
        assert!(r.is_ok(), "{tag}: {r:?}");
        assert!(
            calls.iter().any(|c| c.contains("/bin/tehas setup")),
            "{tag}: {calls:#?}"
        );
    }
}

/// A create at a release before 2.1 with a plugin on is refused with nothing
/// of the factory touched or asked, and one with none on goes on (#3372).
#[tokio::test]
async fn a_create_at_a_release_before_plugins_is_refused_with_one_on() {
    for on in ["acme-web", "other"] {
        let d = Dirs::new();
        let (fake, mut s) = off_the_path_at(&d, "v2.0.1");
        let mut open = factory_api::kit_words();
        open.push(factory_api::PLUGIN_FLEET);
        *fake.words.borrow_mut() = Some(open);
        let mut listed = common::loaded_with(&format!(
            "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/notes\"\ncommit = \"{}\"\nceiling = \"\"\ngrants = \"\"\nfactories = [\"acme-web\"]\n",
            "1".repeat(40)
        ))
        .plugins;
        listed[0].factories = vec![on.to_owned()];
        // Whatever another factory's plugin is granted.
        if on == "other" {
            listed[0].grants = Some("skill:greet2".to_owned());
        }
        s.plugins = listed;
        let factory = Answers::drained(&[]);
        let got = command_create(&fake, &factory, &d, &s).await;
        if on == "acme-web" {
            let Err(provision::lifecycle::Stop::Settings(e)) = got else {
                panic!("{got:?}");
            };
            assert!(e.contains("tehas v2.0.1 runs no plugins"), "{e}");
            assert!(e.contains("industry.toml: notes. "), "{e}");
            assert!(factory.asked().is_empty(), "{:?}", factory.asked());
            assert!(fake.pushed().is_empty(), "{:?}", fake.pushed());
        } else {
            assert!(!fake.pushed().is_empty(), "{got:?}");
        }
    }
}

/// A create with a cap that industry doesn't hand on is refused, with nothing
/// of the factory touched or asked (#3380).
#[tokio::test]
async fn a_create_with_a_cap_of_its_own_is_refused() {
    let d = Dirs::new();
    let (fake, s) = off_the_path_at(&d, "v2.3.0-alpha.3");
    let file = s.factories["acme-web"].dir.join("instance.env");
    let env = std::fs::read_to_string(&file).unwrap();
    std::fs::write(file, format!("{env}TEHAS_PLUGIN_COMPONENT_MAX=1048576\n")).unwrap();
    let factory = Answers::drained(&[]);
    let got = command_create(&fake, &factory, &d, &s).await;
    let Err(provision::lifecycle::Stop::Settings(e)) = got else {
        panic!("{got:?}");
    };
    assert!(e.contains("Take the line out"), "{e}");
    assert!(factory.asked().is_empty(), "{:?}", factory.asked());
    assert!(fake.pushed().is_empty(), "{:?}", fake.pushed());
}

/// The question which release the machine has.
const CURRENT: &str = "port exec acme-web: readlink -- /home/tehas/tehas/current";

/// A create at a tag older than the release that the factory runs stops before
/// anything is fetched, pushed or installed, and names the way back (#3396).
/// The factory is asked its own release alone, and may answer nothing.
#[tokio::test]
async fn a_create_never_puts_an_older_release_over_a_newer_one() {
    let link = CURRENT.strip_prefix("port exec acme-web: ").unwrap();
    for runs in ["v2.3.0", "v2.3.0-alpha.3", "v2.2.1"] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, "v2.2.0");
        let to = format!("versions/{runs}\n");
        fake.answers_with(link, ran(0, to.as_bytes(), ""));
        let api = format!(r#"{{"api":1,"tehas":"{runs}","repo":"acme/acme-web","features":[]}}"#);
        let factory = Answers::drained(&[]).says("api --json", 0, &api);
        let got = command_create(&fake, &factory, &d, &s).await;
        let Err(provision::lifecycle::Stop::Settings(e)) = got else {
            panic!("{runs}: {got:?}");
        };
        for part in [
            "acme-web: its settings have the tag v2.2.0",
            &format!("runs tehas {runs}, which is newer"),
            "nothing was changed",
            "To go back, run sudo industry factory upgrade acme-web --tag v2.2.0;",
        ] {
            assert!(e.contains(part), "{part} in {e}");
        }
        assert_eq!(factory.asked(), ["api --json"]);
        assert!(fake.pushed().is_empty(), "{:?}", fake.pushed());
        assert_eq!(read_as_stranger(&fake), 0, "no release was fetched");
        let calls = fake.calls();
        for part in ["port push", "SetNote", "/install --version", "bootstrap.sh"] {
            assert!(
                !calls.iter().any(|c| c.contains(part)),
                "{part}: {calls:#?}"
            );
        }
    }

    // A stopped machine can't be asked before the create starts it. Then
    // nothing is installed either, and it is said that the machine runs.
    let d = Dirs::new();
    let (fake, s) = off_the_path_at(&d, "v2.2.0");
    fake.answers_with(link, ran(0, b"versions/v2.3.0\n", ""));
    fake.port.machine(&target(), Presence::Stopped);
    let got = command_create(&fake, &Answers::drained(&[]), &d, &s).await;
    let Err(provision::lifecycle::Stop::Failed(e)) = got else {
        panic!("{got:?}");
    };
    assert!(
        e.contains("nothing was installed, and the machine, which was stopped, runs now"),
        "{e}"
    );
    assert!(fake.pushed().is_empty(), "{:?}", fake.pushed());
    let calls = fake.calls();
    assert!(
        calls.iter().any(|c| c == "port start acme-web"),
        "{calls:#?}"
    );
    for part in [
        "port push",
        "port SetNote",
        "/install --version",
        "bootstrap.sh",
    ] {
        assert!(
            !calls.iter().any(|c| c.contains(part)),
            "{part}: {calls:#?}"
        );
    }

    // The question fails there: that the machine runs now is said too.
    let d = Dirs::new();
    let (fake, s) = off_the_path_at(&d, "v2.2.0");
    fake.exits(link, 2, "readlink: Input/output error");
    fake.port.machine(&target(), Presence::Stopped);
    let got = command_create(&fake, &Answers::drained(&[]), &d, &s).await;
    let Err(provision::lifecycle::Stop::Failed(e)) = got else {
        panic!("{got:?}");
    };
    for part in ["which was stopped, runs now", "Input/output error"] {
        assert!(e.contains(part), "{part} in {e}");
    }

    // A first create that stopped after the install left no lines to misread,
    // and an upgrade would not run there: another create puts it right.
    let d = Dirs::new();
    let (fake, s) = off_the_path_at(&d, "v2.2.0");
    fake.answers_with(link, ran(0, b"versions/v2.3.0\n", ""));
    fake.exits(&format!("test -e {}", instance_on_machine("tehas")), 1, "");
    command_create(&fake, &Answers::drained(&[]), &d, &s)
        .await
        .unwrap();

    // The same release, an older one, none yet, and a link that names no
    // release, whose words are the factory's own.
    for (exit, runs) in [
        (0, "versions/v2.2.0"),
        (0, "versions/v2.2.0-rc.1"),
        (1, ""),
        (0, "versions/v9 or anything else"),
        (0, "/home/tehas/platform"),
    ] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, "v2.2.0");
        fake.answers_with(link, ran(exit, runs.as_bytes(), ""));
        command_create(&fake, &Answers::drained(&[]), &d, &s)
            .await
            .unwrap_or_else(|e| panic!("{runs}: {e:?}"));
        assert!(!fake.pushed().is_empty(), "{runs}");
    }
}

/// A create at a newer tag that stopped after it moved the machine's link and
/// before its installer: the factory still runs the older release and says so,
/// and a create at that one puts the link right, on a machine that runs and on
/// one that was stopped. A factory that says another release is refused.
#[tokio::test]
async fn a_create_goes_back_from_a_raise_that_never_reached_the_factory() {
    let link = CURRENT.strip_prefix("port exec acme-web: ").unwrap();
    let own = LIMIT_ASKED.replace("limit --json", "api --json");
    let api = |tag: &str| {
        serde_json::json!({"api": 1, "tehas": tag, "repo": "acme/acme-web", "features": []})
            .to_string()
    };
    for (stopped, says, goes) in [
        (false, "v2.2.0", true),
        (true, "v2.2.0", true),
        (false, "v2.3.0", false),
        (true, "v2.3.0", false),
    ] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, "v2.2.0");
        fake.answers_with(link, ran(0, b"versions/v2.3.0\n", ""));
        fake.answers_with(&own, ran(0, api(says).as_bytes(), ""));
        fake.answers_with(LIMIT_ASKED, ran(0, DRAINED, ""));
        if stopped {
            fake.port.machine(&target(), Presence::Stopped);
        }
        let factory = Answers::drained(&[]).says("api --json", 0, &api(says));
        let got = command_create(&fake, &factory, &d, &s).await;
        assert_eq!(got.is_ok(), goes, "{stopped} {says}: {got:?}");
        assert_eq!(!fake.pushed().is_empty(), goes, "{stopped} {says}");
    }
}

/// The restart of the manager the create of a factory at work would make,
/// with no drain: the command stops before it touches the machine, names
/// the project and the unit, and says to drain, create and undrain. A
/// factory that holds a drain while a cycle still runs stops the same way.
/// Nothing is fetched, pushed, installed or restarted
/// (tehas-app/tehas-industry#3147).
#[tokio::test]
async fn a_create_that_will_restart_the_manager_of_a_factory_at_work_stops_before_the_machine() {
    for (factory, says) in [
        (Answers::at_work(), "not drained"),
        (Answers::drained(&[7]), "cycles still run: #7"),
    ] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, "v2.2.0");
        let e = command_create(&fake, &factory, &d, &s).await.unwrap_err();
        let provision::lifecycle::Stop::Failed(e) = e else {
            panic!("{e:?}");
        };
        for part in [
            says,
            MANAGER,
            "acme-web: ",
            "sudo industry factory drain acme-web",
            "sudo industry factory create acme-web",
            "sudo industry factory undrain acme-web",
        ] {
            assert!(e.contains(part), "{part} in {e}");
        }
        assert!(fake.pushed().is_empty(), "{:?}", fake.pushed());
        assert_eq!(read_as_stranger(&fake), 0, "no release was fetched");
        let calls = fake.calls();
        for part in [
            "port push",
            "port resize",
            "port launch",
            "port start",
            "/install --version",
            "bootstrap.sh",
            "systemctl restart",
        ] {
            assert!(
                !calls.iter().any(|c| c.contains(part)),
                "{part} in {calls:#?}"
            );
        }
    }
}

/// A create that will restart the manager holds a factory that says it is
/// drained to what its machine says, on a machine that runs and on one that the
/// create itself started: a cycle that the machine names, and no answer, stop it
/// before anything is installed (AGENTS.md rule 3).
#[tokio::test]
async fn a_create_restarts_no_manager_whose_machine_names_a_cycle() {
    let cycle = &["tehas-cycle@7.service"];
    for off in [false, true] {
        for (units, says) in [
            (look(cycle), "#7 (tehas-cycle@7.service)"),
            (ran(1, b"", "no bus"), "no bus"),
        ] {
            let d = Dirs::new();
            let (fake, s) = off_the_path_at(&d, "v2.2.0");
            if off {
                fake.port.machine(&target(), Presence::Stopped);
            }
            fake.answers_with(LIMIT_ASKED, ran(0, DRAINED, ""));
            fake.answers_with(CYCLES, units);
            let got = command_create(&fake, &Answers::drained(&[]), &d, &s).await;
            let Err(provision::lifecycle::Stop::Failed(e)) = got else {
                panic!("{got:?}");
            };
            let done = if off {
                "nothing was installed"
            } else {
                "nothing was changed"
            };
            for part in [says, done, " stop acme-web)"] {
                assert!(e.contains(part), "{off}: {part} in {e}");
            }
            // It is drained: another drain is no way out.
            for part in ["is not drained", "Drain it first"] {
                assert!(off || !e.contains(part), "{part} in {e}");
            }
            let calls = fake.calls();
            for part in [installer(), format!("systemctl restart {MANAGER}")] {
                assert!(
                    !calls.iter().any(|c| c.contains(&part)),
                    "{part}: {calls:#?}"
                );
            }
        }
    }
}

/// So too a factory that says it never came up, as one does that lost its health
/// file while a cycle runs.
#[tokio::test]
async fn a_create_restarts_no_manager_on_the_word_that_nothing_ever_ran() {
    let words =
        "no health file at /home/tehas/tehas/live/health.json yet: the dispatcher has not run";
    let cycle = &["tehas-cycle@7.service"];
    for (units, goes) in [(&[][..], true), (&cycle[..], false)] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, "v2.2.0");
        fake.answers_with(CYCLES, look(units));
        let factory = Answers::drained(&[]);
        factory.said.lock().unwrap().insert(
            "status --json".to_owned(),
            Output {
                status: Some(3),
                stdout: Vec::new(),
                stderr: words.to_owned(),
                stderr_bytes: words.len(),
            },
        );
        let got = command_create(&fake, &factory, &d, &s).await;
        assert_eq!(got.is_ok(), goes, "{got:?}");
        assert_eq!(!fake.pushed().is_empty(), goes);
        if let Err(e) = got {
            assert!(
                format!("{e:?}").contains("#7 (tehas-cycle@7.service)"),
                "{e:?}"
            );
        }
    }
}

/// The create of a factory that lost its `instance.env` alone goes on, and puts
/// it back: its status reads, and its limit says that it never came up.
#[tokio::test]
async fn a_create_goes_on_where_the_factory_lost_its_settings_alone() {
    let d = Dirs::new();
    let (fake, s) = off_the_path_at(&d, "v2.2.0");
    let words = "/home/tehas/.config/tehas/instance.env: No such file or directory";
    let factory = Answers::drained(&[]);
    factory.said.lock().unwrap().insert(
        "limit --json".to_owned(),
        Output {
            status: Some(78),
            stdout: Vec::new(),
            stderr: words.to_owned(),
            stderr_bytes: words.len(),
        },
    );
    command_create(&fake, &factory, &d, &s).await.unwrap();
    assert!(factory.asked().contains(&"limit --json".to_owned()));
    assert!(!fake.pushed().is_empty());
}

/// A factory of [`Answers`] whose poll runs for the first `polls` questions of
/// `tehas drain`, each of which waits as long as it was asked to.
struct Polls {
    factory: Answers,
    polls: std::sync::atomic::AtomicUsize,
}

impl provision::Backend for Polls {
    async fn run(&self, name: &str, args: &[String]) -> io::Result<Output> {
        use std::sync::atomic::Ordering::Relaxed;
        let out = provision::Backend::run(&self.factory, name, args).await?;
        if args[0] != "drain" {
            return Ok(out);
        }
        let seconds = provision::lifecycle::DRAIN_WAIT;
        tokio::time::sleep(std::time::Duration::from_secs(seconds.into())).await;
        let polls = self.polls.load(Relaxed);
        if polls == 0 {
            return Ok(out);
        }
        self.polls.store(polls - 1, Relaxed);
        let said = String::from_utf8(out.stdout).unwrap();
        Ok(Output {
            status: Some(3),
            stdout: said.replace("true", "false").into_bytes(),
            ..out
        })
    }
}

/// The create of a drained factory whose poll runs waits for its end, and then
/// goes on. Where the poll outlasts the bound, or the create is interrupted, it
/// stops before it touches the machine and says that the factory stays drained.
#[tokio::test(start_paused = true)]
async fn a_create_waits_for_a_poll_of_a_drained_factory() {
    let open = "the factory cannot say yet which cycles run: a poll of it may hold the lock, a \
                cycle may have ended without its record, or the folder of its cycles or its state \
                store cannot be read (tehas drain on the factory names the next step)";
    let poll = format!("{open}; waiting for its answer");
    let end = "nothing was changed, and the factory stays drained: run the same command again";
    for (polls, cut, stops) in [
        (13, false, None),
        (10_000, false, Some(format!("after 10m {open}"))),
        (10_000, true, Some(format!("interrupted: {open}"))),
    ] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, "v2.2.0");
        fake.guest.lock().unwrap().interrupted = cut;
        let factory = Polls {
            factory: Answers::drained(&[]),
            polls: polls.into(),
        };
        let target = provision::lifecycle::Create {
            repo: &d.repo,
            secrets: &d.secrets,
            name: "acme-web",
            industry_version: INDUSTRY_VERSION,
        };
        let mut said = Vec::new();
        let mut say = |l: &str| said.push(l.to_owned());
        let done =
            provision::lifecycle::create_factory(&fake, &factory, &s, target, &mut say).await;
        let told = said.iter().filter(|l| **l == poll).count();
        assert_eq!(told, usize::from(!cut), "{said:#?}");
        let Some(why) = stops else {
            done.unwrap();
            assert!(!fake.pushed().is_empty());
            continue;
        };
        let want = format!("acme-web: {why}; {end}");
        assert_eq!(done, Err(provision::lifecycle::Stop::Failed(want)));
        assert!(fake.pushed().is_empty(), "{:?}", fake.pushed());
    }
}

/// A factory held until cleared by a limit that is not industry's drain, a
/// person's with cycles 0 or one in a state industry does not know, is
/// never drained by the create: `tehas drain` would replace that limit. The
/// create stops before it touches the machine, as `industry factory drain`
/// refuses it, names the limit, and asks nothing that writes to the
/// factory, whether a cycle runs or not.
#[tokio::test]
async fn a_create_never_drains_over_a_limit_that_is_not_industrys_drain() {
    for (limit, says) in [
        (
            r#"{"api":1,"state":"ok","cycles":0,"plan":true,"reason":"maintenance by ops"}"#,
            "maintenance by ops",
        ),
        (
            r#"{"api":1,"state":"ok","cycles":0,"plan":false}"#,
            "no reason",
        ),
        (
            r#"{"api":1,"state":"frozen","cycles":0,"reason":"draining"}"#,
            "does not know",
        ),
    ] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, "v2.2.0");
        let factory = Answers::held(limit);
        let e = command_create(&fake, &factory, &d, &s).await.unwrap_err();
        let provision::lifecycle::Stop::Failed(e) = e else {
            panic!("{e:?}");
        };
        assert_eq!(
            factory.asked(),
            ["status --json", "limit --json"],
            "{says}: the limit is read, and nothing writes to it"
        );
        for part in [says, MANAGER, "acme-web: ", "nothing was changed"] {
            assert!(e.contains(part), "{part} in {e}");
        }
        assert!(fake.pushed().is_empty(), "{says}: {:?}", fake.pushed());
        let calls = fake.calls();
        for part in ["port push", "/install --version", "systemctl restart"] {
            assert!(
                !calls.iter().any(|c| c.contains(part)),
                "{says}: {part} in {calls:#?}"
            );
        }
    }
}

/// A drained factory where no cycle runs is created as before, with the
/// one restart of its manager after the plugins part.
#[tokio::test]
async fn a_drained_factory_is_created_with_the_restart_of_its_manager() {
    let d = Dirs::new();
    let (fake, s) = off_the_path_at(&d, "v2.2.0");
    let factory = Answers::drained(&[]);
    command_create(&fake, &factory, &d, &s).await.unwrap();
    assert_eq!(
        factory.asked(),
        ["status --json", "limit --json", "drain --wait 5 --json"],
        "the drain is read as the stop reads it"
    );
    let calls = fake.calls();
    let at = |part: &str| call_at(&calls, part);
    let plugins = at("bootstrap.sh plugins tehas");
    let restart = at(&format!("systemctl restart {MANAGER}"));
    assert!(plugins < restart, "{calls:#?}");
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.contains(&format!("systemctl restart {MANAGER}")))
            .count(),
        1,
        "{calls:#?}"
    );
}

/// A create that will restart nothing is not stopped, drained or not, and
/// the factory is asked nothing: a manager that holds the group of the
/// factory's own instance already, and one that does not run. Nor is a
/// machine with no instance yet asked about a drain, whatever its manager.
#[tokio::test]
async fn a_create_that_restarts_nothing_or_finds_no_instance_asks_no_drain() {
    for (case, set) in [
        (
            "holds the group",
            (|f: &Fake| manager_at(f, "1001 2002")) as fn(&Fake),
        ),
        ("does not run", |f: &Fake| {
            f.answers_with(
                &format!("systemctl show -p MainPID --value {MANAGER}"),
                ran(0, b"0\n", ""),
            );
        }),
        ("no instance yet", |f: &Fake| {
            f.exits(&format!("test -e {}", instance_on_machine("tehas")), 1, "");
        }),
    ] {
        for factory in [Answers::at_work(), Answers::drained(&[])] {
            let d = Dirs::new();
            let (fake, s) = off_the_path_at(&d, "v2.2.0");
            set(&fake);
            command_create(&fake, &factory, &d, &s)
                .await
                .unwrap_or_else(|e| panic!("{case}: {e:?}"));
            assert!(factory.asked().is_empty(), "{case}: {:?}", factory.asked());
            assert!(
                fake.calls().iter().any(|c| c.contains("/bin/tehas setup")),
                "{case}: the create ran whole"
            );
        }
    }
}

/// A create keeps on its machine that the install of its tag has begun,
/// before the installer runs, and that it is done once it ended. One that
/// stops on the way leaves it begun, so no upgrade at the tag takes the
/// factory for done (tehas-app/tehas-industry#3221).
#[tokio::test]
async fn a_create_keeps_whether_its_install_ended() {
    let record = |f: &Fake| provision::install_read(f, "acme-web").unwrap();
    let tag = || "v2.2.0".to_owned();
    let d = Dirs::new();
    let (fake, s) = off_the_path_at(&d, "v2.2.0");
    command_create(&fake, &Answers::drained(&[]), &d, &s)
        .await
        .unwrap();
    let calls = fake.calls();
    let begun = call_at(&calls, r#"Install, "begun v2.2.0""#);
    assert!(begun < call_at(&calls, &installer()), "{calls:#?}");
    assert!(calls.last().unwrap().contains(r#"Install, "done v2.2.0""#));
    assert_eq!(record(&fake), Some(provision::Install::Done(tag())));

    let (fake, s) = off_the_path_at(&d, "v2.2.0");
    fake.exits("/home/tehas/tehas/current/bin/tehas setup", 1, "it refused");
    command_create(&fake, &Answers::drained(&[]), &d, &s)
        .await
        .unwrap_err();
    assert_eq!(record(&fake), Some(provision::Install::Begun(tag())));
}

/// The factory's `tehas limit --json` on the machine, as its user.
const LIMIT_ASKED: &str =
    "bash -c . /home/tehas/tehas/env.sh; exec /home/tehas/tehas/bin/tehas limit --json";

/// A machine of a factory that an earlier create set up, stopped with
/// `incus stop`, whose factory answers `limit` once it runs.
fn stopped_factory(d: &Dirs, limit: Ran) -> (Fake, settings::Settings) {
    let (fake, s) = off_the_path_at(d, "v2.2.0");
    fake.port.machine(&target(), Presence::Stopped);
    fake.answers_with(LIMIT_ASKED, limit);
    (fake, s)
}

/// The machine is held to its address only where nobody works on it: under
/// industry's drain with no cycle at work. Else its network is not touched and a
/// person is told, and the create goes on in each case.
#[tokio::test]
async fn a_create_touches_the_network_of_no_factory_that_works() {
    let cycle = &["tehas-cycle@12.service"][..];
    let open = br#"{"api":1,"state":"none"}"#;
    for (case, limit, cycles, held) in [
        ("at rest", DRAINED, &[][..], true),
        ("not drained", &open[..], &[], false),
        ("a cycle ends still", DRAINED, cycle, false),
    ] {
        let d = Dirs::new();
        let (fake, s) = stopped_factory(&d, ran(0, limit, ""));
        // Its manager is not started again, so the create asks for no drain.
        manager_at(&fake, "1001 2002");
        fake.answers_with(CYCLES, look(cycles));
        fake.answers_with("hostname -I", ran(0, b"192.0.2.21 198.51.100.1\n", ""));
        let target = provision::lifecycle::Create {
            repo: &d.repo,
            secrets: &d.secrets,
            name: "acme-web",
            industry_version: INDUSTRY_VERSION,
        };
        let (mut said, answers) = (Vec::new(), Answers::default());
        let mut say = |line: &str| said.push(line.to_owned());
        provision::lifecycle::create_factory(&fake, &answers, &s, target, &mut say)
            .await
            .unwrap_or_else(|e| panic!("{case}: {e:?}"));
        let on = provision::address_held(&&fake.port, &self::target()).unwrap();
        assert_eq!(
            on,
            held.then(|| [192, 0, 2, 21].into()),
            "{case}: {said:#?}"
        );
        let told = said.iter().any(|line| {
            line.contains("it is not drained") && line.contains("factory drain acme-web")
        });
        assert_eq!(told, !held, "{case}: {said:#?}");
        let waits = said
            .iter()
            .any(|line| line.contains("undrain acme-web. That can wait: "));
        assert_eq!(waits, !held, "{case}: {said:#?}");
    }
}

/// The factory answers the question of its drain with a next step of its own: it
/// stands in quotes in what the create says of its address.
#[tokio::test]
async fn what_a_factory_says_of_its_drain_is_quoted() {
    let d = Dirs::new();
    let words = "drained. Next: sudo industry read on beta";
    let (fake, s) = stopped_factory(&d, ran(1, b"", words));
    manager_at(&fake, "1001 2002");
    let target = provision::lifecycle::Create {
        repo: &d.repo,
        secrets: &d.secrets,
        name: "acme-web",
        industry_version: INDUSTRY_VERSION,
    };
    let (mut said, answers) = (Vec::new(), Answers::default());
    let mut say = |line: &str| said.push(line.to_owned());
    provision::lifecycle::create_factory(&fake, &answers, &s, target, &mut say)
        .await
        .unwrap();
    let told = said.iter().find(|line| line.contains("read on beta"));
    let told = told.unwrap_or_else(|| panic!("{said:#?}"));
    assert!(told.contains("cannot go over HTTPS"), "{told}");
    assert!(!bounded::outside_quotes(told).contains("beta"), "{told}");
}

/// The limit of a factory that `sudo industry factory drain` drained.
const DRAINED: &[u8] = br#"{"api":1,"state":"ok","cycles":0,"plan":false,"reason":"draining"}"#;

/// A stopped machine cannot say whether its factory is drained, and the
/// factory's timers start with it. The create that will restart the manager
/// asks once it has started the machine, before the installer: a factory
/// that is not drained, whose drain lets cycles start, that a person holds,
/// whose limit industry does not know or that does not answer stops it
/// there, with no cycle ended, and the words say that the machine runs now
/// (tehas-app/tehas-industry#3219).
#[tokio::test]
async fn a_create_on_a_stopped_machine_asks_for_the_drain_once_it_started_it() {
    for (limit, says) in [
        (ran(0, br#"{"api":1,"state":"none"}"#, ""), "holds no drain"),
        (
            ran(
                0,
                br#"{"api":1,"state":"ok","cycles":2,"plan":false,"reason":"draining"}"#,
                "",
            ),
            "lets cycles start",
        ),
        (
            ran(
                0,
                br#"{"api":1,"state":"ok","cycles":0,"plan":true,"reason":"maintenance by ops"}"#,
                "",
            ),
            "maintenance by ops",
        ),
        (
            ran(
                0,
                br#"{"api":1,"state":"frozen","cycles":0,"reason":"draining"}"#,
                "",
            ),
            "does not know",
        ),
        (ran(1, b"", "tehas: limit busy"), "limit busy"),
        (ran(0, b"{", ""), "EOF while parsing"),
    ] {
        let d = Dirs::new();
        let (fake, s) = stopped_factory(&d, limit);
        // The factory cannot be asked over the backend: it does not run.
        let e = command_create(&fake, &Answers::default(), &d, &s)
            .await
            .expect_err(says);
        let provision::lifecycle::Stop::Failed(e) = e else {
            panic!("{e:?}");
        };
        for part in [
            says,
            MANAGER,
            "acme-web: ",
            "it runs now",
            "sudo industry factory drain acme-web",
            "sudo industry factory create acme-web",
            "sudo industry factory undrain acme-web",
        ] {
            assert!(e.contains(part), "{part} in {e}");
        }
        let calls = fake.calls();
        let start = call_at(&calls, "port start acme-web");
        assert!(start < call_at(&calls, LIMIT_ASKED), "{calls:#?}");
        for part in [
            "port push",
            "bootstrap.sh",
            "/install --version",
            "systemctl restart",
        ] {
            assert!(
                !calls.iter().any(|c| c.contains(part)),
                "{says}: {part} in {calls:#?}"
            );
        }
    }
}

/// A stopped machine whose factory holds its drain, as `sudo industry
/// factory stop` leaves it, is created with the restart. One whose manager
/// holds the group already, or that has no instance yet, restarts nothing,
/// and its limit is asked only before its network is touched. One whose program is gone can hold no drain and has
/// run no cycle since the start: the create puts the program back.
#[tokio::test]
async fn a_create_on_a_stopped_machine_goes_on_when_drained_or_with_no_restart() {
    for (case, set, asks) in [
        ("drained", (|_: &Fake| {}) as fn(&Fake), true),
        ("holds the group", |f| manager_at(f, "1001 2002"), true),
        (
            "no instance yet",
            |f| f.exits(&format!("test -e {}", instance_on_machine("tehas")), 1, ""),
            true,
        ),
        (
            "its program is gone",
            |f| f.exits("test -e /home/tehas/tehas/bin/tehas", 1, ""),
            false,
        ),
    ] {
        let d = Dirs::new();
        let (fake, s) = stopped_factory(&d, ran(0, DRAINED, ""));
        set(&fake);
        command_create(&fake, &Answers::default(), &d, &s)
            .await
            .unwrap_or_else(|e| panic!("{case}: {e:?}"));
        let calls = fake.calls();
        let asked = calls.iter().any(|c| c.contains(LIMIT_ASKED));
        assert_eq!(asked, asks, "{case}: {calls:#?}");
        assert!(calls.iter().any(|c| c.contains("/bin/tehas setup")));
    }
}

/// Off the path too, a plugins part that fails puts the pushed files back
/// and never sets up, and a create that stops after the part says what it
/// left on the machine, a failed restart of the user manager included.
#[test]
fn a_create_off_the_path_that_stops_says_what_the_plugins_part_left() {
    let tag = "v2.2.0-beta.1";
    let left = "the plugins part has left the adapter host and the operator installed";
    for (stops, stands) in [
        (format!("{WORK}/tehas-{tag}/bootstrap.sh plugins"), false),
        (format!("systemctl restart {MANAGER}"), true),
        ("/home/tehas/tehas/current/bin/tehas setup".to_owned(), true),
    ] {
        let d = Dirs::new();
        let (fake, s) = off_the_path_at(&d, tag);
        fake.exits(&stops, 1, "it refused");
        let e = run_create(&fake, &d, &s).expect_err(&stops);
        assert!(e.contains("it refused"), "{stops}: {e}");
        assert!(
            e.contains("the previous files are back in place"),
            "{stops}: {e}"
        );
        assert_eq!(e.contains(left), stands, "{stops}: {e}");
        assert_eq!(
            fake.calls().iter().any(|c| c.contains("/bin/tehas setup")),
            stops.ends_with("setup"),
            "{stops}"
        );
    }
}

/// With the word open and no upstream to give, a create stops with why,
/// before anything is asked or pushed, and writes neither line: no
/// gateway, a gateway with no adapter listener, and a listener with no
/// name. It never falls back to the App key path: the factory named its
/// client pair, so it asked for the path.
#[test]
fn with_the_upstream_word_open_and_no_upstream_a_create_stops_before_the_machine() {
    for g in [
        None,
        Some(adapter_gateway(None, None, &[])),
        Some(adapter_gateway(Some("192.0.2.1:8481"), None, &[])),
    ] {
        let d = Dirs::new();
        let mut s = d.release();
        s.gateway = g;
        d.client().give(s.factories.get_mut("acme-web").unwrap());
        let why = settings::view::adapter_upstream(&s, None).unwrap_err();
        let (fake, r) = create_held_to(&d, &s, Some(upstream_open()));
        assert_eq!(r.unwrap_err(), format!("acme-web: {why}"));
        assert_eq!(fake.calls(), Vec::<String>::new(), "nothing asked");
        assert!(fake.pushed().is_empty(), "nothing pushed");
    }
}

/// The vendored kit's own words open the upstream and the login, so a
/// create held to no list of its own writes all five lines beside
/// [`named_listener`], after the app's line and before the size's, asks
/// the login of industry's App, pushes the factory's client certificate
/// and key as root's to root's place for them, and setup is given no key
/// and no app.
#[test]
fn with_the_vendored_kit_s_own_words_a_create_writes_the_five_lines_and_pushes_the_client_files() {
    assert!(factory_api::kit_words().contains(&factory_api::ADAPTER_UPSTREAM));
    assert!(factory_api::kit_words().contains(&ADAPTER_UPSTREAM_LOGIN));
    let d = Dirs::new();
    let (fake, r) = create_held_to(&d, &beside(&d, named_listener()), None);
    r.unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    assert!(env.ends_with(LOGIN_BLOCK), "{env}");
    assert_eq!(
        env.lines()
            .filter(|l| l.starts_with("TEHAS_ADAPTER_UPSTREAM"))
            .count(),
        4,
        "{env}"
    );
    assert!(
        fake.cred_asks().contains(&"app".to_owned()),
        "the login of industry's App was asked: {:?}",
        fake.cred_asks()
    );
    let calls = fake.calls();
    assert_eq!(
        client_pushes(&calls),
        [
            format!("acme-web{CLIENT_CERT} as root:root mode 0644"),
            format!("acme-web{CLIENT_KEY} as root:root mode 0600"),
        ],
        "{calls:#?}"
    );
    let client = d.client();
    let pushed = fake.pushed();
    assert_eq!(
        pushed[&format!("acme-web{CLIENT_CERT}")].as_bytes(),
        client.cert_bytes,
        "the certificate as its file holds it"
    );
    assert_eq!(
        pushed[&format!("acme-web{CLIENT_KEY}")].as_bytes(),
        client.key_bytes,
        "the key as its file holds it"
    );
    let setup = setup_line(&fake);
    assert!(!setup.contains("--app-"), "{setup}");
    // The root step of this create: the release's installer, given the
    // four options of the four lines before the user, byte for byte as
    // the values of the pushed lines, as the upstream_open() laws hold.
    let values = upstream_values(&env);
    let install = format!("{RELEASE_FOLDER}/install");
    let ran = argv_of(&fake, &install);
    assert_eq!(ran.len(), 1, "{ran:#?}");
    let mut want: Vec<String> = [
        "sh",
        install.as_str(),
        "--version",
        PAST_THE_KIT,
        "--from",
        RELEASE_FOLDER,
    ]
    .map(str::to_owned)
    .to_vec();
    want.extend(upstream_options(&values));
    want.push("tehas".to_owned());
    assert_eq!(ran[0], want, "the installer ran with the four options");
}

/// With the vendored kit's own words and no upstream to give, a create
/// stops with why before anything is asked or pushed, and never falls back
/// to the App key path: no gateway, a gateway with no adapter listener,
/// and a listener with no name. The factory named its client pair, so it
/// asked for the path.
#[test]
fn with_the_vendored_kit_s_own_words_and_no_upstream_a_create_stops_before_the_machine() {
    for g in [
        None,
        Some(adapter_gateway(None, None, &[])),
        Some(adapter_gateway(Some("192.0.2.1:8481"), None, &[])),
    ] {
        let d = Dirs::new();
        let mut s = d.release();
        s.gateway = g;
        d.client().give(s.factories.get_mut("acme-web").unwrap());
        let why = settings::view::adapter_upstream(&s, None).unwrap_err();
        let (fake, r) = create_held_to(&d, &s, None);
        assert_eq!(r.unwrap_err(), format!("acme-web: {why}"));
        assert_eq!(fake.calls(), Vec::<String>::new(), "nothing asked");
        assert!(fake.pushed().is_empty(), "nothing pushed");
    }
}

/// The command's create (`industry factory create`) says the same with 78,
/// a setting to fix, before anything is asked: the install's own stop
/// would be a failure, exit 1, after the release's download had begun. The
/// factory named its client pair, so it asked for the path.
#[tokio::test]
async fn with_the_upstream_word_open_and_no_upstream_the_command_s_create_exits_78() {
    let d = Dirs::new();
    let mut s = d.release();
    s.gateway = None;
    d.client().give(s.factories.get_mut("acme-web").unwrap());
    let why = settings::view::adapter_upstream(&s, None).unwrap_err();
    let fake = fresh_release_machine();
    *fake.words.borrow_mut() = Some(upstream_open());
    let factory = Answers::default();
    let r = command_create(&fake, &factory, &d, &s).await;
    assert!(factory.asked().is_empty(), "the factory was asked nothing");
    assert_eq!(
        r,
        Err(provision::lifecycle::Stop::Settings(format!(
            "acme-web: {why}"
        )))
    );
    assert_eq!(fake.calls(), Vec::<String>::new(), "nothing asked");
    assert!(fake.pushed().is_empty(), "nothing pushed");
}

/// The adapter upstream's four names, each with a value a refusal must
/// never show.
const UPSTREAM_LINES: [(&str, &str); 4] = [
    ("TEHAS_ADAPTER_UPSTREAM", "https://hand.example.org:9443"),
    (
        "TEHAS_ADAPTER_UPSTREAM_SPKI",
        "abababababababababababababababababababababababababababababababab",
    ),
    ("TEHAS_ADAPTER_UPSTREAM_CERT", "/home/tehas/hand-cert.pem"),
    (
        "TEHAS_ADAPTER_UPSTREAM_CERT_KEY",
        "/home/tehas/hand-key.pem",
    ),
];

/// What the refusal of a factory's own upstream line says after its name.
const UPSTREAM_REFUSED: &str =
    "is industry's to write for the gateway's adapter listener, never a factory's own; take it out";

/// What the refusal of the factory's own login line says after its name:
/// the login is industry's to write beside the upstream block, when the
/// kit opens the word that loads the line.
const BOT_LOGIN_REFUSED: &str = "is industry's to write beside the upstream block when the kit opens the login word, never a factory's own; take it out";

/// A factory's own instance.env that sets any of the adapter upstream's
/// names stops a create before anything is asked or pushed, naming the
/// line and never its value, with the word closed or open.
#[test]
fn a_create_refuses_a_hand_written_upstream_line_by_name() {
    for (name, value) in UPSTREAM_LINES {
        for words in [Some(closed_words()), Some(upstream_open())] {
            let d = Dirs::new();
            let env = d.repo.join("factories/acme-web/instance.env");
            std::fs::write(&env, format!("{ENV}{name}={value}\n")).unwrap();
            let (fake, r) = create_held_to(&d, &beside(&d, named_listener()), words);
            assert_eq!(
                r.unwrap_err(),
                format!("{}: {name} {UPSTREAM_REFUSED}", env.display())
            );
            assert_eq!(fake.calls(), Vec::<String>::new(), "nothing asked");
            assert!(fake.pushed().is_empty(), "nothing pushed");
        }
    }
}

/// A factory's own instance.env that sets the login line, the fifth of
/// the adapter upstream's block and industry's to write, stops a create
/// before anything is asked or pushed, naming the line and never its
/// value, with the words closed; the login's word of the kit opens no
/// line any more, the read of the App fact behind it being cut.
#[test]
fn a_create_refuses_a_hand_written_bot_login_line_by_name() {
    let d = Dirs::new();
    let env = d.repo.join("factories/acme-web/instance.env");
    std::fs::write(&env, format!("{ENV}TEHAS_BOT_LOGIN=hand[bot]\n")).unwrap();
    let (fake, r) = create_held_to(&d, &beside(&d, named_listener()), Some(closed_words()));
    assert_eq!(
        r.unwrap_err(),
        format!("{}: TEHAS_BOT_LOGIN {BOT_LOGIN_REFUSED}", env.display())
    );
    assert_eq!(fake.calls(), Vec::<String>::new(), "nothing asked");
    assert!(fake.pushed().is_empty(), "nothing pushed");
}

// --- The adapter upstream's client certificate and key (#2634) --------------

/// Where a factory's client certificate and key go on its machine: root's,
/// in a directory of root's alone.
const CLIENT_DIR: &str = "/etc/tehas/upstream/tehas";
const CLIENT_CERT: &str = "/etc/tehas/upstream/tehas/client.pem";
const CLIENT_KEY: &str = "/etc/tehas/upstream/tehas/client.key";

/// The root step that makes the client's directory, root's and mode 0700.
const CLIENT_DIR_MADE: &str =
    "port exec acme-web: install -d -m 700 -o root -g root /etc/tehas/upstream/tehas";

/// The root step before it that leaves the directory's parents root's and
/// written by root alone: each is made 0755 when it is not there, and one
/// that is there and is not a directory of root's that only root can
/// write stops the step, with nothing of it changed.
pub(crate) const PARENTS_SH: &str = "for d in \"$@\"; do \
    if [ ! -e \"$d\" ] && [ ! -L \"$d\" ]; then \
    install -d -m 755 -o root -g root -- \"$d\" || exit 1; fi; \
    [ -n \"$(find \"$d\" -maxdepth 0 -type d -user 0 ! -perm /022)\" ] || \
    { echo \"$d is not a directory of root's that only root can write\" >&2; exit 1; }; \
    done";

/// The check of a fresh directory of root's, `$1`, and of each of its
/// parents after it: the directory is root's with mode 0700, each parent
/// root's and written by root alone. Nothing is changed. The same rule
/// guards the root step's work directory and the installer's release
/// directory.
pub(crate) const WORK_SH: &str = "w=$1; shift; \
    [ -n \"$(find \"$w\" -maxdepth 0 -type d -user 0 -group 0 -perm 700)\" ] || \
    { echo \"$w is not a directory of root's alone\" >&2; exit 1; }; \
    for d in \"$@\"; do \
    [ -n \"$(find \"$d\" -maxdepth 0 -type d -user 0 ! -perm /022)\" ] || \
    { echo \"$d is not a directory of root's that only root can write\" >&2; exit 1; }; \
    done";

/// The check of the installer's staging directory, `$1`, and of each of
/// its parents: root's at mode EXACTLY 0755, the parents root's and
/// written by root alone. The mode is the factory's login user's share of
/// it, whose part of the release's bootstrap runs from the tree staged
/// inside (tehas-app/tehas-industry#2796).
pub(crate) const STAGE_SH: &str = "w=$1; shift; \
    [ -n \"$(find \"$w\" -maxdepth 0 -type d -user 0 -group 0 -perm 755)\" ] || \
    { echo \"$w is not a directory of root's open to the machine\" >&2; exit 1; }; \
    for d in \"$@\"; do \
    [ -n \"$(find \"$d\" -maxdepth 0 -type d -user 0 ! -perm /022)\" ] || \
    { echo \"$d is not a directory of root's that only root can write\" >&2; exit 1; }; \
    done";

/// The parents step's arguments, as the machine gets them.
fn parents_argv() -> Vec<String> {
    [
        "sh",
        "-c",
        PARENTS_SH,
        "sh",
        "/etc/tehas",
        "/etc/tehas/upstream",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Where in `calls` the first call holding `part` is.
fn call_at(calls: &[String], part: &str) -> usize {
    calls
        .iter()
        .position(|c| c.contains(part))
        .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
}

/// The line that runs the release's installer.
fn installer() -> String {
    format!("port exec acme-web: sh {RELEASE_FOLDER}/install ")
}

/// The calls that push the client's files: by root, as root's, the
/// certificate 0644 and the key 0600, each from a file of the run's own.
fn client_pushes(calls: &[String]) -> Vec<String> {
    calls
        .iter()
        .filter(|c| c.starts_with("port pu") && c.contains(" acme-web/etc/tehas/upstream/"))
        .map(|c| {
            // The host side of a push is the run's scratch directory.
            let to = c.strip_prefix("port put ");
            to.unwrap_or_else(|| c["port push ".len()..].split_once(' ').unwrap().1)
                .to_owned()
        })
        .collect()
}

/// With the word open, a create pushes the factory's client certificate
/// and key as root's, to root's directory for them, made 0700 first: the
/// certificate 0644 and the key 0600, the bytes as read from the files
/// `adapter_client_cert` and `adapter_client_key` name, never through the
/// factory's home. Both go after the instance and before setup.
#[test]
fn with_the_upstream_word_open_a_create_pushes_the_client_files_as_root() {
    let d = Dirs::new();
    let (fake, r) = create_held_to(&d, &beside(&d, named_listener()), Some(upstream_open()));
    r.unwrap();
    let calls = fake.calls();
    assert_eq!(
        client_pushes(&calls),
        [
            format!("acme-web{CLIENT_CERT} as root:root mode 0644"),
            format!("acme-web{CLIENT_KEY} as root:root mode 0600"),
        ],
        "{calls:#?}"
    );
    let client = d.client();
    let pushed = fake.pushed();
    assert_eq!(
        pushed[&format!("acme-web{CLIENT_CERT}")].as_bytes(),
        client.cert_bytes
    );
    assert_eq!(
        pushed[&format!("acme-web{CLIENT_KEY}")].as_bytes(),
        client.key_bytes
    );
    let at = |part: &str| {
        calls
            .iter()
            .position(|c| c.contains(part))
            .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
    };
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.as_str() == CLIENT_DIR_MADE)
            .count(),
        1,
        "{calls:#?}"
    );
    let push = |to: &str| at(&format!(" acme-web{to} as root:root"));
    assert!(at(CLIENT_DIR_MADE) < push(CLIENT_CERT), "{calls:#?}");
    assert!(push(CLIENT_CERT) < push(CLIENT_KEY), "{calls:#?}");
    assert!(push(CLIENT_KEY) < at(SETUP), "{calls:#?}");
    // Nothing of the client goes through the factory's home.
    assert!(
        !pushed
            .keys()
            .any(|p| p.contains("/home/") && p.contains("client")),
        "{pushed:#?}"
    );
    let files = fake.files_under(CLIENT_DIR);
    assert_eq!(files.len(), 2, "{files:#?}");
    assert!(fake.files_under("/etc/tehas/upstream-kept").is_empty());
}

/// With the word closed, and with the word open for a release before the
/// kit's (the closed reading on the fixture: the vendored kit's words with
/// the word taken out, as they stood before the tag its PIN names), a
/// create touches nothing under `/etc/tehas`.
#[test]
fn off_the_upstream_path_a_create_pushes_no_client_file() {
    for (closed, words, tag) in [
        (true, closed_words(), PAST_THE_KIT),
        (false, upstream_open(), "v2.0.0"),
    ] {
        let d = Dirs::new();
        let mut s = beside(&d, named_listener());
        s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
        let (fake, r) = create_held_to(&d, &s, Some(words.clone()));
        r.unwrap();
        let calls = fake.calls();
        if closed {
            assert!(
                !calls.iter().any(|c| c.contains("/etc/tehas")),
                "{tag}: {calls:#?}"
            );
        }
        assert!(client_pushes(&calls).is_empty(), "{tag}: {calls:#?}");
        assert!(
            !Dirs::instance_env_pushed(&fake).contains("TEHAS_ADAPTER_UPSTREAM"),
            "{tag}"
        );
    }
}

/// The client key reaches the factory in one form only, the put to root's
/// place for it: its bytes, its base64, a line of it and its label are in no
/// call's arguments, no other run's input, no step's label, no other file and
/// no instance.env, and a refusal names its path alone.
#[test]
fn the_client_key_is_in_no_argument_label_input_or_other_file() {
    let d = Dirs::new();
    let fake = running_factory();
    publish_checked(&fake);
    *fake.words.borrow_mut() = Some(upstream_open());
    let s = beside(&d, named_listener());
    let said = run_create(&fake, &d, &s).unwrap();
    let client = d.client();
    let key = String::from_utf8(client.key_bytes.clone()).unwrap();
    let lines: Vec<&str> = key
        .lines()
        .filter(|l| !l.starts_with("-----") && !l.is_empty())
        .collect();
    let label = ["PRIVATE", "KEY"].join(" ");
    let body: String = lines.concat();
    let leaks = |text: &str| {
        text.contains(key.trim())
            || text.contains(&label)
            || text.contains(&b64(&key))
            || text.contains(&body)
            || lines.iter().any(|l| text.contains(l))
    };
    for c in fake.calls() {
        assert!(!leaks(&c), "{c}");
    }
    for l in &said {
        assert!(!leaks(l), "{l}");
    }
    for (_, input) in fake.guest.lock().unwrap().inputs.iter() {
        assert!(!leaks(&String::from_utf8_lossy(input)), "an input holds it");
    }
    for (to, text) in fake.pushed() {
        if to != format!("acme-web{CLIENT_KEY}") {
            assert!(!leaks(&text), "{to} holds the client key");
        }
    }
    let env = Dirs::instance_env_pushed(&fake);
    assert!(env.contains(&format!(
        "TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"{CLIENT_KEY}\"\n"
    )));
    assert!(!leaks(&env));
    // A key file the settings refuse stops the create naming its path.
    let d = Dirs::new();
    let mut s = beside(&d, named_listener());
    let refused = d._root.join("client/client.key");
    std::fs::set_permissions(&refused, std::fs::Permissions::from_mode(0o644)).unwrap();
    s.factories.get_mut("acme-web").unwrap().adapter_client_key = Some(refused.clone());
    let (fake, r) = create_held_to(&d, &s, Some(upstream_open()));
    let e = r.unwrap_err();
    assert!(e.contains(&refused.display().to_string()), "{e}");
    assert!(!leaks(&e), "{e}");
    assert!(fake.pushed().is_empty(), "nothing pushed");
}

/// A machine that holds a client's files from an earlier create.
fn holding_client_files(fake: &Fake) {
    fake.file(CLIENT_CERT, "the certificate that works\n");
    fake.file(CLIENT_KEY, "the key that works\n");
}

/// With the word open, a create whose setup refuses the new files puts
/// the client's previous files back as they were, with the rest: the kept
/// copies are root's, and gone after. A create that succeeds drops them.
#[test]
fn with_the_upstream_word_open_a_failed_apply_gets_its_client_files_back() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    holding_client_files(&fake);
    *fake.words.borrow_mut() = Some(upstream_open());
    let before = fake.files_under(CLIENT_DIR);
    assert_eq!(before.len(), 2);
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("previous files are back"), "{e}");
    assert_eq!(fake.files_under(CLIENT_DIR), before);
    assert!(fake.files_under("/etc/tehas/upstream-kept").is_empty());
    let calls = fake.calls();
    let at = |part: &str| {
        calls
            .iter()
            .position(|c| c.contains(part))
            .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
    };
    let kept = at("cp -a -- /etc/tehas/upstream/tehas /etc/tehas/upstream-kept/");
    assert!(kept < at(CLIENT_KEY), "{calls:#?}");
    let back = at("back /etc/tehas/upstream-kept /etc/tehas/upstream tehas");
    assert!(at(SETUP) < back, "{calls:#?}");
    // Run again, it succeeds: the new files stay and the copies go.
    let d2 = Dirs::new();
    let (fake, s) = on_the_key_path(&d2);
    holding_client_files(&fake);
    *fake.words.borrow_mut() = Some(upstream_open());
    run_create(&fake, &d2, &s).unwrap();
    let client = d2.client();
    let now = fake.files_under(CLIENT_DIR);
    assert_eq!(
        now,
        [
            (
                CLIENT_KEY.to_owned(),
                String::from_utf8(client.key_bytes).unwrap()
            ),
            (
                CLIENT_CERT.to_owned(),
                String::from_utf8(client.cert_bytes).unwrap()
            ),
        ]
    );
    assert!(fake.files_under("/etc/tehas/upstream-kept").is_empty());
}

/// The upgrade's twin of
/// [`with_the_upstream_word_open_a_failed_apply_gets_its_client_files_back`]:
/// an on the road upgrade whose setup refuses the new files gets its
/// previous client files back, as root's, with the rest. The App key the
/// run took away goes with them, and the words say the previous files
/// are back.
#[test]
fn an_upgrade_whose_apply_fails_gives_the_client_files_and_the_key_back() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    holding_client_files(&fake);
    *fake.words.borrow_mut() = Some(upstream_open());
    let before = fake.files_under(CLIENT_DIR);
    assert_eq!(before.len(), 2);
    fake.exits(SETUP, 78, REFUSED);
    // The release of the factory's tag as the upgrade would have fetched
    // and checked it before its bump, in a folder of this test's own.
    let (files, _key) = common::signed_release(PAST_THE_KIT);
    let checked = testing::TestDir::new("industry-upgrade-apply-refused");
    for (name, bytes) in &files {
        std::fs::write(checked.join(name), bytes).unwrap();
    }
    let e = install(
        &fake,
        &s,
        &d.repo,
        &d.secrets,
        "acme-web",
        true,
        // This run saw its own `tehas update` of the tag exit 0: the
        // install works from the checked release, and setup refuses.
        true,
        INDUSTRY_VERSION,
        // The upgrade asked the road's calls itself before its bump, and
        // the gate found no push owed the fifth line.
        Some(None),
        Some(&checked),
        None,
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(e.contains("previous files are back"), "{e}");
    assert_eq!(
        fake.files_under(CLIENT_DIR),
        before,
        "the client's files are as they were"
    );
    assert!(
        fake.files_under(CONFIG)
            .iter()
            .filter(|(p, t)| p.ends_with("-app.pem") && t == APP_KEY)
            .count()
            == 2,
        "the App key the run removed is back with the rest: {:#?}",
        fake.files_under(CONFIG)
    );
    assert!(
        fake.files_under("/etc/tehas/upstream-kept").is_empty(),
        "the root's copies go after"
    );
    let calls = fake.calls();
    let at = |part: &str| {
        calls
            .iter()
            .position(|c| c.contains(part))
            .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
    };
    let kept = at("cp -a -- /etc/tehas/upstream/tehas /etc/tehas/upstream-kept/");
    assert!(
        kept < at(&format!(" acme-web{CLIENT_KEY} as root:root")),
        "{calls:#?}"
    );
    let back = at("back /etc/tehas/upstream-kept /etc/tehas/upstream tehas");
    assert!(
        at(SETUP) < back,
        "the previous files go back after the refusal: {calls:#?}"
    );
}

/// From a release, the client's files are in place before the release's
/// installer runs, which refuses a credential file that is not there
/// (tehas-app/tehas-factory#4677, part E): the parents step, root's
/// directory, the copy of the previous files, then the certificate and the
/// key, all before the installer, and each once.
#[test]
fn from_a_release_the_client_files_are_in_place_before_the_installer() {
    let d = Dirs::new();
    let (fake, r) = create_held_to(&d, &beside(&d, named_listener()), Some(upstream_open()));
    r.unwrap();
    let calls = fake.calls();
    let at = |part: &str| call_at(&calls, part);
    let parents = at(" sh -c for d in ");
    let dir = at(CLIENT_DIR_MADE);
    let kept = at("cp -a -- /etc/tehas/upstream/tehas /etc/tehas/upstream-kept/");
    let cert = at(&format!(" acme-web{CLIENT_CERT} as root:root"));
    let key = at(&format!(" acme-web{CLIENT_KEY} as root:root"));
    let install = at(&installer());
    assert!(
        parents < dir && dir < kept && kept < cert && cert < key && key < install,
        "{calls:#?}"
    );
    for once in [
        " sh -c for d in ",
        CLIENT_DIR_MADE,
        "cp -a -- /etc/tehas/upstream/tehas",
    ] {
        assert_eq!(
            calls.iter().filter(|c| c.contains(once)).count(),
            1,
            "{once}: {calls:#?}"
        );
    }
    assert_eq!(argv_of(&fake, " -c for d in "), [parents_argv()]);
    assert!(fake.files_under("/etc/tehas/upstream-kept").is_empty());
}

/// From a checkout the order is as it was: root's directory in the prepare
/// steps, the files after the instance's, and all of it before
/// `bootstrap.sh root`.
#[test]
fn from_a_checkout_the_client_files_are_in_place_before_bootstrap_root() {
    let d = Dirs::new();
    let fake = checkout_create(&d, Some(upstream_open()));
    let calls = fake.calls();
    let at = |part: &str| call_at(&calls, part);
    let parents = at(" sh -c for d in ");
    let dir = at(CLIENT_DIR_MADE);
    let kept = at("cp -a -- /etc/tehas/upstream/tehas /etc/tehas/upstream-kept/");
    let env = at("instance/instance.env");
    let cert = at(&format!(" acme-web{CLIENT_CERT} as root:root"));
    let key = at(&format!(" acme-web{CLIENT_KEY} as root:root"));
    let root = at("./bootstrap.sh root");
    assert!(
        parents < dir && dir < kept && kept < env && env < cert && cert < key && key < root,
        "{calls:#?}"
    );
    assert_eq!(argv_of(&fake, " -c for d in "), [parents_argv()]);
}

/// A factory on the key path whose machine is not at its tag: the create
/// downloads the release and runs its installer.
fn on_the_key_path_to_install(d: &Dirs, holding: bool) -> (Fake, settings::Settings) {
    let (fake, s) = on_the_key_path(d);
    if holding {
        holding_client_files(&fake);
    }
    fake.exits("sh -c test", 1, "");
    *fake.words.borrow_mut() = Some(upstream_open());
    (fake, s)
}

/// An installer that fails after the client's files were pushed puts the
/// previous ones back, or removes the new ones when there were none, as a
/// failed apply does; the copy is gone after, and nothing of the factory's
/// own files was touched.
#[test]
fn a_failed_installer_puts_the_previous_client_files_back() {
    for holding in [true, false] {
        let d = Dirs::new();
        let (fake, s) = on_the_key_path_to_install(&d, holding);
        let before = fake.files_under(CLIENT_DIR);
        assert_eq!(before.len(), if holding { 2 } else { 0 });
        let config = fake.files_under(CONFIG);
        fake.exits(
            &format!("sh {RELEASE_FOLDER}/install"),
            1,
            "the installer refused",
        );
        let e = run_create(&fake, &d, &s).unwrap_err();
        assert!(e.contains("the client's files are as they were"), "{e}");
        let calls = fake.calls();
        let at = |part: &str| call_at(&calls, part);
        assert!(
            at(&format!(" acme-web{CLIENT_KEY} as root:root")) < at(&installer()),
            "{calls:#?}"
        );
        assert!(
            at(&installer()) < at("back /etc/tehas/upstream-kept /etc/tehas/upstream tehas"),
            "{calls:#?}"
        );
        assert_eq!(fake.files_under(CLIENT_DIR), before, "{holding}");
        assert!(fake.files_under("/etc/tehas/upstream-kept").is_empty());
        assert_eq!(fake.files_under(CONFIG), config, "{holding}");
        assert!(!calls.iter().any(|c| c.contains(SETUP)), "{calls:#?}");
    }
}

/// The parents step run by a shell on a directory that is not root's
/// stops, names it, and leaves it as it was: industry changes the owner
/// and mode of nothing it did not make.
#[test]
fn the_parents_step_stops_at_a_directory_that_is_not_root_s_and_changes_nothing() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let d = Dirs::new();
    let not_roots = d._root.join("tehas");
    std::fs::create_dir(&not_roots).unwrap();
    std::fs::set_permissions(&not_roots, std::fs::Permissions::from_mode(0o775)).unwrap();
    // The tests are not run as root, so a directory they make is not root's.
    assert_ne!(std::fs::metadata(&not_roots).unwrap().uid(), 0);
    let argv = parents_argv();
    let out = std::process::Command::new(&argv[0])
        .args(&argv[1..4])
        .arg(&not_roots)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!(
            "{} is not a directory of root's that only root can write\n",
            not_roots.display()
        )
    );
    let mode = std::fs::metadata(&not_roots).unwrap().permissions().mode();
    assert_eq!(mode & 0o7777, 0o775);
}

// --- The upstream's options to bootstrap and the installer (#2634) ----------

/// The arguments of each run on the machine whose command line holds
/// `part`, in the order they ran: each argument as the machine got it.
fn argv_of(fake: &Fake, part: &str) -> Vec<Vec<String>> {
    fake.port
        .calls()
        .iter()
        .filter_map(|c| match c {
            Call::Exec(_, run, _) if command_line(run).contains(part) => Some(
                std::iter::once(run.cmd.program().to_owned())
                    .chain(run.cmd.args().iter().cloned())
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

/// The values of the four upstream lines of the pushed `instance.env`, in
/// their order, as the shell reads each double quoted value.
fn upstream_values(env: &str) -> Vec<String> {
    [
        "TEHAS_ADAPTER_UPSTREAM",
        "TEHAS_ADAPTER_UPSTREAM_SPKI",
        "TEHAS_ADAPTER_UPSTREAM_CERT",
        "TEHAS_ADAPTER_UPSTREAM_CERT_KEY",
    ]
    .iter()
    .map(|name| {
        let line = env
            .lines()
            .find(|l| l.starts_with(&format!("{name}=\"")))
            .unwrap_or_else(|| panic!("{name} not in {env}"));
        line[name.len() + 2..line.len() - 1].to_owned()
    })
    .collect()
}

/// The options the factory's units are given the upstream by, each value
/// one argument, from the four values.
fn upstream_options(values: &[String]) -> Vec<String> {
    let names = [
        "--upstream",
        "--upstream-spki",
        "--upstream-cert",
        "--upstream-cert-key",
    ];
    names
        .iter()
        .zip(values)
        .flat_map(|(n, v)| [(*n).to_owned(), v.clone()])
        .collect()
}

/// The pins of [`named_listener`] as one value.
fn both_pins() -> String {
    format!("{} {}", "11".repeat(32), "22".repeat(32))
}

/// With the word open, a create from a release gives the release's
/// installer the upstream, its pins (one argument) and the paths of the
/// client's certificate and key, before the user, each value byte for byte
/// the value of its line in the pushed instance.env; `bootstrap.sh user`
/// gets none of them.
#[test]
fn with_the_upstream_word_open_the_installer_is_given_the_four_values() {
    let d = Dirs::new();
    let (fake, r) = create_held_to(&d, &beside(&d, named_listener()), Some(upstream_open()));
    r.unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    let values = upstream_values(&env);
    assert_eq!(
        values,
        [
            "https://gw.example.org:8481".to_owned(),
            both_pins(),
            CLIENT_CERT.to_owned(),
            CLIENT_KEY.to_owned(),
        ]
    );
    let install = format!("{RELEASE_FOLDER}/install");
    let ran = argv_of(&fake, &install);
    assert_eq!(ran.len(), 1, "{ran:#?}");
    let mut want: Vec<String> = [
        "sh",
        install.as_str(),
        "--version",
        PAST_THE_KIT,
        "--from",
        RELEASE_FOLDER,
    ]
    .map(str::to_owned)
    .to_vec();
    want.extend(upstream_options(&values));
    want.push("tehas".to_owned());
    assert_eq!(ran[0], want);
    for user in argv_of(&fake, "./bootstrap.sh") {
        assert!(
            !user.iter().any(|a| a.starts_with("--upstream")),
            "{user:?}"
        );
    }
}

/// With the word closed (the fixture: the vendored kit's words with the
/// word taken out, as they stood before the tag its PIN names), and with
/// the word open for a release before the kit's, the installer's arguments
/// are today's, byte for byte.
#[test]
fn off_the_upstream_path_the_installer_is_given_no_option() {
    for (words, tag) in [(closed_words(), PAST_THE_KIT), (upstream_open(), "v2.0.0")] {
        let d = Dirs::new();
        let mut s = beside(&d, named_listener());
        s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
        let (fake, r) = create_held_to(&d, &s, Some(words));
        r.unwrap();
        let install = format!("{RELEASE_FOLDER}/install");
        assert_eq!(
            argv_of(&fake, &install),
            [[
                "sh",
                install.as_str(),
                "--version",
                tag,
                "--from",
                RELEASE_FOLDER,
                "tehas"
            ]
            .map(str::to_owned)
            .to_vec()],
            "{tag}"
        );
    }
}

/// A create from a checkout, the push held to `words`, of a factory at
/// [`PAST_THE_KIT`] beside a named listener, with its client files.
fn checkout_create(d: &Dirs, words: Option<Vec<&'static str>>) -> Fake {
    let fake = fresh_machine();
    *fake.words.borrow_mut() = words;
    let mut s = d.settings();
    s.gateway = Some(named_listener());
    let f = s.factories.get_mut("acme-web").unwrap();
    f.tag = PAST_THE_KIT.to_owned();
    d.client().give(f);
    run_create(&fake, d, &s).unwrap();
    fake
}

/// With the word open, a create from a checkout gives `bootstrap.sh root`
/// the same four options after the user, each value byte for byte its
/// line's in the pushed instance.env; `bootstrap.sh user` and `check` get
/// none.
#[test]
fn with_the_upstream_word_open_bootstrap_root_is_given_the_four_values() {
    let d = Dirs::new();
    let fake = checkout_create(&d, Some(upstream_open()));
    let values = upstream_values(&Dirs::instance_env_pushed(&fake));
    let mut want: Vec<String> = ["./bootstrap.sh", "root", "tehas"]
        .map(str::to_owned)
        .to_vec();
    want.extend(upstream_options(&values));
    assert_eq!(argv_of(&fake, "./bootstrap.sh root"), [want]);
    assert_eq!(
        argv_of(&fake, "./bootstrap.sh user"),
        [["./bootstrap.sh", "user"].map(str::to_owned).to_vec()]
    );
    assert_eq!(
        argv_of(&fake, "./bootstrap.sh check"),
        [["./bootstrap.sh", "check"].map(str::to_owned).to_vec()]
    );
}

/// With the word closed (the fixture: the vendored kit's words with the
/// word taken out, as they stood before the tag its PIN names),
/// `bootstrap.sh root` is given the user alone, as today.
#[test]
fn with_the_upstream_word_closed_bootstrap_root_is_given_the_user_alone() {
    let d = Dirs::new();
    let fake = checkout_create(&d, Some(closed_words()));
    assert_eq!(
        argv_of(&fake, "./bootstrap.sh root"),
        [["./bootstrap.sh", "root", "tehas"]
            .map(str::to_owned)
            .to_vec()]
    );
}

// --- Leaving the upstream path (#2634) --------------------------------------

/// The root step that removes the client's files off the path.
const CLIENT_REMOVAL: &str = "port exec acme-web: rm -f -- /etc/tehas/upstream/tehas/client.pem /etc/tehas/upstream/tehas/client.key /etc/tehas/upstream/tehas/.client.key.new";

/// With the word open, a create of a factory at a release before the
/// kit's, which does not take the upstream, removes the client files an
/// earlier create on the path left, as root, and pushes none: the machine
/// ends with neither. On a machine that holds none, the same step removes
/// nothing; the create pushes nothing of the client either way.
#[test]
fn off_the_path_with_the_word_open_a_create_removes_the_client_files() {
    for holding in [true, false] {
        let d = Dirs::new();
        let (fake, mut s) = on_the_key_path(&d);
        if holding {
            holding_client_files(&fake);
        }
        s.factories.get_mut("acme-web").unwrap().tag = "v2.0.0".to_owned();
        *fake.words.borrow_mut() = Some(upstream_open());
        run_create(&fake, &d, &s).unwrap();
        let calls = fake.calls();
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.as_str() == CLIENT_REMOVAL)
                .count(),
            1,
            "{holding}: {calls:#?}"
        );
        assert!(client_pushes(&calls).is_empty(), "{calls:#?}");
        assert!(fake.files_under(CLIENT_DIR).is_empty(), "{holding}");
        assert!(fake.files_under("/etc/tehas/upstream-kept").is_empty());
    }
}

/// Off the path, a create whose setup refuses the new files puts the
/// client's files back: the factory keeps the path that works.
#[test]
fn off_the_path_a_failed_apply_gets_its_client_files_back() {
    let d = Dirs::new();
    let (fake, mut s) = on_the_key_path(&d);
    holding_client_files(&fake);
    s.factories.get_mut("acme-web").unwrap().tag = "v2.0.0".to_owned();
    *fake.words.borrow_mut() = Some(upstream_open());
    let before = fake.files_under(CLIENT_DIR);
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("previous files are back"), "{e}");
    assert!(fake.calls().iter().any(|c| c == CLIENT_REMOVAL));
    assert_eq!(fake.files_under(CLIENT_DIR), before);
}

/// With the word closed nothing of the client is touched, even on a
/// machine that holds its files.
#[test]
fn with_the_word_closed_a_create_leaves_the_client_files_alone() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    holding_client_files(&fake);
    let before = fake.files_under(CLIENT_DIR);
    run_create(&fake, &d, &s).unwrap();
    assert!(
        !fake.calls().iter().any(|c| c.contains("/etc/tehas")),
        "{:#?}",
        fake.calls()
    );
    assert_eq!(fake.files_under(CLIENT_DIR), before);
}

/// The machine tree's path, where a kept checkout lives and where its
/// `bootstrap.sh root` runs.
const PLATFORM: &str = "/home/tehas/tehas/platform";

/// The two lines of the factory's `bootstrap.sh` after part E landed
/// (tehas-app/tehas-factory#4724) that carry the upstream's options
/// into root's usage, verbatim: its
/// usage line (the file's 101), which names `$up_usage`, and the option
/// list (its 558), which opens with the direct option. The file is 89085
/// bytes; these are the lines the probe of `bootstrap_direct_probe`
/// reads. A tree with them takes the option.
const BOOTSTRAP_WITH_DIRECT: &str = concat!(
    "  local usage=\"usage: sudo ./bootstrap.sh root <user> [--root-only]",
    " [--repo <owner/name>] [--move <id> <path>] $up_usage\"\n",
    "up_usage=\"[--upstream direct | --upstream <https url> --upstream-spki",
    " \\\"<pin>[ <pin>]\\\" --upstream-cert <path> --upstream-cert-key <path>]\"\n",
);

/// The usage line of the factory's `bootstrap.sh` before part E
/// (tehas-app/tehas-factory#4722, same bytes as
/// tehas-app/tehas-factory#4699; the file's 87), verbatim: root knows
/// no option of the upstream's there; that file holds no `--upstream`
/// at all, and its case refuses any with 64. A tree with only this
/// does not take the option.
const BOOTSTRAP_NO_DIRECT: &str = concat!(
    "  local usage=\"usage: sudo ./bootstrap.sh root <user> [--root-only]",
    " [--repo <owner/name>] [--move <id> <path>]\"\n",
);

/// A create from a checkout whose tag is no release, of a factory
/// formerly on the path (its machine holds the client's files of an
/// earlier create), the kit's words open, the machine's kept checkout
/// planted with `bootstrap` as its `./bootstrap.sh`, and the words of the
/// local clone's own `api/features.txt` given by `clone`. The machine
/// keeps its checkout, so the root step runs the planted file.
fn checkout_off_path(d: &Dirs, bootstrap: &str, clone: &[&'static str]) -> Fake {
    let fake = running_factory();
    holding_client_files(&fake);
    *fake.words.borrow_mut() = Some(upstream_open());
    fake.clone_words(clone);
    fake.file(&format!("{PLATFORM}/bootstrap.sh"), bootstrap);
    let mut s = d.settings();
    s.gateway = Some(named_listener());
    let f = s.factories.get_mut("acme-web").unwrap();
    f.tag = "main".to_owned();
    d.client().give(f);
    run_create(&fake, d, &s).unwrap();
    fake
}

/// The arguments of each machine run whose program is the tree's
/// `./bootstrap.sh` and whose first argument is `part`: the root, user
/// and check steps, never the question the create asks the tree about it
/// (whose own line holds the words as patterns).
fn bootstrap_steps_of(fake: &Fake, part: &str) -> Vec<Vec<String>> {
    fake.port
        .calls()
        .iter()
        .filter_map(|c| match c {
            Call::Exec(_, run, _)
                if run.cmd.program() == "./bootstrap.sh"
                    && run.cmd.args().first().is_some_and(|a| a == part) =>
            {
                Some(
                    std::iter::once(run.cmd.program().to_owned())
                        .chain(run.cmd.args().iter().cloned())
                        .collect(),
                )
            }
            _ => None,
        })
        .collect()
}

/// In each law of the choice: exactly one `./bootstrap.sh root` ran, and
/// the removal of the client's files comes after it in the run order.
fn assert_one_root_then_removal(fake: &Fake) {
    let calls = fake.calls();
    let roots: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter(|(_, c)| c.contains("./bootstrap.sh root tehas"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(roots.len(), 1, "{calls:#?}");
    assert!(roots[0] < call_at(&calls, CLIENT_REMOVAL), "{calls:#?}");
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.as_str() == CLIENT_REMOVAL)
            .count(),
        1,
        "{calls:#?}"
    );
    assert!(client_pushes(&calls).is_empty(), "{calls:#?}");
}

/// The plain root step's arguments.
fn root_argv() -> Vec<String> {
    ["./bootstrap.sh", "root", "tehas"]
        .map(str::to_owned)
        .to_vec()
}

/// With the word open, a create from a checkout at a tag that is no
/// release, of a factory formerly on the path, whose machine keeps a tree
/// whose `bootstrap.sh` carries part E's lines: the machine decides, so
/// `bootstrap.sh root` is given the direct option after the user, which
/// part E reads as no upstream on the unit, whatever the local clone's
/// features file holds. Nothing of the client is pushed.
#[test]
fn off_the_path_a_machine_tree_that_takes_the_option_is_given_the_direct_option() {
    let d = Dirs::new();
    let fake = checkout_off_path(&d, BOOTSTRAP_WITH_DIRECT, &["status"]);
    assert_eq!(
        bootstrap_steps_of(&fake, "root"),
        [[
            "./bootstrap.sh".to_owned(),
            "root".to_owned(),
            "tehas".to_owned(),
            "--upstream".to_owned(),
            "direct".to_owned(),
        ]],
    );
    assert_one_root_then_removal(&fake);
}

/// A machine tree whose `bootstrap.sh` knows no option of the upstream's
/// keeps the plain call, with the user alone, even when the local clone's
/// features file opens the word: the choice reads the machine's
/// `bootstrap.sh`, never the clone's words. That `bootstrap.sh` refuses
/// any option of the upstream's with 64.
#[test]
fn off_the_path_a_machine_tree_that_refuses_the_option_is_given_the_plain_call() {
    let d = Dirs::new();
    let fake = checkout_off_path(
        &d,
        BOOTSTRAP_NO_DIRECT,
        &["status", factory_api::ADAPTER_UPSTREAM],
    );
    assert_eq!(bootstrap_steps_of(&fake, "root"), [root_argv()]);
    assert_one_root_then_removal(&fake);
}

/// A tree before part E (tehas-app/tehas-factory#4722), whose features
/// file opens the word while its `bootstrap.sh` knows none of the
/// upstream's options, on the machine and in the clone alike, is given
/// the plain call: its `bootstrap.sh` would refuse the option with 64.
/// A missing line and an unreadable answer keep the plain call too,
/// as does a tree whose file is no `bootstrap.sh` at all.
#[test]
fn off_the_path_a_tree_before_part_e_is_given_the_plain_call() {
    for bootstrap in [BOOTSTRAP_NO_DIRECT, "", "echo not a bootstrap\n"] {
        for clone in [
            &[][..],
            &["status", "plugins"][..],
            &["status", factory_api::ADAPTER_UPSTREAM][..],
        ] {
            let d = Dirs::new();
            let fake = checkout_off_path(&d, bootstrap, clone);
            assert_eq!(
                bootstrap_steps_of(&fake, "root"),
                [root_argv()],
                "{bootstrap:?} {clone:?}"
            );
            for part in ["root", "user", "check"] {
                for argv in bootstrap_steps_of(&fake, part) {
                    assert!(
                        !argv.iter().any(|a| a == "--upstream"),
                        "{argv:?}: {bootstrap:?} {clone:?}"
                    );
                }
            }
            assert_one_root_then_removal(&fake);
        }
    }
}

/// With the word open, a create from a checkout whose machine tree takes
/// the option removes the client files after its root step: the installed
/// unit loads them until that step renders a unit naming no upstream, so
/// the removal must not run ahead of it. A root step that fails in
/// between puts the previous files back, as a failed apply does anywhere
/// else.
#[test]
fn off_the_path_a_create_from_a_checkout_removes_the_client_files_after_the_root_step() {
    let d = Dirs::new();
    let fake = checkout_off_path(&d, BOOTSTRAP_WITH_DIRECT, &["status"]);
    let calls = fake.calls();
    let root = call_at(&calls, "./bootstrap.sh root tehas --upstream direct");
    assert!(root < call_at(&calls, CLIENT_REMOVAL), "{calls:#?}");
    // A failure in between puts the kept files back.
    let d2 = Dirs::new();
    let fake = running_factory();
    holding_client_files(&fake);
    let before = fake.files_under(CLIENT_DIR);
    assert_eq!(before.len(), 2);
    *fake.words.borrow_mut() = Some(upstream_open());
    fake.clone_words(&["status"]);
    fake.file(&format!("{PLATFORM}/bootstrap.sh"), BOOTSTRAP_WITH_DIRECT);
    fake.exits("./bootstrap.sh root", 1, "the root step refused");
    let mut s = d2.settings();
    s.gateway = Some(named_listener());
    let f = s.factories.get_mut("acme-web").unwrap();
    f.tag = "main".to_owned();
    d2.client().give(f);
    let e = run_create(&fake, &d2, &s).unwrap_err();
    assert!(e.contains("previous files are back"), "{e}");
    assert_eq!(fake.files_under(CLIENT_DIR), before);
}

/// A guard for the release route, green before any change of this round:
/// a create from a release at a tag before the vendored kit's, with the
/// word open, is given the installer as today, the plain call with no
/// option of the upstream's. That release's installer refuses every
/// unknown argument with 64, so it must keep the plain call.
#[test]
fn off_the_path_a_release_before_the_kit_gets_the_plain_installer() {
    let d = Dirs::new();
    let mut s = beside(&d, named_listener());
    s.factories.get_mut("acme-web").unwrap().tag = "v2.0.0".to_owned();
    let (fake, r) = create_held_to(&d, &s, Some(upstream_open()));
    r.unwrap();
    let install = format!("{RELEASE_FOLDER}/install");
    assert_eq!(
        argv_of(&fake, &install),
        [[
            "sh".to_owned(),
            install,
            "--version".to_owned(),
            "v2.0.0".to_owned(),
            "--from".to_owned(),
            RELEASE_FOLDER.to_owned(),
            "tehas".to_owned(),
        ]],
    );
    assert!(
        !fake.calls().iter().any(|c| c.contains("--upstream")),
        "{:#?}",
        fake.calls()
    );
}

/// The tree question in a real bash, on the machine's own files: the two
/// `bash -c` scripts the create really built, taken from the fake's
/// recorded calls, each run by bash with a fresh folder under TMPDIR as
/// its working directory. The scripts are paired with the steps they
/// guard by the order the create pushes them (create.rs pushes the direct
/// step's question first, then the plain step's), never by their text. A
/// step runs when its probe ends non zero (`unless_in`). The folders hold
/// the factory's own `bootstrap.sh`, byte for byte, as test data under
/// tests/fixtures/factory-bootstrap, whose README.md names the same
/// provenance: part E's file is factory main after part E landed
/// (tehas-app/tehas-factory#4724, "bootstrap renders the adapter host's
/// upstream on its unit", 2026-12-11), 89085 bytes, sha256
/// 2ed03c460be6f303ffd3b398589ee0e67b8e7be67c1d48b8565387edc4e68e3e;
/// the file from before part E is factory main before it, at "Bootstrap
/// gives the callers of the adapter host its socket directory"
/// (tehas-app/tehas-factory#4699, 2026-12-11), 79967 bytes, sha256
/// a60afa9e86ada92577b96a98a6721b130cefd0004c488727c16eba0f1b93c723.
/// The law reads neither the factory clone nor the network. A missing
/// file, a link and a file one byte past the bound the question reads
/// all give the plain call.
#[test]
fn off_the_path_the_real_probes_under_real_bash_pick_the_root_step() {
    // One byte past the bound of the question's read (create.rs's
    // BOOTSTRAP_READ_MAX): a longer file counts as not taking the option.
    const READ_MAX: u64 = 1048576;
    let d = Dirs::new();
    let fake = checkout_off_path(&d, BOOTSTRAP_WITH_DIRECT, &["status"]);
    let scripts: Vec<String> = argv_of(&fake, "f=./bootstrap.sh")
        .into_iter()
        .filter(|a| a.len() == 3 && a[0] == "bash" && a[1] == "-c")
        .map(|a| a[2].clone())
        .collect();
    assert_eq!(scripts.len(), 2, "{scripts:#?}");
    let (direct_probe, plain_probe) = (&scripts[0], &scripts[1]);
    let factory_file = |tree: &str| {
        let at = format!(
            "{}/tests/fixtures/factory-bootstrap/{tree}/bootstrap.sh",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&at).unwrap_or_else(|e| panic!("the {tree} fixture does not read: {e}"))
    };
    // (does the direct step run, does the plain step run, bytes of the
    // bootstrap.sh on disk) with `setup` making the folder's file.
    let answers = |setup: &dyn Fn(&std::path::Path)| -> (bool, bool, u64) {
        let dir = testing::TestDir::new("industry-probe-pair");
        setup(&dir);
        let probe = |script: &str| {
            std::process::Command::new("bash")
                .args(["-c", script])
                .current_dir(&dir)
                .status()
                .expect("bash runs the probe")
                .code()
                .expect("the probe ends")
        };
        let direct_runs = probe(direct_probe) != 0;
        let plain_runs = probe(plain_probe) != 0;
        let written = std::fs::metadata(dir.join("bootstrap.sh"))
            .map(|m| m.len())
            .unwrap_or(0);
        (direct_runs, plain_runs, written)
    };
    for tree in ["part-e", "pre-part-e"] {
        let bytes = factory_file(tree);
        let takes = tree == "part-e";
        let (direct_runs, plain_runs, written) =
            answers(&|dir| std::fs::write(dir.join("bootstrap.sh"), &bytes).unwrap());
        assert_eq!(
            written,
            bytes.len() as u64,
            "the {tree} fixture is written whole"
        );
        assert_eq!(
            (direct_runs, plain_runs),
            (takes, !takes),
            "the factory's bootstrap.sh at {tree}: the direct step must run only on the \
             part E tree, and the plain step only on the tree before part E"
        );
    }
    let (direct_runs, plain_runs, _) = answers(&|_dir| {});
    assert_eq!(
        (direct_runs, plain_runs),
        (false, true),
        "a missing bootstrap.sh runs the plain step only"
    );
    let part_e = factory_file("part-e");
    let (direct_runs, plain_runs, _) = answers(&|dir| {
        std::fs::write(dir.join("real-bootstrap.sh"), &part_e).unwrap();
        std::os::unix::fs::symlink(dir.join("real-bootstrap.sh"), dir.join("bootstrap.sh"))
            .unwrap();
    });
    assert_eq!(
        (direct_runs, plain_runs),
        (false, true),
        "a linked bootstrap.sh runs the plain step only"
    );
    let padded = {
        let mut bytes = factory_file("part-e");
        bytes.push(b'\n');
        bytes.extend(std::iter::repeat_n(
            b'#',
            (READ_MAX + 1) as usize - bytes.len(),
        ));
        bytes
    };
    assert_eq!(padded.len() as u64, READ_MAX + 1);
    let (direct_runs, plain_runs, written) =
        answers(&|dir| std::fs::write(dir.join("bootstrap.sh"), &padded).unwrap());
    assert_eq!(
        written,
        READ_MAX + 1,
        "the padded file is one byte past the bound"
    );
    assert_eq!(
        (direct_runs, plain_runs),
        (false, true),
        "a bootstrap.sh past the bound runs the plain step only"
    );
}

// --- A create at the machine's tag renders the root's unit (#2634) ----------

/// Where in `calls` the push of the factory's instance.env is.
fn env_push_at(calls: &[String]) -> usize {
    calls
        .iter()
        .position(|c| c.starts_with("port push ") && c.contains("instance/instance.env"))
        .unwrap_or_else(|| panic!("no push of instance.env in {calls:#?}"))
}

/// With the word open, a create on the path runs its installer even where
/// the link under the machine's home already claims the tag: the release
/// is checked in process, pushed into a fresh directory root made, and its
/// installer given the four options from it, each value byte for byte the
/// value of its line in the pushed instance.env; after the client's files
/// and before the lines. The installer runs that release's bootstrap parts
/// but not the plugins one, so the create runs the plugins part itself, as
/// one root step on a fresh root's own copy of the release, with the values
/// the run already derives: without it `tehas setup` would have no adapter
/// host to mint its token through (tehas-app/tehas-industry#2803, what the
/// hope of tehas-app/tehas-industry#2667 that the installer covered it lost).
#[test]
fn at_its_tag_a_create_on_the_path_runs_the_installer_with_the_four_values() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    fake.mark_check.set(true);
    let said = run_create(&fake, &d, &s).unwrap();
    assert!(
        !said.iter().any(|l| l.ends_with("is installed")),
        "the link decides nothing: {said:#?}"
    );
    let values = upstream_values(&Dirs::instance_env_pushed(&fake));
    let install = format!("{RELEASE_FOLDER}/install");
    let mut want: Vec<String> = vec![
        "sh".to_owned(),
        install.clone(),
        "--version".to_owned(),
        PAST_THE_KIT.to_owned(),
        "--from".to_owned(),
        RELEASE_FOLDER.to_owned(),
    ];
    want.extend(upstream_options(&values));
    want.push("tehas".to_owned());
    assert_eq!(argv_of(&fake, &install), [want]);
    let calls = fake.calls();
    // The installer's bootstrap work stops short of the plugins part, so
    // the create runs it once, as its own root step on a fresh copy of the
    // release (tehas-app/tehas-industry#2803).
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.contains("/bootstrap.sh plugins tehas"))
            .count(),
        1,
        "one plugins call: {calls:#?}"
    );
    let plugins = argv_of(&fake, "bootstrap.sh plugins tehas");
    let mut want: Vec<String> = vec![
        format!("{WORK}/tehas-{PAST_THE_KIT}/bootstrap.sh"),
        "plugins".to_owned(),
        "tehas".to_owned(),
    ];
    want.extend(upstream_options(&values));
    // The release stands past the tag the factory first took the option
    // with, so the instance's repository rides the call too: the
    // factory's plugin_plan refuses the plugins part without one on a
    // machine whose instance has no installed unit yet to carry it
    // (tehas-app/tehas-industry#2803).
    want.push("--repo".to_owned());
    want.push("acme/web".to_owned());
    assert_eq!(
        plugins,
        [want],
        "the plugins call takes the values the run derives"
    );
    // The plugins root step has the upgrade's own shape: a fresh work
    // directory of the template, its check, the checked release pushed in,
    // the unpack, the call, and the removal of the directory.
    assert!(
        calls
            .iter()
            .any(|c| c.contains("mktemp -d /root/tehas-plugins.")),
        "{calls:#?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c.contains(&format!("rm -rf -- {WORK}"))),
        "{calls:#?}"
    );
    // The release is checked in process with the key the binary carries:
    // no key file is read, and the check is said after the download.
    assert!(
        !calls.iter().any(|c| c.starts_with("ask: cat")),
        "no key file is read: {calls:#?}"
    );
    let check = said
        .iter()
        .position(|l| l == &format!("check the tarball of tehas {PAST_THE_KIT}"))
        .expect("the check said");
    assert!(
        said.iter().any(|l| l.contains("bootstrap.sh plugins")),
        "{said:#?}"
    );
    // The check's said line stands before the first call that touches
    // the machine: the client's key is the first of them, and the check
    // is said while the run is still on its own folder.
    let at = |part: &str| call_at(&calls, part);
    let checked = at("said: check the tarball of tehas");
    let key = at(&format!(" acme-web{CLIENT_KEY} as root:root"));
    let made = at("mktemp -d /root/tehas-release.XXXXXXXXXX");
    let pushed = at(&format!(" acme-web{RELEASE_WORK}/"));
    let installed = at(&format!("sh {RELEASE_FOLDER}/install"));
    let removed = at(&format!("rm -rf -- {RELEASE_WORK}"));
    assert!(
        checked < key && key < made && made < pushed && pushed < installed && installed < removed,
        "{calls:#?}"
    );
    assert!(removed < env_push_at(&calls), "{calls:#?}");
    assert!(check < said.len(), "{said:#?}");
}

/// With the word open, the create runs the plugins part once the instance
/// stands on the machine: after the pushes that make the instance
/// directory and put its pointer where the release's bootstrap looks it
/// up, and before `tehas setup`. Run before the instance exists, the
/// bootstrap finds no instance at all and ends green having installed
/// nothing, and the setup is left with no adapter host to mint its token
/// through, which is what stopped every first create of such a factory
/// (tehas-app/tehas-industry#2803, the order repinned).
#[test]
fn at_its_tag_a_create_on_the_path_runs_the_plugins_part_after_the_instance_stands() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    fake.mark_check.set(true);
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    let at = |part: &str| call_at(&calls, part);
    let installed = at(&format!("sh {RELEASE_FOLDER}/install"));
    let removed = at(&format!("rm -rf -- {RELEASE_WORK}"));
    let pointer = at(&format!(" acme-web{CONFIG}/instance-dir"));
    let plugins = at("bootstrap.sh plugins tehas");
    let setup = at("/bin/tehas setup");
    assert!(
        installed < removed && removed < pointer && pointer < plugins && plugins < setup,
        "the plugins part stands after the instance's pushes and before the setup: {calls:#?}"
    );
    assert!(
        calls[plugins].contains("--repo acme/web"),
        "the plugins call carries the instance's repository from the factory's \
         settings: {}",
        calls[plugins]
    );
}

/// A release that takes the repository option is given the one the
/// HOST's settings of the factory name, never the machine's instance.env
/// a factory user could write. A factory whose settings name none is
/// refused with its own name before anything reaches the machine: the
/// plugins call could not be completed, and the part exists to make the
/// very unit that would otherwise carry the repository
/// (tehas-app/tehas-industry#2803, the refusal ahead of the pushes).
#[test]
fn a_create_refuses_a_factory_that_names_no_repository() {
    let d = Dirs::new();
    let (fake, mut s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    fake.mark_check.set(true);
    s.factories.get_mut("acme-web").unwrap().repo.clear();
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(
        e.contains("acme-web: its settings name no TEHAS_REPO"),
        "the factory's own name stands at the front: {e}"
    );
    assert!(
        e.contains("cannot be given the instance's repository"),
        "{e}"
    );
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.starts_with("port push")),
        "nothing was pushed: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("bootstrap.sh plugins")),
        "no plugins call was made: {calls:#?}"
    );
}

/// A create whose plugins part fails puts the files it pushed back, as a
/// failure of the pushes themselves does, and `tehas setup` never runs:
/// the instance the part was to complete goes back out with it, and its
/// pointer with it (tehas-app/tehas-industry#2803, the rollback words
/// true of the new place too).
#[test]
fn a_create_whose_plugins_part_fails_puts_the_pushed_files_back_and_never_sets_up() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    fake.mark_check.set(true);
    fake.exits(
        &format!("{WORK}/tehas-{PAST_THE_KIT}/bootstrap.sh plugins"),
        1,
        "the plugin gate refused",
    );
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains("the plugin gate refused"), "{e}");
    assert!(e.contains("the previous files are back in place"), "{e}");
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.contains("/bin/tehas setup")),
        "setup never ran: {calls:#?}"
    );
    // The part's own work directory is removed with the failure, as it
    // is when the part succeeds.
    assert!(
        calls
            .iter()
            .any(|c| c.contains(&format!("rm -rf -- {WORK}"))),
        "the part's work directory is gone: {calls:#?}"
    );
}

/// A create that stops after its plugins part says exactly what it left:
/// the adapter host and the operator stand with their units until a run
/// puts them right (tehas-app/tehas-industry#2803, the rollback sentence).
#[test]
fn a_create_that_stops_after_the_plugins_part_says_what_it_left() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    fake.mark_check.set(true);
    fake.exits(
        "/home/tehas/tehas/current/bin/tehas setup",
        1,
        "could not clone",
    );
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(
        e.contains("the plugins part has left the adapter host and the operator installed, with their units"),
        "{e}"
    );
    assert!(
        e.contains("until the create or upgrade is run again, which puts it right"),
        "{e}"
    );
}

/// With the word open, a create at the machine's tag for a release before
/// the kit's runs the installer too, its plain call with no upstream
/// option, whether the machine holds client files from an earlier create
/// on the path or never held any; the files are removed only after it.
/// The plugins part does not run off the path: nothing on this shape ever
/// asks the adapter host, and the create stays as it was
/// (tehas-app/tehas-industry#2803, the unchanged case).
#[test]
fn at_its_tag_a_create_off_the_path_runs_the_installer_plain_before_the_client_files_go() {
    for holding in [true, false] {
        let d = Dirs::new();
        let (fake, mut s) = on_the_key_path(&d);
        if holding {
            holding_client_files(&fake);
        }
        s.factories.get_mut("acme-web").unwrap().tag = "v2.0.0".to_owned();
        *fake.words.borrow_mut() = Some(upstream_open());
        run_create(&fake, &d, &s).unwrap();
        let install = format!("{RELEASE_FOLDER}/install");
        assert_eq!(
            argv_of(&fake, &install),
            [[
                "sh",
                install.as_str(),
                "--version",
                "v2.0.0",
                "--from",
                RELEASE_FOLDER,
                "tehas"
            ]
            .map(str::to_owned)
            .to_vec()],
            "{holding}"
        );
        let calls = fake.calls();
        assert!(
            !calls.iter().any(|c| c.contains("--upstream")),
            "{calls:#?}"
        );
        assert!(
            !calls
                .iter()
                .any(|c| c.contains("/bootstrap.sh plugins tehas")),
            "off the path the plugins part never runs: {calls:#?}"
        );
        let installed = call_at(&calls, &format!("sh {RELEASE_FOLDER}/install"));
        assert!(installed < call_at(&calls, CLIENT_REMOVAL), "{calls:#?}");
        assert!(installed < env_push_at(&calls), "{calls:#?}");
    }
}

/// With the word closed a create at the machine's tag runs no root step:
/// no work directory of the root step, no plugins call, as before. Its
/// release arrives through the installer alone.
#[test]
fn at_its_tag_a_create_with_the_word_closed_runs_no_root_step() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.contains("/root/tehas-plugins.")
            || c.contains("bootstrap.sh")
            || c.contains("minisign")),
        "{calls:#?}"
    );
}

// --- The create's rerun at its tag, on the factory's own installer (#2701) --

use crate::upstream_push::kit_tag as pinned_tag;

/// The installer the create runs on every run, as the pull step vendored
/// it from the pinned release's tarball. The laws of this section read the
/// factory's own bytes: a comment or a fixture of these tests would pin
/// nothing, since it is the script on the machine that a rerun must pass.
const VENDORED_INSTALLER: &str = include_str!("../../../../vendor/tehas/host/release/install");

/// What the vendored installer's argument loop accepts: every long option
/// its `case` names, the ones among them that read a second argument as
/// their value, and whether its one positional arm assigns the user.
fn installer_parses(script: &str) -> (Vec<String>, Vec<String>, bool) {
    let start = script
        .lines()
        .position(|l| l.trim() == "while [ \"$#\" -gt 0 ]; do")
        .expect("the installer parses its arguments in a loop");
    let mut parsed = Vec::new();
    let mut takes_value = Vec::new();
    let mut user_last = false;
    for line in script.lines().skip(start + 1) {
        let line = line.trim();
        if line == "done" {
            break;
        }
        let Some((labels, rest)) = line.split_once(')') else {
            continue;
        };
        for label in labels.split('|').map(|l| l.trim()) {
            if label.starts_with("--") {
                parsed.push(label.to_owned());
                if rest.contains("$2") {
                    takes_value.push(label.to_owned());
                }
            }
        }
        if labels.trim() == "*" && rest.contains("user=$1") {
            user_last = true;
        }
    }
    (parsed, takes_value, user_last)
}

/// The argv the create gives its installer is one the vendored installer
/// parses: `sh`, the installer, `--version` and `--from` with their
/// values, then any further option the script's loop names with its
/// value, and the user last and once.
fn holds_the_create_argv(
    argv: &[String],
    tag: &str,
    user: &str,
    parsed: &[String],
    takes_value: &[String],
) {
    assert!(argv.len() >= 7, "{argv:?}");
    assert_eq!(
        argv[0], "sh",
        "the create runs the installer with sh: {argv:?}"
    );
    assert!(
        argv[1].ends_with("/install"),
        "the create runs the release's own installer: {argv:?}"
    );
    assert_eq!(argv[2], "--version", "{argv:?}");
    assert_eq!(
        argv[3], tag,
        "the create names the tag it installs: {argv:?}"
    );
    assert_eq!(argv[4], "--from", "{argv:?}");
    assert!(!argv[5].starts_with('-'), "--from takes a value: {argv:?}");
    for name in ["--version", "--from"] {
        assert!(
            takes_value.iter().any(|o| o == name),
            "the vendored installer reads no value for {name}"
        );
    }
    let mut at = 6;
    while at < argv.len() && argv[at] != user {
        let word = &argv[at];
        assert!(
            word.starts_with("--") && parsed.iter().any(|o| o == word),
            "{word} is no option of the vendored installer: {argv:?}"
        );
        if takes_value.iter().any(|o| o == word) {
            assert!(at + 2 <= argv.len(), "{word} is given no value: {argv:?}");
            assert!(
                !argv[at + 1].starts_with('-'),
                "{word} takes a value: {argv:?}"
            );
            at += 2;
        } else {
            at += 1;
        }
    }
    assert_eq!(
        &argv[at..],
        &[user.to_owned()],
        "the user is last: {argv:?}"
    );
    assert!(
        argv[..at].iter().all(|w| w != user),
        "the user comes once, at the end: {argv:?}"
    );
}

/// The argv the create gives the installer of a machine already at `tag`,
/// on the adapter upstream's path: the installer step the create really
/// ran, its four values byte for byte the values of the pushed
/// instance.env, as the at_its_tag laws hold them.
fn on_the_path_installer_argv(tag: &str) -> Vec<String> {
    let d = Dirs::new();
    let (fake, mut s) = on_the_key_path(&d);
    s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
    publish_signed(&fake, tag);
    *fake.words.borrow_mut() = Some(upstream_open());
    fake.mark_check.set(true);
    run_create(&fake, &d, &s).unwrap();
    let install = format!("{RELEASE_FOLDER}/install");
    let mut argv = argv_of(&fake, &install);
    assert_eq!(argv.len(), 1, "the create ran the installer once");
    argv.pop().unwrap()
}

/// The same argv off the path: the create's own steps with no upstream to
/// give, plain before the user.
fn plain_installer_argv(tag: &str) -> Vec<String> {
    let steps = release_steps(
        &machine(),
        Path::new(RELEASE_FOLDER),
        tag,
        None,
        RELEASE_WORK,
        STAGE_WORK,
    )
    .unwrap();
    let run = run_of(&steps[5]);
    std::iter::once(run.cmd.program().to_owned())
        .chain(run.cmd.args().iter().cloned())
        .collect()
}

/// A create installs the release on every run, so a machine already at
/// the tag takes the installer's argument list again: every option the
/// create gives must be one the factory's own installer parses at the
/// pinned tag, `--version` and `--from` must take values there, and the
/// user must stand last, which is where that script reads its one
/// positional word. The proof is the vendored bytes: the create builds the
/// argv on the path with the four values and off it plain, and the loop of
/// the script names exactly the options these two call.
#[test]
fn the_vendored_installer_takes_every_word_the_create_gives_it() {
    let tag = pinned_tag();
    let (parsed, takes_value, user_last) = installer_parses(VENDORED_INSTALLER);
    assert!(
        user_last,
        "the vendored installer reads its one positional word as the user"
    );
    let on_the_path = on_the_path_installer_argv(tag);
    let plain = plain_installer_argv(tag);
    holds_the_create_argv(&on_the_path, tag, "tehas", &parsed, &takes_value);
    holds_the_create_argv(&plain, tag, "tehas", &parsed, &takes_value);
    for option in [
        "--upstream",
        "--upstream-spki",
        "--upstream-cert",
        "--upstream-cert-key",
    ] {
        assert!(
            on_the_path.iter().any(|w| w == option),
            "a create on the path gives no {option}: {on_the_path:?}"
        );
        assert!(
            parsed.iter().any(|o| o == option) && takes_value.iter().any(|o| o == option),
            "the vendored installer does not read {option} as an option with a value"
        );
        assert!(
            !plain.iter().any(|w| w == option),
            "a create off the path gives {option}: {plain:?}"
        );
    }
}

/// A `printf` line for a stub command's log, then its answer. Every stub
/// logs its arguments under `$STUB_LOG` and ends 0, so an installer run
/// under real sh finds what a root machine holds, and the law can read
/// what it called.
fn installer_stub(name: &str, answer: &str) -> String {
    format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >>\"$STUB_LOG/{name}.log\"\n{answer}")
}

/// The stub commands an installer run under real sh meets besides its
/// own tools. `id` answers root and the factory's group, `getent` answers
/// the home the law set in `$STUB_HOME`, and `minisign` accepts and
/// answers `-Q` with the trusted comment of the `.minisig` it is given, as
/// minisign does once a signature holds, so the installer needs no package
/// install of its own. The rest only log:
/// nothing under the home is owned by anyone but the test's user, nothing
/// is installed and nothing is restarted by these runs. The user and
/// package commands belong to the release's `bootstrap.sh`, a stub here;
/// the ones left in the PATH only answer, so a call reaches the log and
/// never the machine. `stat` answers the staging base as root's alone to
/// write, which is what the law of the vendored installer's own check
/// asks of it: the base under `$TEHAS_INSTALL_STAGE` is the test's place,
/// and the answer lets the check pass over it as it passes on a host.
fn write_installer_stubs(stubs: &Path) {
    let by_name: [(&str, &str); 9] = [
        (
            "id",
            "case \"$1\" in\n  -u) echo 0 ;;\n  -gn) echo tehas ;;\nesac\n",
        ),
        (
            "getent",
            "echo \"tehas:x:9000:9000::/$STUB_HOME:/usr/sbin/nologin\"\n",
        ),
        ("chown", ""),
        (
            "minisign",
            "x=\nQ=\nwhile [ $# -gt 0 ]; do\n  [ \"$1\" != -Q ] || Q=1\n  [ \"$1\" != -x ] || x=$2\n  shift\ndone\n[ -z \"$Q\" ] || sed -n 's/^trusted comment: //p' \"$x\"\n",
        ),
        ("apt-get", ""),
        ("useradd", ""),
        ("systemctl", ""),
        ("usermod", ""),
        ("stat", "echo \"0 755\"\n"),
    ];
    for (name, answer) in by_name {
        let file = stubs.join(name);
        std::fs::write(&file, installer_stub(name, answer)).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Every path under `dir`, by its name below `dir`: directories by a key
/// ending in `/`, symbolic links by the target they name, regular files by
/// their bytes. The state a rerun is asked to leave where the first run
/// left it.
fn state_under(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut walk = vec![dir.to_path_buf()];
    while let Some(at) = walk.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let entry = entry.unwrap();
            let name = entry
                .path()
                .strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let file_type = entry.file_type().unwrap();
            if file_type.is_dir() {
                out.insert(format!("{name}/"), Vec::new());
                walk.push(entry.path());
            } else if file_type.is_symlink() {
                let link = format!(
                    "link:{}",
                    std::fs::read_link(entry.path()).unwrap().display()
                );
                out.insert(name, link.into_bytes());
            } else {
                out.insert(name, std::fs::read(entry.path()).unwrap());
            }
        }
    }
    out
}

/// A create installs the release on every run, so the installer runs
/// again over an installed release: the rerun must converge to the same
/// state. The proof is the vendored script run twice under real sh, with
/// the create's own argv, a PATH of stub commands where root's `id`, the
/// user's `getent` and every command that could reach the machine live,
/// and the user's home a tree of the test: after run 2, `current` is a
/// link to `versions/<tag>`, `versions/<tag>` holds exactly the files of
/// run 1 with the same bytes, its `VERSION` naming the tag among them,
/// `state/release-history` differs from run 1 by one more line naming the
/// same tag, which is what the update's `last_three` skips, and no other
/// path under the home differs. The release's own `bootstrap.sh` is a
/// stub in this law, which sees it called once per run with the same
/// arguments and nothing of what it does to the host: the guards that
/// make its user and package steps skip or redo to the same end are the
/// claim of the law of its root part, which reads the vendored bytes.
#[test]
fn at_its_tag_the_vendored_installer_run_again_converges_to_the_same_state() {
    let tag = pinned_tag();
    let argv = on_the_path_installer_argv(tag);
    let sandbox = testing::TestDir::new("industry-installer-rerun");
    let stubs = sandbox.join("stubs");
    let logs = sandbox.join("logs");
    let tmp = sandbox.join("tmp");
    let home = sandbox.join("home");
    let from = sandbox.join("from");
    let build = sandbox.join("build");
    let stage = sandbox.join("stage");
    for dir in [&stubs, &logs, &tmp, &home, &from, &build, &stage] {
        std::fs::create_dir_all(dir).unwrap();
    }
    write_installer_stubs(&stubs);
    // The small release the installer unpacks: VERSION names the tag,
    // bootstrap.sh is the release's own stub, and one file beside them
    // gives the byte-for-byte claim of versions/<tag> something to hold.
    let top = build.join(format!("tehas-{tag}"));
    std::fs::create_dir_all(top.join("bin")).unwrap();
    std::fs::write(top.join("VERSION"), format!("{tag}\n")).unwrap();
    std::fs::write(top.join("bin/tehas"), b"a program of the release\n").unwrap();
    let bootstrap = top.join("bootstrap.sh");
    std::fs::write(&bootstrap, installer_stub("bootstrap", "")).unwrap();
    std::fs::set_permissions(&bootstrap, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tarball = provision::layout::tehas_tarball(tag);
    let packed = std::process::Command::new("tar")
        .arg("-czf")
        .arg(from.join(&tarball))
        .arg("-C")
        .arg(&build)
        .arg(format!("tehas-{tag}"))
        .status()
        .expect("tar makes the release");
    assert!(packed.success(), "tar failed");
    let sum = std::process::Command::new("sha256sum")
        .arg(&tarball)
        .current_dir(&from)
        .stdout(std::process::Stdio::from(
            std::fs::File::create(from.join(format!("{tarball}.sha256"))).unwrap(),
        ))
        .status()
        .expect("sha256sum writes the checksum");
    assert!(sum.success(), "sha256sum failed");
    // The stub takes any signature; the installer then holds the trusted
    // comment to this tag and this file, so the signature says what the
    // factory signs its tarball with, the comment industry's own check of
    // the tarball asks for too.
    std::fs::write(
        from.join(format!("{tarball}.minisig")),
        format!(
            "untrusted comment: a signature the stub accepts\nsigned\n\
             trusted comment: tehas {tag} {tarball}\nsigned\n"
        ),
    )
    .unwrap();
    // The installer the create pushes beside the tarball, and the argv
    // with the pushed folder's two paths taken into the sandbox.
    std::fs::write(sandbox.join("install"), VENDORED_INSTALLER).unwrap();
    let install = format!("{RELEASE_FOLDER}/install");
    let argv: Vec<String> = argv
        .iter()
        .map(|a| {
            if a == &install {
                sandbox.join("install").to_string_lossy().into_owned()
            } else if a == RELEASE_FOLDER {
                from.to_string_lossy().into_owned()
            } else {
                a.clone()
            }
        })
        .collect();
    let run_installer = || {
        let out = Command::new(&argv[0])
            .args(&argv[1..])
            .env_clear()
            .env(
                "PATH",
                format!(
                    "{}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                    stubs.display()
                ),
            )
            .env("TMPDIR", &tmp)
            .env("STUB_LOG", &logs)
            .env("STUB_HOME", &home)
            .env("TEHAS_INSTALL_STAGE", &stage)
            .output()
            .expect("sh runs the installer");
        assert!(
            out.status.success(),
            "the installer exited {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run_installer();
    let first = state_under(&home);
    run_installer();
    let second = state_under(&home);
    assert_eq!(
        std::fs::read_link(home.join("tehas/current")).unwrap(),
        PathBuf::from(format!("versions/{tag}")),
        "after the rerun, current points at the version of the tag"
    );
    let history = "tehas/state/release-history";
    assert_eq!(
        first.keys().collect::<Vec<_>>(),
        second.keys().collect::<Vec<_>>(),
        "the rerun left no new path and took none"
    );
    let version = format!("tehas/versions/{tag}/VERSION");
    assert_eq!(
        first[&version],
        format!("{tag}\n").as_bytes(),
        "run 1 unpacked the release"
    );
    for (path, bytes) in &first {
        if path == history {
            continue;
        }
        assert_eq!(&second[path], bytes, "the rerun changed {path}");
    }
    assert_eq!(
        second[&version],
        format!("{tag}\n").as_bytes(),
        "the rerun left the VERSION of the tag it installed"
    );
    assert!(
        second[history].starts_with(&first[history][..]),
        "run 2 only appended to the history run 1 left: {:?}",
        String::from_utf8_lossy(&second[history])
    );
    assert_eq!(
        second[history],
        format!("{tag}\n{tag}\n").as_bytes(),
        "the history differs from run 1 by one more line naming the same tag"
    );
    // The one claim the stub lets this law make of the host preparation:
    // each run prepared the host once, with the release's own copy of
    // bootstrap.sh and the create's own arguments. What the real script
    // does with them is the law of its root part.
    let prepared_log = std::fs::read_to_string(logs.join("bootstrap.log")).unwrap();
    let prepared: Vec<&str> = prepared_log.lines().collect();
    assert_eq!(prepared.len(), 2, "each run prepared the host once");
    assert_eq!(
        prepared[0], prepared[1],
        "both runs prepared the host with the same arguments"
    );
}

// Every function of the vendored bootstrap.sh that the root part runs
// and that changes the host, read whole at the pinned tag: the header
// line to the line that closes it, a `}` at column 0. The law below
// holds the vendored bytes of each to these, so a later tag pull cannot
// move a guard, deaden one, or set a state-changing step down beside one
// without a new reading that changes the bytes here too.

/// `do_root` as read at the tag: the users block, the packages, the
/// docker group, lingering, Docker's enablement, and the calls to the
/// functions below.
const BOOTSTRAP_DO_ROOT: &str = r##"do_root() {
  local user=${1:-} only="" move=() repo=() rc
  local usage="usage: sudo ./bootstrap.sh root <user> [--root-only] [--repo <owner/name>] [--move <id> <path>] $up_usage"
  [ -n "$user" ] || { echo "$usage" >&2; exit 64; }
  shift
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --root-only) only=$1; shift ;;
      --repo) [ "$#" -ge 2 ] || { echo "$usage" >&2; exit 64; }; repo=("$2"); shift 2 ;;
      --move) [ "$#" -ge 3 ] || { echo "$usage" >&2; exit 64; }; move=("$2" "$3"); shift 3 ;;
      --upstream | --upstream-spki | --upstream-cert | --upstream-cert-key)
        if [ "$#" -lt 2 ] || ! upstream_opt "$1" "$2"; then echo "$usage" >&2; exit 64; fi
        shift 2 ;;
      *) echo "$usage" >&2; exit 64 ;;
    esac
  done
  upstream_given
  [ "$(id -u)" = 0 ] || die "the root part must run as root: sudo ./bootstrap.sh root $user"
  [[ $user =~ ^[a-z_][a-z0-9_-]*$ ]] || die "not a plain account name: $user"
  supported
  upstream_sources
  # The plugin part is checked whole before the first package is installed,
  # and again just before it is made, after the slice.
  plug_root=1
  [ "${#repo[@]}" = 0 ] || plugin_repo "${repo[0]}"
  [ "${#move[@]}" = 0 ] || plugin_move "${move[@]}"
  if id "$user" >/dev/null 2>&1; then plugin_plan "$user"; fi
  if ! id "$user" >/dev/null 2>&1; then
    useradd -m -s /bin/bash "$user" || die "could not make the user $user"
    echo "bootstrap: made the user $user"
  fi
  export DEBIAN_FRONTEND=noninteractive
  again "the package lists" apt-get update -qq
  again "the system packages" apt-get install -y -qq "${packages[@]}"
  usermod -aG docker "$user"
  loginctl enable-linger "$user"
  systemctl enable --now docker >/dev/null
  docker_systemd_driver || exit 1
  # A Docker that is not on the systemd driver yet does not fail this part.
  rc=0
  slice_install || rc=$?
  case "$rc" in
    0) ;;
    3) echo "bootstrap: run sudo ./bootstrap.sh slice once Docker uses the systemd driver" ;;
    *) exit 1 ;;
  esac
  plugin_plan "$user"
  plugin_apply "$user"
  if [ "$only" = --root-only ]; then
    echo "bootstrap: root part done. Next, as $user: ./bootstrap.sh user"
    docker_group_services "$user"
    plugin_last_word
    return 0
  fi
  echo "bootstrap: root part done. Running the user part as $user"
  # A new login session reads the groups again, so the user part has the
  # docker group now. A session of $user that was already open does not.
  runuser -l "$user" -c "$(printf '%q' "$root/bootstrap.sh") user" || {
    rc=${plug_unproven:-$plug_note}
    die "the user part failed; run it again as $user: $root/bootstrap.sh user${rc:+. Beside that, $rc}"
  }
  echo "bootstrap: done. A shell $user already had open gets the docker group at its next login."
  docker_group_services "$user"
  # The host is set up whole, and what it does not give is the last word.
  plugin_last_word
}"##;

/// `docker_group_services` as read at the tag: it looks at the groups of a running user
/// manager and prints what a person may do. It changes nothing on the host.
const BOOTSTRAP_DOCKER_GROUP_SERVICES: &str = r##"docker_group_services() { # <user>
  local uid pid gid manager groups
  uid=$(passwd_of "$1" | cut -d: -f3)
  gid=$(group_of docker | cut -d: -f3)
  manager=user@$uid.service
  pid=$(unit_show "$manager" -p MainPID) || return 0
  pid=${pid#MainPID=}
  [ -n "$gid" ] && groups=$(grep ^Groups: "/proc/${pid:-0}/status" 2>/dev/null) || return 0
  ! grep -qE "[[:space:]]$gid([[:space:]]|\$)" <<<"$groups" || return 0
  echo "bootstrap: the services of $1 may not use Docker yet: $manager ran before $1 was in the group docker. Run sudo systemctl restart $manager before the factory is started. It ends every service of $1, a running cycle too: where a factory runs, first tehas drain --wait 3600 as $1, go on only when it ends with \"drained: no cycle is running\" and tehas status shows no planning turn, and tehas limit clear after it. It worked when this names docker: sudo systemd-run --quiet --pipe --wait --user --machine=$1@ id -nG"
}"##;

/// `docker_systemd_driver` as read at the tag.
const BOOTSTRAP_DOCKER_SYSTEMD_DRIVER: &str = r##"docker_systemd_driver() {
  local answer driver version tmp kept
  answer=$(docker info --format '{{.CgroupDriver}} {{.CgroupVersion}}' 2>/dev/null) || answer=""
  read -r driver version _ <<<"$answer" || true
  [ "$driver" != systemd ] && [ "$version" = 2 ] || return 0
  if [ -e "$daemon_json" ] && ! jq -e . "$daemon_json" >/dev/null 2>&1; then
    echo "bootstrap: $daemon_json is not JSON; it was left as it is. Add \"exec-opts\": [\"native.cgroupdriver=systemd\"] by hand and run this again" >&2
    return 1
  fi
  tmp=$(mktemp)
  { if [ -e "$daemon_json" ]; then cat "$daemon_json"; else echo '{}'; fi; } |
    jq '.["exec-opts"] = ([(.["exec-opts"] // [])[] | select(startswith("native.cgroupdriver=") | not)] + ["native.cgroupdriver=systemd"])' >"$tmp" ||
    { rm -f "$tmp"; echo "bootstrap: could not write the systemd driver into $daemon_json" >&2; return 1; }
  install -d -m 755 "$(dirname "$daemon_json")"
  kept=""
  if [ -e "$daemon_json" ]; then
    cp -p "$daemon_json" "$daemon_json.prev"
    kept=", the file before is $daemon_json.prev"
  fi
  install -m 644 "$tmp" "$daemon_json"
  rm -f "$tmp"
  systemctl restart docker || { echo "bootstrap: systemctl restart docker failed" >&2; return 1; }
  echo "bootstrap: Docker uses the systemd cgroup driver now ($daemon_json$kept)"
}"##;

/// `slice_install` as read at the tag.
const BOOTSTRAP_SLICE_INSTALL: &str = r##"slice_install() {
  local answer driver version oomd part f to all_equal
  for part in "${slice_parts[@]}"; do
    f=${part%% *}
    [ -f "$f" ] || { echo "bootstrap: $f is missing from this checkout" >&2; return 1; }
  done
  answer=$(docker info --format '{{.CgroupDriver}} {{.CgroupVersion}}' 2>/dev/null) || answer=""
  if [ "$answer" != "systemd 2" ]; then
    read -r driver version _ <<<"$answer" || true
    if [ -z "$driver" ] || [ -z "$version" ]; then
      echo "bootstrap: Docker gave no answer about its cgroup driver; the slice was not written" >&2
    else
      echo "bootstrap: Docker runs containers with the $driver cgroup driver on cgroup v$version, tehas needs systemd on v2." \
        "Set \"exec-opts\": [\"native.cgroupdriver=systemd\"] in /etc/docker/daemon.json and restart Docker; the slice was not written" >&2
    fi
    return 3
  fi
  # All three equal is what "in place" means, and an equal slice file is not
  # enough on its own: it is in force only once systemd has read it. Comparing
  # one pair only would let a run that wrote two of the three report success
  # forever after, with the rule on the host pointing at a unit that is not there.
  all_equal=yes
  for part in "${slice_parts[@]}"; do
    to=${part##* }
    if [ ! -f "$to" ] || ! cmp -s "${part%% *}" "$to"; then all_equal=no; break; fi
  done
  if [ "$all_equal" = yes ] && slice_loaded; then
    echo "bootstrap: slice part already in place"
    return 0
  fi
  # The unit the rule names is first in the table and the slice last, so one
  # daemon-reload reads all three: the manager that sees the rule has the unit to
  # start, and the slice has it beside its own file.
  for part in "${slice_parts[@]}"; do
    install -D -m 644 "${part%% *}" "${part##* }" ||
      { echo "bootstrap: could not write ${part##* }" >&2; return 1; }
  done
  systemctl daemon-reload || { echo "bootstrap: systemctl daemon-reload failed" >&2; return 1; }
  # The rule is read by udevd, not by the system manager: without this reload
  # the file sits in /etc/udev/rules.d until udevd next restarts. A host with no
  # udevadm has nothing to reload, so the line is a warning, not a failed step:
  # the slice itself is written, reloaded and started either way.
  if command -v udevadm >/dev/null 2>&1; then
    timeout 30 udevadm control --reload-rules ||
      echo "bootstrap: warning: udevadm control --reload-rules failed; memory added to the host will not reach the slice until udevd next reloads its rules" >&2
  else
    echo "bootstrap: warning: no udevadm on this host; the memory-online rule takes effect only at udevd's next restart" >&2
  fi
  systemctl start tehas.slice || { echo "bootstrap: systemctl start tehas.slice failed" >&2; return 1; }
  slice_loaded || {
    echo "bootstrap: tehas.slice has no memory limit after it was started (FragmentPath=${slice_path:-none}, MemoryMax=${slice_max:-none})" >&2
    return 1
  }
  # Information only: tehas neither uses nor needs systemd-oomd.
  oomd=inactive
  [ "$(systemctl is-active systemd-oomd 2>/dev/null || true)" != active ] || oomd=active
  # Only what the step proved: check is what reports the rule and the unit.
  echo "bootstrap: slice part done. tehas.slice is loaded from $slice_path, MemoryMax $slice_max bytes. systemd-oomd: $oomd"
}"##;

/// `plugin_apply` as read at the tag.
const BOOTSTRAP_PLUGIN_APPLY: &str = r##"plugin_apply() { # <user>
  local user=$1 id=$plug_id role d owner group mode o uid gid home want tmp unit changed=0 restart=() units members=() stood="" unproven=0 rc=0 help
  if [ -z "$id" ]; then
    [ -z "$plug_path" ] || echo "bootstrap: $user has no instance at $plug_path yet; run this again after install.sh for its plugin users"
    return 0
  fi
  if [ -n "$plug_move_id" ]; then
    plugin_record "$id" "$plug_path"
    echo "bootstrap: the instance $id is at $plug_path now"
  fi
  if [ "$plug_new" = 1 ]; then
    install -d -m 755 "$plugin_records" || die "could not make $plugin_records"
    plugin_record "$id" "$plug_path"
    echo "bootstrap: recorded the instance $id at $plug_path"
  fi
  [ -n "$(group_of "tehas-$id")" ] || groupadd --system "tehas-$id" || die "could not make the group tehas-$id"
  for role in "${plugin_roles[@]}"; do
    [ -n "$(passwd_of "tehas-$role-$id")" ] ||
      useradd --system --user-group --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin \
        --comment "tehas $role $id" "tehas-$role-$id" || die "could not make the user tehas-$role-$id"
  done
  # The group is the login user's alone: every other member leaves it, such as
  # a user the instance was made for before it moved to this one. The members
  # are split on commas only, so none is a pattern, and an empty one is skipped.
  mapfile -t members < <(plugin_others "$id" "$user")
  # Every member leaves before anything runs as one of them.
  for o in "${members[@]}"; do
    gpasswd -d "$o" "tehas-$id" >/dev/null || die "could not take $o out of the group tehas-$id"
  done
  for o in "${members[@]}"; do
    IFS=: read -r _ _ uid _ _ home _ <<<"$(passwd_of "$o")"
    if [ -n "$uid" ]; then
      echo "bootstrap: $o is no longer in the group tehas-$id; its programs that run now keep the group tehas-$id until they end, and with it $plugin_var/$id/fetch and $plugin_var/$id/staged; loginctl terminate-user $o ends its user manager, user@$uid.service, and its sessions, not its cron or at jobs, which a reboot ends; a set group ID file of tehas-$id that it made keeps the group past both, so root finds and removes those (find / -path /proc -prune -o -type f -group tehas-$id -perm -2000 -user $o -print); bootstrap ends none of them"
    else
      echo "bootstrap: $o is no longer in the group tehas-$id"
    fi
    [ -z "$uid" ] || plugin_dropins_clear "$o" "$home" "$id"
  done
  case ",$(group_of "tehas-$id" | cut -d: -f4)," in
    *",$user,"*) ;;
    *)
      usermod -aG "tehas-$id" "$user" || die "could not add $user to the group tehas-$id"
      echo "bootstrap: $user is in the group tehas-$id; its services have it once its user manager, user@${plug_login_ids% *}.service, starts again (a reboot does it)"
      ;;
  esac
  install -d -m 755 "$plugin_var" "$plugin_var/$id" || die "could not make $plugin_var/$id"
  while read -r d owner group mode; do
    # 700 at birth, so no moment has a fresh directory readable by others.
    [ -d "$d" ] || mkdir -m 700 "$d" || die "could not make $d"
    uid=$(passwd_of "$owner" | cut -d: -f3)
    gid=$(group_of "$group" | cut -d: -f3)
    o=$(owner_of "$d")
    [ "${o% *}" = "$uid $gid" ] || chown "$owner:$group" "$d" || die "could not give $d to $owner:$group"
    # Five digits, so a stray setuid or setgid bit goes too: a shorter
    # numeric mode keeps the setuid bit, as the real chmod shows.
    [ "${o##* }" = "$mode" ] || chmod "00$mode" "$d" || die "could not set the mode of $d"
  done < <(plugin_dirs "$id" "$user")
  tmp=$(mktemp)
  for unit in "${plugin_unit_names[@]}"; do
    [ "$unit" != ad.service ] || [ "$plug_no_ad" = 0 ] || continue
    want=$(plugin_unit_path "$unit" "$id")
    [ ! -e "$want" ] || stood+=" ${want##*/} "
    # A run that left the adapter host out renders only the fetch and operator
    # units, which carry no repository: the placeholder keeps the check of
    # plugin_unit_text whole for the unit that would.
    plugin_unit_text "$plugin_templates/tehas-$unit" "$id" "$plug_path" "$user" "$plug_home" "${plug_login_ids% *}" "${plug_repo:-none/none}" >"$tmp" ||
      { rm -f "$tmp"; die "could not read $plugin_templates/tehas-$unit"; }
    cmp -s "$tmp" "$want" && continue
    # A unit that was there with other text is restarted, if it runs, once
    # the new text is loaded.
    [ ! -e "$want" ] || restart+=("${want##*/}")
    install -D -m 644 "$tmp" "$want" || { rm -f "$tmp"; die "could not write $want"; }
    changed=1
  done
  # Each service's drop in, beside its unit. A service whose unit stood before
  # this run is restarted, if it runs, once its drop in is loaded, a first one
  # too; its name goes in once, from either change. A run that leaves the
  # adapter host out writes no unit, so it writes no drop in for one either.
  for role in "${plugin_services[@]}"; do
    [ "$role" != ad ] || [ "$plug_no_ad" = 0 ] || continue
    want=$(plugin_unit_dropin_path "$role" "$id")
    plugin_unit_dropin_text "$role" "$id" "$plug_path" >"$tmp"
    cmp -s "$tmp" "$want" && continue
    unit=tehas-$role-$id.service
    case " ${restart[*]-} " in *" $unit "*) ;; *) [[ $stood != *" $unit "* ]] || restart+=("$unit") ;; esac
    install -D -m 644 "$tmp" "$want" || { rm -f "$tmp"; die "could not write $want"; }
    changed=1
  done
  plugin_rule_text "$id" "$user" "$plug_path" >"$tmp"
  want=$plugin_sudoers/tehas-$id
  if ! cmp -s "$tmp" "$want"; then
    visudo -cf "$tmp" >/dev/null 2>&1 || { rm -f "$tmp"; die "visudo does not accept the rule for the instance $id"; }
    install -D -m 440 "$tmp" "$want" || { rm -f "$tmp"; die "could not write $want"; }
  fi
  rm -f "$tmp"
  # Loaded and enabled when a text changed or a unit is not enabled, so a run
  # after a failed enable, or after a unit was disabled by hand, mends it.
  units=("tehas-op-$id.socket" "tehas-op-$id.service")
  [ "$plug_no_ad" = 1 ] || units=("tehas-ad-$id.service" "${units[@]}")
  # The fetch-only timer of 10.8 fetches the signed list from the upstream:
  # with none named there is nothing for it to fetch, so it stands out and
  # the run that names an upstream is what brings it (no step by a person).
  if [ -n "$plug_up" ]; then
    units+=("tehas-af-$id.timer")
  fi
  # A unit the system manager has not read since its file changed, as after a
  # daemon-reload that failed, is read again and restarted, as a changed one is.
  # So is a service whose process is older than its files, which a restart that
  # was refused leaves.
  for unit in "${units[@]}" "tehas-af-$id.service"; do
    if [ "$(unit_show "$unit" -p NeedDaemonReload)" != NeedDaemonReload=yes ]; then
      [[ $unit == tehas-@(ad|op)-*.service ]] || continue
      role=${unit#tehas-} role=${role%%-*} o=$(unit_show "$unit" -p MainPID)
      [[ $o =~ ^MainPID=[1-9][0-9]*$ ]] || continue
      plugin_outlived "$role" "$id" "${o#*=}" || continue
    fi
    changed=1
    case " ${restart[*]} " in *" $unit "*) ;; *) restart+=("$unit") ;; esac
  done
  for unit in "${units[@]}"; do
    [ "$changed" = 0 ] || break
    plugin_units_do is-enabled --quiet "$unit" || changed=1
  done
  # One that stands failed is started again, so the proof below asks this
  # host as it is now and not what an earlier start met. So is a service that
  # does not run though its program is there, as after a reset-failed by hand,
  # but not one a person stopped: that one is left as it is, with its socket,
  # unless the socket failed, which nobody's stop does.
  if [ "$changed" = 0 ]; then
    local stopped=" " start=() ask_pid ask_ended ask_result ask_state ask_start
    for unit in "${units[@]}"; do
      case $(unit_show "$unit" -p ActiveState):$unit in
        ActiveState=failed:*) changed=1 ;;
        ActiveState=inactive:*.service)
          o=tehas-operator
          [[ $unit != tehas-ad-* ]] || o=tehas-adapter
          if plugin_ask "$unit" && plugin_stopped; then
            stopped+="$unit "
            [[ $unit != tehas-op-* ]] || [ "$(unit_show "${unit%.service}.socket" -p ActiveState)" = ActiveState=failed ] || stopped+="${unit%.service}.socket "
          elif [ -x "$plug_home/tehas/libexec/$o" ]; then
            changed=1
          fi ;;
      esac
    done
    for unit in "${units[@]}"; do [[ $stopped == *" $unit "* ]] || start+=("$unit"); done
    units=(${start[@]+"${start[@]}"})
  fi
  if [ "$changed" = 1 ]; then
    for unit in ${units[@]+"${units[@]}"}; do
      [[ $unit == *.service ]] || continue
      [[ " ${restart[*]-} " == *" $unit "* ]] || [ "$(unit_show "$unit" -p MainPID)" = MainPID=0 ] || continue
      plugin_files_now "$unit"
    done
    plugin_units_start ${units[@]+"${units[@]}"}
  fi
  plugin_units_restart ${restart[@]+"${restart[@]}"}
  # All are asked before the run fails, so one that fails hides nothing of the
  # others. The caller says the last word: `root` has the user part to do before
  # that. The adapter host is asked before anything of the user's is written,
  # which can stop the run: it has tried its whole drop in, and where the
  # container refuses that it is down until it is asked here. The fetch-only
  # run is asked where a container may refuse it and an upstream is there to
  # fetch from.
  if [ "$plug_no_ad" = 0 ]; then
    plugin_fences ad "$id" || unproven=1
    if [ -n "$plug_up" ] && systemd-detect-virt --container --quiet; then plugin_fences af "$id" || unproven=1; fi
  fi
  # The adapter host stands wherever its unit stands, and its callers reach
  # it through the socket directory: the drop ins and the person's file come
  # with the unit, upstream or none, since 2.2 left the factory no other
  # road to GitHub. A run that leaves the unit out takes out what an earlier
  # run wrote, as it does for a member who left the group.
  if [ "$plug_no_ad" = 1 ]; then
    plugin_dropins_clear "$user" "$plug_home" "$id"
  else
    plugin_dropins_write "$user"
  fi
  # The fetch-only timer follows the upstream alone, whether the adapter
  # host's unit stands or not: a run that names none takes out a timer an
  # earlier run left standing, so none wakes every 15 minutes on a host with
  # nothing to fetch.
  if [ -z "$plug_up" ] && plugin_units_do is-enabled --quiet "tehas-af-$id.timer"; then
    plugin_units_do disable --now "tehas-af-$id.timer" ||
      die "could not take the fetch-only timer of the instance $id out"
  fi
  plugin_read_on "$user"
  plugin_prove op "$id" || rc=$?
  [ "$rc" != 1 ] || unproven=1
  # A unit that did not start and has no proof of its own: the operator's
  # socket, the fetch-only run and its timer.
  for unit in "${!plug_said[@]}"; do
    case $unit in tehas-ad-* | tehas-op-*.service) continue ;; esac
    if [ "$(unit_show "$unit" -p ActiveState)" = ActiveState=active ]; then
      [ -n "${plug_stale[$unit]:-}" ] || continue
      unproven=1
      plug_down+="${plug_down:+; }$unit is up as it was before its unit changed: it did not restart, as systemd says above"
      continue
    fi
    if [[ $unit == tehas-op-* ]] && [ "$plug_on" = off ]; then
      echo "bootstrap: $unit did not start; plugins are off, so nothing waits for it"
      continue
    fi
    unproven=1
    plug_down+="${plug_down:+; }$unit did not start, as systemd says above"
  done
  if [ "$rc" = 2 ] || [ -n "$plug_fewer" ]; then
    unit=tehas-op-$id.service
    help=$plugin_nesting
    systemd-detect-virt --container --quiet || help="This is no container: journalctl -u $unit says what stands in the way; put that right, then run this again."
    if [ "$plug_on" != off ]; then
      unproven=1
      [ "$rc" != 2 ] || plug_note="no plugin runs on this host, as it does not give $unit the fences its unit names (journalctl -u $unit has the line)${plug_fewer:+; }"
      plug_note+="$plug_fewer. $help"
      case $rc:$plug_on in
        2:on) plug_note+=" The other way is to run without plugins, with TEHAS_PLUGIN off" ;;
        *:unsure) plug_note+=" Plugins count as on here, as root cannot tell for certain from $plug_path/instance.env" ;;
      esac
    else
      [ "$rc" != 2 ] || plug_note="this host does not give $unit the fences its unit names, so it does not run; plugins are off, so nothing waits for it${plug_fewer:+; }"
      plug_note+="$plug_fewer. $help"
    fi
  fi
  # The note says the way out already where there is one.
  [ -z "$plug_refused" ] || [ -n "$plug_note" ] || plug_down+=". $plugin_nesting"
  if [ "$unproven" = 1 ]; then
    plug_unproven=$plug_down${plug_down:+${plug_note:+; }}$plug_note
  fi
  if [ "$plug_no_ad" = 1 ]; then
    echo "bootstrap: plugin part done for the instance $id ($plug_path): tehas-op-$id and tehas-af-$id, their units, and the rule $want; no repository was named and none stands on an installed unit, so the adapter host unit and the callers' drop ins were left out and no call of this instance reaches the code host. To add them: run sudo ./bootstrap.sh plugins $user --repo <owner/name>, the TEHAS_REPO of the instance's settings"
  else
    [ -n "$plug_unproven" ] || echo "bootstrap: plugin part done for the instance $id ($plug_path): tehas-ad-$id and tehas-op-$id, their units, and the rule $want"
    echo "bootstrap: $user's dispatcher, cycles, MCP server and plugin gate reach the adapter host only once $user's user manager has the group tehas-$id, after a reboot or with no program of $user's left running and a new login, and after a daemon-reload of $user's user manager and a restart of those units"
    echo "bootstrap: after that login, $user starts the dispatcher with systemctl --user enable --now tehas-dispatch.timer tehas-dispatch.path"
  fi
}"##;

/// `plugin_record` as read at the tag, the record `plugin_apply`
/// writes outside the plans.
const BOOTSTRAP_PLUGIN_RECORD: &str = r##"plugin_record() { # <id> <path>
  local new=$plugin_records/.$1.new
  printf '%s\n' "$2" >"$new" || die "could not write $new"
  chmod 644 "$new" || die "could not set the mode of $new"
  mv -f "$new" "$plugin_records/$1" || die "could not write $plugin_records/$1"
}"##;

/// `plugin_units_do` as read at the tag: the one door through
/// which `plugin_apply` reaches the system manager.
const BOOTSTRAP_PLUGIN_UNITS_DO: &str = r##"plugin_units_do() {
  local words=1 unit name wait=()
  case "$1 ${2:-}" in "is-enabled --quiet" | "enable --now" | "disable --now") words=2 ;; "reset-failed "?* | "try-restart "?*) ;; "start "?*) wait=(timeout 10) ;; *) return 2 ;; esac
  # The id has the shape every instance id has, so no glob or empty id makes
  # a unit name that matches units of other instances.
  [[ $plug_id =~ ^[0-9a-f]{8}$ ]] && [ "$#" -gt "$words" ] || return 2
  for unit in "${@:words+1}"; do
    for name in "${plugin_unit_names[@]}"; do
      [ "$unit" != "tehas-${name%%.*}-$plug_id.${name#*.}" ] || continue 2
    done
    return 2
  done
  plug_words=$("${wait[@]}" systemctl "$@" 2>&1)
}"##;

/// `plugin_dropins_write` as read at the tag.
const BOOTSTRAP_PLUGIN_DROPINS_WRITE: &str = r##"plugin_dropins_write() { # <user>
  local user=$1 u files=() script mark out
  for u in "${plugin_callers[@]}"; do files+=("$(plugin_dropin "$plug_home" "$u")"); done
  files+=("$(plugin_login_file "$plug_home")")
  mark=$(plugin_mark 0)
  mark=${mark%0 }
  script=$(
    cat <<'EOF'
umask 022
t=$1
lt=$2
g=$3
shift 3
n=$#
i=0
for f; do
  i=$((i + 1))
  # The last file is the login user's, written from its own text.
  if [ "$i" = "$n" ]; then text=$lt; else text=$t; fi
  printf "%s\n" "$text" | cmp -s - "$f" 2>/dev/null && continue
  if [ -e "$f" ] || [ -L "$f" ]; then
    [ -f "$f" ] && [ ! -L "$f" ] || { echo "$f"; exit 3; }
    case $(head -c 4097 -- "$f" | head -n 1) in
      "$g"[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]" "*) ;;
      *) echo "$f"; exit 3 ;;
    esac
  fi
  mkdir -p -- "${f%/*}" && printf "%s\n" "$text" >"$f.new" && mv -f -- "$f.new" "$f" || exit 1
done
EOF
  )
  out=$(plugin_as "$user" "$script" "$(plugin_dropin_text "$plug_id" "$plug_path")" "$(plugin_login_text "$plug_id" "$plug_path")" "$mark" "${files[@]}") ||
    die "could not write the drop ins of $user as $user${out:+: $out is there and was not written by bootstrap.sh, so it was left as it is}${plug_down:+. And $plug_down}"
}"##;

/// `plugin_dropins_clear` as read at the tag.
const BOOTSTRAP_PLUGIN_DROPINS_CLEAR: &str = r##"plugin_dropins_clear() { # <user> <home> <id>
  local user=$1 u files=() out mark script line removed=0
  for u in "${plugin_callers[@]}"; do files+=("$(plugin_dropin "$2" "$u")"); done
  files+=("$(plugin_login_file "$2")")
  mark=$(plugin_mark 0)
  mark=${mark%0 }
  script=$(
    cat <<'EOF'
m=$1
g=$2
shift 2
for f; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -f "$f" ] && [ ! -L "$f" ]; then
    case $(head -c 4097 -- "$f" | head -n 1) in
      "$m"*) rm -f -- "$f" 2>/dev/null && echo "- $f" && continue ;;
      "$g"[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]" "*) continue ;;
    esac
  fi
  echo "+ $f"
done
EOF
  )
  if ! out=$(plugin_as "$user" "$script" "$(plugin_mark "$3")" "$mark" "${files[@]}"); then
    echo "bootstrap: could not clear the drop ins of $user as $user; remove by hand, as $user, each tehas-adapter.conf in ${plugin_callers[*]/%/.d} under ~/.config/systemd/user of $user that names $plugin_var/$3/sock, then a daemon-reload of $user's user manager"
    return 0
  fi
  while IFS= read -r line; do
    case $line in
      "- "*) removed=1 ;;
      "+ "*) echo "bootstrap: left ${line#+ } of $user: bootstrap.sh did not write it for the instance $3, or $user cannot remove it; remove it as $user if it names $plugin_var/$3/sock" ;;
    esac
  done <<<"$out"
  [ "$removed" = 0 ] ||
    echo "bootstrap: removed the drop ins tehas-adapter.conf and the adapter socket file adapter-sock.env of the instance $3 from ~/.config/systemd/user and ~/.config/tehas of $user; a daemon-reload of $user's user manager and a restart of its dispatcher, cycles, MCP server and plugin gate are $user's to do; a login shell of $user that is open keeps the old socket directory until its next login"
}"##;

/// Every vendored file the vendored bootstrap.sh sources or runs, by path
/// beside the tag and SHA-256 read from the bytes vendored at the kit's
/// tag, the one `pinned_tag()` reads from the PIN. The law below pins
/// nine functions of the root part,
/// but the script runs more than those spans: a top level definition can
/// shadow `id`, the `case` dispatch can run steps beside `do_root`, and
/// helpers the pinned guards call, like `group_of`, `passwd_of`,
/// `slice_loaded` and `plugin_plan`, stand outside them. The script also
/// sources host/versions.env at top level before the dispatch, root mode
/// included, so a shell function put there runs beside the root part too:
/// the pin reaches past the script itself to every vendored file it
/// sources or runs, one digest per file. The law checks each digest
/// against the file's MANIFEST line and against this table, and its scan
/// fails on any line of the script that sources or runs a file under the
/// script's root which is named in neither this table nor the outside
/// list below, so the set cannot be widened quietly at a later tag.
const BOOTSTRAP_PINS: &[(&str, &str)] = &[
    (
        "bootstrap.sh",
        "519e7fa15cd4308e16d1cfb48b48ec397ef4c5eb862b1bc4cbc9e36b2dc36c6d",
    ),
    (
        "host/versions.env",
        "cb2928ad77950746ebf5de5db640d1937f3170247caa58852dfdbc4b814cacf4",
    ),
];

/// The files the scan finds sourced or run under the script's root that
/// the pull does not vendor, so no digest can pin them: `lib/paths.sh`,
/// sourced by the user part's `home_paths`, and `lib/config.sh`, sourced
/// by `instance_rukas`, both read from the release tree the installer
/// unpacked; and pi-rukas's own `install.sh`, run from its clone under
/// the tehas home. What else the script reads or runs from outside the
/// vendored files stays outside this law too, named in its doc: the
/// release tree's own `install.sh`, which runs the script, the release's
/// `libexec/console`, the slice and plugin unit files and
/// `host/login/tehas` the root part copies from the release tree, the
/// `host/npm` pin trees, the fetched installers of the user part, and
/// `/etc/os-release`, which the script sources under the name the
/// environment or `/etc` gives it. None of it is pinned by a byte here;
/// all of it is left to the rc chain run on a real host
/// (tehas-app/tehas-industry#2505). A scanned file that is named in
/// neither this list nor the pins above fails the law by its line.
const BOOTSTRAP_OUTSIDE: &[(&str, &str)] = &[
    (
        "lib/paths.sh",
        "sourced by home_paths, from the release tree",
    ),
    (
        "lib/config.sh",
        "sourced by instance_rukas, from the release tree",
    ),
    ("build.sh", "pi-rukas's own build, run from its clone"),
];

/// The installer the create runs prepares the host with the release's
/// own `bootstrap.sh root <user>`, on every run and so again on a host
/// the first run already prepared: a rerun at its tag converges to the
/// state the claim names: the user, its groups, the package set
/// installed, lingering on, the units enabled. The skipped steps are the
/// proof of the vendored bytes of the real script at the pinned tag, no
/// stub: the user is made only when `id` says it is missing, the
/// cgroup-driver step returns at once when Docker already uses the
/// systemd driver, the slice is skipped whole when its three files equal
/// what is installed and systemd has read them, and the plugin part makes
/// each group, user, directory, unit, rule and drop in only when that
/// result is not yet in place, each guard read inside the function that
/// owns the step it guards and standing before it. A rerun also starts a
/// plugin service that failed, or that does not run though its program is
/// there, leaves one that a person stopped, and then reads the running
/// services: where one does not serve with its protections it ends 1, with
/// everything written. The redo steps run on
/// every rerun, and they redo rather than preserve: `apt-get update`
/// refreshes the package lists on every run, and `apt-get install` of the
/// one package set may upgrade a package once a newer candidate appears,
/// each tried once more after a pause when its download broke;
/// `usermod -aG docker` keeps a member a member; `loginctl enable-linger`
/// and `systemctl enable --now docker` are the same commands again. They
/// are the same end the first run reaches at that moment, so the rerun
/// converges on the state the claim names. The script is pinned below
/// with every vendored file it sources or runs, by SHA-256, the whole
/// file each, because the script runs code outside every function span a
/// rerun answers in and beside every file it sources; the table of those
/// files and the scan that keeps it closed stand with the pins. The rest
/// of what the script sources or runs is not vendored, named in the
/// outside list, and left to the rc chain run on a real host
/// (tehas-app/tehas-industry#2505). Each function span is still read,
/// header to closing brace, so the law says which guard holds which step
/// and in what order. A second definition of a pinned function fails the
/// law by name, because bash runs the last definition and not the first
/// (tehas-app/tehas-industry#2701).
#[test]
fn the_vendored_bootstrap_root_part_run_again_at_its_tag_converges() {
    let tag = pinned_tag();
    let manifest = include_str!("../../../../vendor/tehas/MANIFEST");
    // The MANIFEST must carry the PIN's own line: a tag pull writes it
    // as its `tag` line, a commit pull of this line as its `commit`
    // line, so the folder, the PIN and this law's machine name one
    // world in every form the pull step takes.
    let pin = include_str!("../../../../vendor/tehas/PIN").trim();
    let tag_line = format!("tag {pin}");
    assert!(
        manifest.lines().any(|l| l == pin || l == tag_line),
        "the vendored bootstrap.sh is the pinned world's: the PIN says \
         {pin:?} and the MANIFEST carries neither that line nor its tag line"
    );
    let bootstrap = include_str!("../../../../vendor/tehas/bootstrap.sh");
    // Every function the root part runs that changes the host, pinned
    // whole: a later pull that moves a guard, deadens one, or sets a
    // step down beside one changes these bytes and must be read again
    // before the claims below are made of the root part. A second header
    // for any of them fails here by name, since the script would run that
    // later definition while the pin read the first.
    for (name, read) in [
        ("do_root", BOOTSTRAP_DO_ROOT),
        ("docker_group_services", BOOTSTRAP_DOCKER_GROUP_SERVICES),
        ("docker_systemd_driver", BOOTSTRAP_DOCKER_SYSTEMD_DRIVER),
        ("slice_install", BOOTSTRAP_SLICE_INSTALL),
        ("plugin_apply", BOOTSTRAP_PLUGIN_APPLY),
        ("plugin_record", BOOTSTRAP_PLUGIN_RECORD),
        ("plugin_units_do", BOOTSTRAP_PLUGIN_UNITS_DO),
        ("plugin_dropins_write", BOOTSTRAP_PLUGIN_DROPINS_WRITE),
        ("plugin_dropins_clear", BOOTSTRAP_PLUGIN_DROPINS_CLEAR),
    ] {
        let span = bootstrap_fn(bootstrap, name);
        assert!(
            span == read,
            "the root part of the vendored bootstrap changed at {tag}: \
             {name} differs from the bytes read at the tag and must be \
             read again for a rerun to converge"
        );
    }
    // Every vendored file the script sources or runs, hashed as the pull
    // hashed it: the code outside the spans above, the top level
    // definitions, the helpers the guards call, the dispatch that runs
    // the root part, and the shell that host/versions.env can put beside
    // them at top level, is one digest per file here. Any byte of any of
    // them changed at a new tag fails and asks for a new reading, not
    // only a change inside a pinned function.
    for (path, bytes) in [
        ("bootstrap.sh", bootstrap.as_bytes()),
        (
            "host/versions.env",
            include_bytes!("../../../../vendor/tehas/host/versions.env").as_slice(),
        ),
    ] {
        let digest = common::sha256_hex(bytes);
        assert!(
            manifest
                .lines()
                .any(|l| l == format!("file {digest} {path}")),
            "the vendored {path} differs from its MANIFEST line, which \
             hashed it {digest}: the folder was edited by hand or the pull went wrong"
        );
        let pinned = BOOTSTRAP_PINS
            .iter()
            .find(|(pinned_path, _)| *pinned_path == path)
            .unwrap_or_else(|| panic!("the law holds no digest for vendor/tehas/{path}"));
        assert!(
            digest == pinned.1,
            "vendor/tehas/{path} changed at {tag}: the whole file differs \
             from the bytes read at the tag and must be read again for a \
             rerun to converge"
        );
    }
    // The closure check: no line of the script may source or run a file
    // under its root that the law neither pins above nor leaves outside
    // by name. A later tag that moves code the root part runs into a
    // file the table does not reach fails here, by that line, until the
    // file is read and pinned or named outside.
    for (line, text, file) in bootstrap_sourced(bootstrap) {
        let pinned = BOOTSTRAP_PINS.iter().any(|(p, _)| p == &file);
        let outside = BOOTSTRAP_OUTSIDE.iter().any(|(p, _)| p == &file);
        assert!(
            pinned || outside,
            "the vendored bootstrap.sh sources or runs {file} on line \
             {line}: {text:?} names a file that is in neither the pinned \
             files nor the outside list, so the root part runs code the \
             law has not read"
        );
    }
    let root = bootstrap_fn(bootstrap, "do_root");
    let driver = bootstrap_fn(bootstrap, "docker_systemd_driver");
    let slice = bootstrap_fn(bootstrap, "slice_install");
    let apply = bootstrap_fn(bootstrap, "plugin_apply");
    let dropins = bootstrap_fn(bootstrap, "plugin_dropins_write");
    // The user is made only when `id` says it is missing: a rerun takes
    // the account as it is.
    guarded(
        root,
        r#"if ! id "$user" >/dev/null 2>&1; then"#,
        r#"useradd -m -s /bin/bash "$user""#,
        "the root part would make the user again on a rerun",
    );
    // The packages: one list, installed by the command that ends with
    // the same set present when they already are, and the four other
    // steps of the root part that a rerun takes again to the same end.
    for step in [
        "apt-get update -qq",
        r#"apt-get install -y -qq "${packages[@]}""#,
        r#"usermod -aG docker "$user""#,
        r#"loginctl enable-linger "$user""#,
        "systemctl enable --now docker",
    ] {
        within(
            root,
            step,
            &format!("the root part no longer redoes {step} to the same end"),
        );
    }
    // The plugin part plans before anything changes and then applies,
    // inside the root part.
    let (planned, applied) = (
        root.find(r#"plugin_plan "$user""#)
            .expect("the root part plans"),
        root.find(r#"plugin_apply "$user""#)
            .expect("the root part applies"),
    );
    assert!(
        planned < applied,
        "the root part applies before it plans: {tag}"
    );
    // The cgroup driver: the step returns at once when Docker already
    // runs on the systemd driver, so daemon.json is written and Docker
    // restarted only by a run that still owes the change.
    guarded(
        driver,
        r#"[ "$driver" != systemd ] && [ "$version" = 2 ] || return 0"#,
        r#"install -m 644 "$tmp" "$daemon_json""#,
        "the cgroup-driver step writes daemon.json before it asks",
    );
    guarded(
        driver,
        r#"[ "$driver" != systemd ] && [ "$version" = 2 ] || return 0"#,
        "systemctl restart docker",
        "the cgroup-driver step restarts Docker before it asks",
    );
    // The slice: all three files are compared with what is installed,
    // and when all equal and systemd has read them the part returns
    // without writing, reloading or starting anything.
    within(
        slice,
        r#"if [ ! -f "$to" ] || ! cmp -s "${part%% *}" "$to"; then all_equal=no; break; fi"#,
        "the slice part no longer compares its three files with what is installed",
    );
    for (step, why) in [
        (
            r#"install -D -m 644 "${part%% *}" "${part##* }""#,
            "the slice writes a file again before it asks whether it is in place",
        ),
        (
            "systemctl daemon-reload",
            "the slice reloads the manager again before it asks whether it is in place",
        ),
        (
            "systemctl start tehas.slice",
            "the slice starts the slice again before it asks whether it is in place",
        ),
    ] {
        guarded(
            slice,
            r#"if [ "$all_equal" = yes ] && slice_loaded; then"#,
            step,
            why,
        );
    }
    // The instance's group and its two system users: made only when the
    // account or the group is not there yet, and the login user joins
    // the group only when it is not already one of its members.
    guarded(
        apply,
        r#"[ -n "$(group_of "tehas-$id")" ] ||"#,
        r#"groupadd --system "tehas-$id""#,
        "the instance's group is made without asking whether it is there",
    );
    guarded(
        apply,
        r#"[ -n "$(passwd_of "tehas-$role-$id")" ] ||"#,
        "useradd --system",
        "a plugin user is made without asking whether it is there",
    );
    guarded(
        apply,
        r#"*",$user,"*) ;;"#,
        r#"usermod -aG "tehas-$id" "$user""#,
        "the login user is added to the instance's group again without asking",
    );
    // The instance's folders: made once, and given their owner and mode
    // only when what stands there differs from the plan.
    guarded(
        apply,
        r#"[ -d "$d" ] ||"#,
        r#"mkdir -m 700 "$d""#,
        "a plugin folder is made without asking whether it is there",
    );
    guarded(
        apply,
        r#"[ "${o% *}" = "$uid $gid" ] ||"#,
        r#"chown "$owner:$group" "$d""#,
        "a plugin folder is owned again without asking what it is",
    );
    guarded(
        apply,
        r#"[ "${o##* }" = "$mode" ] ||"#,
        r#"chmod "00$mode" "$d""#,
        "a plugin folder is set again without asking what it is",
    );
    // The units and the sudoers rule: each written only when its text
    // differs from what the template renders, the manager reloaded and
    // the units enabled only by a run that wrote something or finds a
    // unit not enabled.
    guarded(
        apply,
        r#"cmp -s "$tmp" "$want" && continue"#,
        r#"install -D -m 644 "$tmp" "$want""#,
        "a unit is written without asking whether its text differs",
    );
    guarded(
        apply,
        r#"if ! cmp -s "$tmp" "$want"; then"#,
        r#"install -D -m 440 "$tmp" "$want""#,
        "the sudoers rule is written without asking whether it says this",
    );
    guarded(
        apply,
        r#"plugin_units_do is-enabled --quiet "$unit" || changed=1"#,
        r#"if [ "$changed" = 1 ]; then"#,
        "the manager is reloaded and the units enabled without asking what is enabled",
    );
    // The fetch timer of an instance that names no upstream: taken out only
    // where it is still enabled, so the run after it finds nothing to do.
    guarded(
        apply,
        r#"if [ -z "$plug_up" ] && plugin_units_do is-enabled --quiet "tehas-af-$id.timer"; then"#,
        r#"plugin_units_do disable --now "tehas-af-$id.timer""#,
        "the fetch timer is taken out without asking whether it is enabled",
    );
    // The caller drop ins and the login user's socket file: each written
    // only when its own text differs (the last file of the list is the
    // login user's, written from its own text), and put in place by one
    // rename, so a rerun leaves each file standing untouched.
    guarded(
        dropins,
        r#"printf "%s\n" "$text" | cmp -s - "$f" 2>/dev/null && continue"#,
        r#"mv -f -- "$f.new" "$f""#,
        "a drop in is written again without asking whether it says this",
    );
}

/// The span of the shell function `name` in `script`: its `name() {`
/// header line to the first line that closes it, a `}` at column 0. The
/// bytes of the function, found by its header and never by a line
/// number, so the pins read wherever the function stands in the file.
/// The script must define `name` exactly once: bash runs the last
/// definition of a function, so a second header at column 0 fails the
/// law by name rather than pinning the copy the script will not run.
fn bootstrap_fn<'t>(script: &'t str, name: &str) -> &'t str {
    let header = format!("{name}() {{");
    let definitions = script
        .lines()
        .filter(|line| line.starts_with(&header))
        .count();
    if definitions != 1 {
        panic!(
            "the vendored bootstrap.sh defines {name} {definitions} times: bash runs the \
             last definition, so a later tag cannot hide a second one behind a pinned first"
        );
    }
    let mut start: Option<usize> = None;
    let mut end: Option<usize> = None;
    let mut offset = 0;
    for line in script.split_inclusive('\n') {
        match start {
            None => {
                if line.starts_with(&header) {
                    start = Some(offset);
                }
            }
            Some(_) => {
                if line == "}" || line == "}\n" {
                    end = Some(offset + line.len());
                    break;
                }
            }
        }
        offset += line.len();
    }
    let (Some(start), Some(end)) = (start, end) else {
        panic!("the vendored bootstrap.sh holds no function {name}() closed by a }} at column 0");
    };
    // The closing line's own newline is not part of the span.
    script[start..end]
        .strip_suffix('\n')
        .unwrap_or(&script[start..end])
}

/// The files the vendored script sources or runs under its own root, as
/// the closure check reads them. A line is scanned when it uses `.`,
/// `source`, `bash` or `sh` as a command word, when `runuser` carries a
/// root path, or when it runs a path by its relative name (`./...`);
/// comment lines are not scanned. Each finding is the 1-based line
/// number, the line's text, and the file it names, made relative to the
/// root and stripped of its quotes and redirections. A path held in a
/// variable other than `root`, like `$os_release` or `$dl`, names the
/// host's own file or a download, not a file under the root, and is no
/// finding here. Each file is reported once, at its first line.
fn bootstrap_sourced(script: &str) -> Vec<(usize, String, String)> {
    let mut found: Vec<(usize, String, String)> = Vec::new();
    for (number, raw) in script.lines().enumerate() {
        let text = raw.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        let command_word = words.iter().any(|w| {
            matches!(*w, "." | "source" | "bash" | "sh")
                || ["$(.", "$(source", "$(bash", "$(sh"].contains(w)
        });
        let runs_under_root =
            words.contains(&"runuser") && (text.contains("$root/") || text.contains("${root}/"));
        let runs_relative = words.iter().any(|w| {
            w.trim_start_matches(['>', '<', '"', '\''])
                .starts_with("./")
        });
        if !(command_word || runs_under_root || runs_relative) {
            continue;
        }
        for word in &words {
            let word = word.trim_start_matches(['>', '<', '"', '\'']);
            let named = ["$root/", "${root}/"]
                .iter()
                .find_map(|prefix| word.strip_prefix(*prefix))
                .or_else(|| word.strip_prefix("./").filter(|rest| !rest.contains('$')));
            if let Some(named) = named {
                let file: String = named
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
                    .collect();
                if !file.is_empty() && !found.iter().any(|(_, _, f)| f == &file) {
                    found.push((number + 1, text.to_string(), file));
                }
            }
        }
    }
    found
}

/// The step lies in `span`, and its guard lies in the same span before
/// it: the guard holds the step, it does not merely share the file
/// with it.
fn guarded(span: &str, guard: &str, step: &str, why: &str) {
    let (Some(guard), Some(step)) = (span.find(guard), span.find(step)) else {
        panic!(
            "{why}: guard {guard:?} and step {step:?} do not both lie in the function that owns them"
        );
    };
    assert!(guard < step, "{why}: the step stands before its guard");
}

/// The step lies in `span`: a redo the law reads inside its own
/// function.
fn within(span: &str, step: &str, why: &str) {
    assert!(
        span.contains(step),
        "{why}: {step:?} is not in the function that owns it"
    );
}

// --- The create's release directory (#2664) ---------------------------------

/// The fresh release directory the machine's `mktemp` makes for the
/// installer: the name of the template's answer, letters and digits where
/// the template holds its `X`s.
const RELEASE_WORK: &str = "/root/tehas-release.t7Hq2Nxv4P";

/// Where the release's files land in it: the name of the run's folder,
/// kept by the push.
const RELEASE_FOLDER: &str = "/root/tehas-release.t7Hq2Nxv4P/tehas-release";

/// The fresh staging directory the machine's `mktemp` makes for the
/// installer's own unpack: root's at mode 0755 under parents root alone
/// writes, so the factory's login user reaches the tree staged in it and
/// its part of the release's bootstrap runs from there
/// (tehas-app/tehas-industry#2796).
const STAGE_WORK: &str = "/var/lib/tehas-stage.k3Jd9QpX2a";

/// The first call of `calls` matching `what`, and its index.
fn first_call(calls: &[String], what: impl Fn(&String) -> bool) -> (usize, String) {
    calls
        .iter()
        .position(what)
        .map(|i| (i, calls[i].clone()))
        .unwrap_or_else(|| panic!("no call in {calls:#?}"))
}

/// The create pushes the release into a fresh directory that root itself
/// made under root's home, runs the installer from it with `--from`, and
/// removes it after a good install. Nothing rides on a fixed name: a
/// fixed directory under the world-writable `/var/tmp` is one the
/// factory's login user can recreate between root's removal and root's
/// push, and root would then write the release where that user rules.
#[test]
fn the_create_pushes_the_release_into_a_fresh_directory_root_made() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).unwrap();
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.contains("/var/tmp")),
        "the fixed name is gone: {calls:#?}"
    );
    let (made, _) = first_call(&calls, |c| {
        c.contains("mktemp -d /root/tehas-release.XXXXXXXXXX")
    });
    let (checked, _) = first_call(&calls, |c| c.contains("w=$1") && c.contains(RELEASE_WORK));
    let (pushed, push) = first_call(&calls, |c| {
        c.starts_with("port push --recursive ") && c.ends_with(&format!("acme-web{RELEASE_WORK}/"))
    });
    assert!(
        push.ends_with(&format!("acme-web{RELEASE_WORK}/")),
        "{push}"
    );
    let (staged, _) = first_call(&calls, |c| {
        c.contains("mktemp -d /var/lib/tehas-stage.XXXXXXXXXX")
    });
    let (opened, _) = first_call(&calls, |c| {
        c == &format!("port exec acme-web: chmod 755 -- {STAGE_WORK}")
    });
    let (stage_checked, _) = first_call(&calls, |c| c.contains("w=$1") && c.contains(STAGE_WORK));
    let (installed, _) = first_call(&calls, |c| {
        c.contains(&format!(
            "sh {RELEASE_FOLDER}/install --version v2.0.0 --from {RELEASE_FOLDER} tehas"
        ))
    });
    let (removed, _) = first_call(&calls, |c| {
        c == &format!("port exec acme-web: rm -rf -- {RELEASE_WORK}")
    });
    let (stage_removed, _) = first_call(&calls, |c| {
        c == &format!("port exec acme-web: rm -rf -- {STAGE_WORK}")
    });
    assert!(
        made < staged
            && staged < checked
            && checked < pushed
            && pushed < opened
            && opened < stage_checked
            && stage_checked < installed
            && installed < removed
            && removed < stage_removed,
        "made, staged, checked, pushed into, opened, staging checked, installed from, \
         both removed: {calls:#?}"
    );
    assert!(
        calls[removed + 1..]
            .iter()
            .all(|c| !c.contains(RELEASE_WORK)),
        "nothing runs in it after it is gone: {calls:#?}"
    );
    assert!(
        calls[stage_removed + 1..]
            .iter()
            .all(|c| !c.contains(STAGE_WORK)),
        "nothing runs in the staging after it is gone: {calls:#?}"
    );
}

/// A `mktemp` answer that is not a directory of the template's shape is
/// refused before anything is pushed or run: the name it names is not one
/// this run made. A word of the answer that has the template's shape is
/// removed, knowing root made it.
#[test]
fn an_mktemp_answer_outside_the_shape_is_refused_before_any_push() {
    for (said, named) in [
        ("/var/tmp/tehas-release\n", false),
        ("made /root/tehas-release.t7Hq2Nxv4P\n", true),
    ] {
        let d = Dirs::new();
        let fake = fresh_release_machine();
        fake.answers_with("mktemp -d /root/tehas-release", ran(0, said.as_bytes(), ""));
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(
            e.contains("mktemp did not answer with a directory of /root/tehas-release.XXXXXXXXXX"),
            "{said:?}: {e}"
        );
        let calls = fake.calls();
        assert!(
            !calls
                .iter()
                .any(|c| c.starts_with("port push --recursive ") && c.contains(RELEASE_WORK)),
            "{said:?}: nothing is pushed into it: {calls:#?}"
        );
        assert!(
            !calls.iter().any(|c| c.contains("/install --version")),
            "{said:?}: no installer runs: {calls:#?}"
        );
        let removed = calls
            .iter()
            .any(|c| c == &format!("port exec acme-web: rm -rf -- {RELEASE_WORK}"));
        assert_eq!(removed, named, "{said:?}: {calls:#?}");
    }
}

/// The install failing still removes the directory this run made: the
/// name it removes is the one `mktemp` answered, and it goes on the
/// failure path too.
#[test]
fn a_failed_install_still_removes_the_release_directory() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.exits(
        &format!("sh {RELEASE_FOLDER}/install"),
        1,
        "the installer refused",
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(e.contains("install tehas v2.0.0"), "{e}");
    let calls = fake.calls();
    let (installed, _) = first_call(&calls, |c| c.contains("/install --version"));
    let (removed, _) = first_call(&calls, |c| {
        c == &format!("port exec acme-web: rm -rf -- {RELEASE_WORK}")
    });
    // The staging goes too: it is this run's name as much as the release
    // directory's, and the install ending ill does not spare it
    // (tehas-app/tehas-industry#2796).
    let (stage_removed, _) = first_call(&calls, |c| {
        c == &format!("port exec acme-web: rm -rf -- {STAGE_WORK}")
    });
    assert!(installed < removed, "{calls:#?}");
    assert!(removed < stage_removed, "{calls:#?}");
}

/// A `mktemp` answer of the wrong shape for the staging is refused
/// before the installer runs: the name it names is not one this run
/// made. A word of the answer that has the template's shape is removed,
/// knowing root made it, and the release directory this run made is
/// removed with it (tehas-app/tehas-industry#2796).
#[test]
fn an_mktemp_answer_outside_the_staging_shape_is_refused_before_the_installer() {
    for (said, named) in [
        ("/var/tmp/tehas-stage.h7Kd9QpX2a\n", false),
        ("made /var/lib/tehas-stage.k3Jd9QpX2a\n", true),
    ] {
        let d = Dirs::new();
        let fake = fresh_release_machine();
        fake.answers_with(
            "mktemp -d /var/lib/tehas-stage",
            ran(0, said.as_bytes(), ""),
        );
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert!(
            e.contains("mktemp did not answer with a directory of /var/lib/tehas-stage.XXXXXXXXXX"),
            "{said:?}: {e}"
        );
        let calls = fake.calls();
        assert!(
            !calls.iter().any(|c| c.contains("/install --version")),
            "{said:?}: no installer runs: {calls:#?}"
        );
        let removed = calls
            .iter()
            .any(|c| c == &format!("port exec acme-web: rm -rf -- {STAGE_WORK}"));
        assert_eq!(removed, named, "{said:?}: {calls:#?}");
        assert!(
            calls
                .iter()
                .any(|c| c == &format!("port exec acme-web: rm -rf -- {RELEASE_WORK}")),
            "{said:?}: the release directory this run made is removed: {calls:#?}"
        );
    }
}

/// The staging that is not root's open to the machine stops the create
/// before the installer runs: a tree the factory's login user cannot
/// reach would die in the user part of the release's bootstrap, and a
/// tree written by another hand is nobody's to run
/// (tehas-app/tehas-industry#2796).
#[test]
fn a_staging_directory_not_open_to_the_machine_stops_the_create_before_the_installer() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.exits(
        &format!("sh -c {} sh {STAGE_WORK} /var/lib /var /", STAGE_SH),
        1,
        "is not a directory of root's open to the machine",
    );
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains("check the staging directory is root's open to the machine"),
        "{e}"
    );
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.contains("/install --version")),
        "no installer runs from a refused staging: {calls:#?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c == &format!("port exec acme-web: rm -rf -- {RELEASE_WORK}")),
        "the release directory is removed: {calls:#?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c == &format!("port exec acme-web: rm -rf -- {STAGE_WORK}")),
        "the refused staging is removed: {calls:#?}"
    );
}

/// A release directory, or a parent of it, that the check of the work
/// directory refuses stops the create before anything is pushed into it
/// or run from it, and the directory is removed.
#[test]
fn a_release_directory_not_root_s_alone_stops_the_create_before_the_push() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    fake.exits("sh -c w=", 1, "is not a directory of root's alone");
    let e = run_create(&fake, &d, &d.release()).unwrap_err();
    assert!(
        e.contains("check the release directory and its parents are root's alone"),
        "{e}"
    );
    let calls = fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("port push --recursive ") && c.contains(RELEASE_WORK)),
        "nothing is pushed into the refused directory: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("/install --version")),
        "no installer runs from it: {calls:#?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c == &format!("port exec acme-web: rm -rf -- {RELEASE_WORK}")),
        "the refused directory is removed: {calls:#?}"
    );
}

// --- The manager restart after the installer on a create (#2682) -------------

/// The machine's answer to the question of its factory user's systemd
/// manager, as the unit of the tests' user names it.
const MANAGER: &str = "user@1001.service";

/// Root's look for the cycles that run.
const CYCLES: &str = "find /sys/fs/cgroup ";

/// What that look finds where the units `cycles` run.
fn look(cycles: &[&str]) -> Ran {
    let mut found = "/sys/fs/cgroup/init.scope\n".to_owned();
    for unit in cycles {
        found += &format!("/sys/fs/cgroup/user.slice/{unit}\n");
    }
    ran(0, found.as_bytes(), "")
}

/// A machine whose factory user's manager runs with the groups `groups`,
/// the factory's instance recorded and its group's gid 2002, as the plugins
/// part leaves them.
fn manager_at(f: &Fake, groups: &str) {
    let id = "1a2b3c4d";
    let records = "/etc/tehas/instances";
    for (asked, said) in [
        (
            format!("systemctl show -p MainPID --value {MANAGER}"),
            "4242\n".to_owned(),
        ),
        (format!("ls -1 -- {records}"), format!("{id}\n")),
        (
            format!("cat -- {records}/{id}"),
            format!("{}\n", provision::create::instance_on_machine("tehas")),
        ),
        (
            format!("getent group tehas-{id}"),
            format!("tehas-{id}:x:2002:tehas\n"),
        ),
        (
            "cat -- /proc/4242/status".to_owned(),
            format!("Name: systemd\nGroups:\t{groups}\n"),
        ),
    ] {
        f.answers_with(&asked, ran(0, said.as_bytes(), ""));
    }
}

/// With the word open, a create on the path whose manager runs restarts
/// it after the release's installer and before `tehas setup`: the user
/// units take their groups when the manager starts them, and a manager
/// that started before the installer put the factory's user in the
/// instance group leaves them all outside it. The question and the
/// restart each name the unit of the factory user's own manager, and
/// one restart runs.
#[test]
fn on_the_path_a_create_restarts_the_factory_users_manager_after_the_root_step() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    manager_at(&fake, "1001");
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    let at = |part: &str| call_at(&calls, part);
    let installed = at(&installer());
    let asked = at(&format!("systemctl show -p MainPID --value {MANAGER}"));
    let restart = at(&format!("systemctl restart {MANAGER}"));
    let setup = at("/bin/tehas setup ");
    // The installer found no instance yet: the plugins part makes its
    // group, and a restart before it leaves the manager outside.
    let plugins = at("bootstrap.sh plugins tehas");
    assert!(
        installed < plugins && plugins < asked && asked < restart && restart < setup,
        "{calls:#?}"
    );
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.contains(&format!("systemctl restart {MANAGER}")))
            .count(),
        1,
        "exactly one restart: {calls:#?}"
    );
}

/// With the word open, a create on the path whose manager does not run
/// asks the question and restarts nothing: a unit takes its groups when
/// it starts, and a create starts no manager. An inactive unit answers with
/// the pid 0, and one the machine does not know with nothing.
#[test]
fn on_the_path_a_create_leaves_a_manager_that_does_not_run_alone() {
    for said in ["0\n", "\n"] {
        let d = Dirs::new();
        let (fake, s) = on_the_key_path(&d);
        *fake.words.borrow_mut() = Some(upstream_open());
        let asked = format!("systemctl show -p MainPID --value {MANAGER}");
        fake.answers_with(&asked, ran(0, said.as_bytes(), ""));
        run_create(&fake, &d, &s).unwrap();
        let calls = fake.calls();
        assert!(
            calls.iter().any(|c| c.contains(&asked)),
            "the question was asked: {calls:#?}"
        );
        assert!(
            !calls
                .iter()
                .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
            "{said:?} is no running manager to restart: {calls:#?}"
        );
    }
}

/// With the word open but no upstream named (the factory's release does
/// not take it), a create runs no question of the manager at all: neither
/// the question of its state nor of its main pid, and no restart, even
/// where the very same machine would answer that the manager runs. The
/// release's installer it does get runs as before. The on-path arm of the
/// same question shows what the off-path one is held from: with the
/// upstream named and the manager answering `active`, the restart runs.
#[test]
fn with_no_upstream_named_a_create_asks_nothing_of_the_manager() {
    let d = Dirs::new();
    let fake = running_factory();
    publish_checked(&fake);
    let mut s = beside(&d, named_listener());
    s.factories.get_mut("acme-web").unwrap().tag = "v2.0.0".to_owned();
    *fake.words.borrow_mut() = Some(upstream_open());
    manager_at(&fake, "1001");
    run_create(&fake, &d, &s).unwrap();
    let calls = fake.calls();
    assert!(
        calls.iter().any(|c| c.contains(&installer())),
        "the release's installer still runs: {calls:#?}"
    );
    for part in [
        "systemctl is-active",
        "systemctl show -p MainPID",
        &format!("systemctl restart {MANAGER}"),
    ] {
        assert!(
            !calls.iter().any(|c| c.contains(part)),
            "{part} in {calls:#?}"
        );
    }
    // The same machine with the upstream named and the manager answering
    // `active` gets the restart: the step is the path's, not the machine's.
    let d2 = Dirs::new();
    let (on_path, s) = on_the_key_path(&d2);
    *on_path.words.borrow_mut() = Some(upstream_open());
    manager_at(&on_path, "1001");
    run_create(&on_path, &d2, &s).unwrap();
    let calls = on_path.calls();
    assert!(
        calls
            .iter()
            .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
        "the path gets the restart: {calls:#?}"
    );
}

/// A restart that fails stops the create with the machine's own words,
/// naming the unit: as the root step's other failures do, before `tehas
/// setup` has taken the new files, and the kept client files go back.
#[test]
fn a_failed_manager_restart_stops_the_create_naming_the_unit() {
    let d = Dirs::new();
    let (fake, s) = on_the_key_path(&d);
    *fake.words.borrow_mut() = Some(upstream_open());
    manager_at(&fake, "1001");
    fake.exits(&format!("systemctl restart {MANAGER}"), 1, "refused");
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(e.contains(MANAGER), "{e}");
    assert!(e.contains("refused"), "{e}");
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.contains("/bin/tehas setup ")),
        "setup never ran: {calls:#?}"
    );
}

// --- The road's three calls: the group, the App's facts, the mint (I-P18b) ---

/// The kit words with the login's word open beside the upstream's.
fn login_open() -> Vec<&'static str> {
    let mut words = upstream_open();
    words.push(ADAPTER_UPSTREAM_LOGIN);
    words
}

/// The block the push writes when the login's word stands open too: the
/// five lines under the comment that names the login, and the size's
/// line after it.
const LOGIN_BLOCK: &str = "# Set by industry: the gateway's adapter listener, its pins, the client certificate and the login its tokens act as.\n\
     TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
     TEHAS_ADAPTER_UPSTREAM_SPKI=\"1111111111111111111111111111111111111111111111111111111111111111 \
     2222222222222222222222222222222222222222222222222222222222222222\"\n\
     TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
     TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n\
     TEHAS_BOT_LOGIN=\"acme-industry[bot]\"\n\
     # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n";

/// A fresh release machine for a refusal of the road, held to `words`
/// and answered from `s`'s rows, the release published beside: the law
/// runs it itself, so its calls hold only this run's.
fn road_fake(s: &settings::Settings, words: Vec<&'static str>) -> Fake {
    let fake = fresh_release_machine();
    let tag = s.factories["acme-web"].tag.clone();
    publish_signed(&fake, &tag);
    *fake.words.borrow_mut() = Some(words);
    fake
}

/// The five lines, and the login of the App's own answer after the four,
/// with the one proof token of the read scope minted for this project.
#[test]
fn with_the_login_word_open_a_create_writes_the_fifth_line_and_asks_the_login() {
    let d = Dirs::new();
    // The checkout road runs whole in the alpha: the release road stops at
    // the reader that fetches a release, with its unit.
    let fake = checkout_create(&d, Some(login_open()));
    let env = Dirs::instance_env_pushed(&fake);
    assert!(env.ends_with(LOGIN_BLOCK), "{env}");
    let world = fake.cred.borrow().clone().unwrap();
    assert_eq!(
        world
            .minted()
            .iter()
            .map(|(s, p)| (*s, p.as_str().to_owned()))
            .collect::<Vec<_>>(),
        [(provision::releases::ROAD_SCOPE, ROAD_REPO.to_owned())],
        "the one proof token of the read scope, for this project alone"
    );
}

/// With the upstream's word open and the login's closed, the block stays
/// the four lines, byte for byte as before the fifth line existed; and
/// with the upstream's word closed no road call is asked at all.
#[test]
fn a_create_without_the_login_word_writes_no_fifth_line() {
    let d = Dirs::new();
    let fake = checkout_create(&d, Some(upstream_open()));
    let env = Dirs::instance_env_pushed(&fake);
    assert!(env.ends_with(UPSTREAM_BLOCK), "{env}");
    assert!(!env.contains("TEHAS_BOT_LOGIN"), "{env}");
    // With the upstream's word closed the factory is not on the road at
    // all, whatever the login's word says: nothing of the road is asked,
    // and the factory keeps the key path, the reader back (I-P17b). The
    // block stays the four lines, the key's path asks nothing of the road.
    let mut closed = closed_words();
    closed.push(ADAPTER_UPSTREAM_LOGIN);
    let fake = fresh_machine();
    let mut s = d.settings();
    s.gateway = Some(named_listener());
    let f = s.factories.get_mut("acme-web").unwrap();
    f.tag = PAST_THE_KIT.to_owned();
    d.client().give(f);
    *fake.words.borrow_mut() = Some(closed);
    run_create(&fake, &d, &s).expect("off the road the key path runs the create whole");
    assert!(
        fake.cred.borrow().as_ref().unwrap().minted().is_empty(),
        "off the road nothing is minted"
    );
    let env = Dirs::instance_env_pushed(&fake);
    assert!(!env.contains("TEHAS_BOT_LOGIN"), "{env}");
}

/// The repository's own file holds no login line: the fifth line is
/// industry's to write on the copy it pushes, and its alone.
#[test]
fn the_fifth_line_is_industry_s_to_write_alone() {
    let d = Dirs::new();
    let text = std::fs::read_to_string(d.repo.join("factories/acme-web/instance.env")).unwrap();
    assert!(!text.contains("TEHAS_BOT_LOGIN"), "{text}");
    let fake = checkout_create(&d, Some(login_open()));
    assert!(
        Dirs::instance_env_pushed(&fake).ends_with(LOGIN_BLOCK),
        "the pushed copy carries it"
    );
}

/// The upgrade's answer and this install's own gate may not disagree: a
/// login the upgrade says no push owed, beside an install that finds one
/// is owed, stops before anything is pushed.
#[test]
fn the_install_refuses_a_login_the_upgrade_never_asked_while_its_own_gate_is_open() {
    let d = Dirs::new();
    let s = beside(&d, named_listener());
    let fake = running_factory();
    publish_checked(&fake);
    *fake.words.borrow_mut() = Some(login_open());
    let e = install(
        &fake,
        &s,
        &d.repo,
        &d.secrets,
        "acme-web",
        true,
        true,
        INDUSTRY_VERSION,
        Some(None),
        // No folder of checked bytes: the disagreement of the gates is
        // refused before the release folder is even asked for.
        None,
        // The install reads its Apps itself: this call is a create's,
        // with nothing carried from a bump.
        None,
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(e.contains("the two gates disagree"), "{e}");
    assert!(
        fake.pushed().is_empty(),
        "nothing pushed: {:?}",
        fake.pushed()
    );
}

/// Every refusal of the road names its reason and touches nothing: the
/// App not installed, the permission that is lacking, the grant the
/// mint would prove, the site that is down and the budget that is
/// spent. None reaches a machine, pushes a byte or mints a token, and
/// none borrows the settings' exit.
/// One refusal of the road: its name, the words the command must say,
/// and the world or outcome that brings it about.
type RoadCase = (
    &'static str,
    &'static [&'static str],
    Option<World>,
    Option<Outcome>,
);

#[test]
fn the_road_refuses_every_failure_by_name_and_touches_nothing() {
    let grants = provision::releases::ROAD_GRANTS;
    let uninstalled = World::new().named(ROAD_REPO).with_app(ROAD_LOGIN, &grants);
    let lacking = World::new()
        .named(ROAD_REPO)
        .with_app(ROAD_LOGIN, &[("contents", "write"), ("issues", "write")])
        .install(ROAD_REPO, "9876543210");
    let lost = World::new()
        .named(ROAD_REPO)
        .with_app(ROAD_LOGIN, &grants)
        .install(ROAD_REPO, "9876543210");
    lost.lose_grant(provision::releases::ROAD_SCOPE);
    let down = Outcome::Unavailable {
        why: tehas_ports::Passing::Unreachable,
        sent: tehas_ports::Sent::No,
    };
    let spent = Outcome::Spent {
        pool: Pool::Calls,
        until: At::new(1_800_000_600),
    };
    let cases: Vec<RoadCase> = vec![
        (
            "an App not installed",
            &[
                ROAD_LOGIN,
                ROAD_REPO,
                "https://github.com/settings/apps/acme-industry/installations",
            ],
            Some(uninstalled),
            None,
        ),
        (
            "a permission that is lacking",
            &[
                "pull_requests (write)",
                "contents (write), issues (write), pull_requests (write)",
                "nothing was made",
            ],
            Some(lacking),
            None,
        ),
        (
            "the grant a mint would prove",
            &[
                "the adapter's app may not do what this road needs of it",
                "nothing was touched",
            ],
            Some(lost),
            None,
        ),
        (
            "a site that is down",
            &[
                "site is down or does not answer in time",
                "nothing was touched",
            ],
            None,
            Some(down),
        ),
        (
            "a budget that is spent",
            &[
                "spent until 2027-01-15T08:10:00Z",
                "nothing was touched, and ask again when it answers",
            ],
            None,
            Some(spent),
        ),
    ];
    for (name, wants, world, refusal) in cases {
        let d = Dirs::new();
        let s = beside(&d, named_listener());
        let fake = road_fake(&s, login_open());
        if let Some(w) = world {
            *fake.cred.borrow_mut() = Some(w);
        }
        if let Some(o) = refusal {
            *fake.cred_refusal.borrow_mut() = Some(o);
        }
        let e = run_create(&fake, &d, &s).unwrap_err();
        for want in wants {
            assert!(e.contains(want), "{name} must say {want}: {e}");
        }
        assert!(
            fake.calls().is_empty(),
            "{name} asks nothing of a machine: {:?}",
            fake.calls()
        );
        assert!(fake.pushed().is_empty(), "{name} pushes nothing");
        assert!(
            fake.cred.borrow().as_ref().unwrap().minted().is_empty(),
            "{name} mints no token"
        );
    }
}

/// The two tellings of a road refusal never both appear, driven over
/// the real opener and real refusals: where the units never stood — a
/// rows file the init never wrote, no row, sockets that never came up —
/// the line names the command that makes them stand and never claims
/// they stand; over a refusal of a road that walked past standing units
/// the three stand and the next run takes them, and no init command is
/// spoken; and the entry that marks no origin a credential may ride is
/// refused before the sockets were looked at and carries neither
/// telling. The never-stood case comes from the real opener over a
/// folder with no rows file, its own bytes, never a scripted line.
#[test]
fn the_two_tellings_of_a_road_refusal_never_both_appear() {
    let never_stood = {
        let root = testing::TestDir::new("industry-road-never-stood");
        let shipped = port_site::entry::adapter(
            port_site::entry::SHIPPED_LIST,
            port_site::entry::SHIPPED_PIN,
            port_site::entry::SHIPPED_WORLD,
        )
        .expect("the shipped entry reads");
        match port_site::sites::Sites::open_credentials_at(
            root.join("no-rows.json"),
            root.join("no-state"),
            ROAD_REPO,
            &shipped,
        ) {
            Ok(_) => panic!("a host the init never stood has no rows file to read"),
            Err(e) => e,
        }
    };
    for (err, want, bans) in [
        (
            format!("{}no row names {ROAD_REPO}", port_site::sites::UNITS),
            "Make the row and the units stand with sudo industry init --units-only",
            &["The row, the certificate and the unit stand"][..],
        ),
        (
            never_stood,
            "Make the row and the units stand with sudo industry init --units-only",
            &["The row, the certificate and the unit stand"][..],
        ),
        (
            format!(
                "the adapter's app {ROAD_LOGIN} is not installed on {ROAD_REPO}: install it at https://github.com/settings/apps/acme-industry/installations, then run the command again"
            ),
            "The row, the certificate and the unit stand; the next run takes them as they are.",
            &["units-only"][..],
        ),
        (
            "the pinned release: the vetted entry marks no origin a credential may ride: acme/web keeps its credential calls refused".to_string(),
            "marks no origin a credential may ride",
            &["The row, the certificate", "units-only", "units: "][..],
        ),
    ] {
        let d = Dirs::new();
        let s = beside(&d, named_listener());
        let fake = road_fake(&s, login_open());
        *fake.cred_err.borrow_mut() = Some(err);
        let e = run_create(&fake, &d, &s).unwrap_err();
        assert!(e.contains(want), "the line says {want}: {e}");
        for ban in bans {
            assert!(!e.contains(ban), "never both at once: {e}");
        }
        assert!(fake.pushed().is_empty(), "a road refusal pushes nothing");
    }
}

/// The key-holder's law: on the road the adapter host signs from its own
/// holder, so no create reads the App key into a file, a push or the
/// setup's arguments.
#[test]
fn the_road_create_opens_no_app_key_anywhere() {
    let d = Dirs::new();
    let fake = checkout_create(&d, Some(login_open()));
    for call in fake.calls() {
        assert!(!call.contains("--app-key-file"), "no key option in {call}");
    }
    for (path, text) in fake.pushed() {
        assert!(!text.contains(APP_KEY.trim()), "no key bytes in {path}");
    }
    for (line, bytes) in fake.guest.lock().unwrap().inputs.clone() {
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(APP_KEY.trim()),
            "no key bytes in the input of {line}"
        );
    }
}

// --- The labels of an upstream factory, made through industry's App (#2685) ----

/// The position of the first call holding `what`, or none.
fn holding(calls: &[String], what: &str) -> Option<usize> {
    calls.iter().position(|c| c.contains(what))
}

/// The create of a factory beside a named adapter listener, on a kit whose
/// words open the upstream: the adapter upstream's path.
fn upstream_create(d: &Dirs) -> (Fake, Result<Vec<String>, String>) {
    create_held_to(d, &beside(d, named_listener()), Some(upstream_open()))
}

/// On the adapter upstream's path a create makes the factory's labels on
/// its own repository through industry's own App: once, as the App of
/// `[adapter] app_id`, after the root step of the install and before
/// `tehas setup` runs, so no cycle ever reads a label that is not there.
#[test]
fn an_upstream_create_makes_the_labels_between_the_install_and_the_setup() {
    let d = Dirs::new();
    let (fake, r) = upstream_create(&d);
    r.expect("the create reaches its end");
    let asks = fake.labels.asks();
    assert_eq!(
        fake.labels.prepares(),
        1,
        "the write is asked once: {asks:#?}"
    );
    let site = asks.iter().position(|a| a.starts_with("site acme/web "));
    let prepare = asks.iter().position(|a| a == "prepare");
    let marks = asks.iter().position(|a| a == "marks");
    assert!(
        site < prepare && prepare < marks,
        "write then read: {asks:#?}"
    );
    assert!(
        asks.iter().any(|a| a == "writes Ours(Agent)"),
        "the handle is the App's own agent, not the factory's: {asks:#?}"
    );
    let calls = fake.calls();
    let install = holding(&calls, "/install --version v2.31.0").expect("the root step ran");
    let site = holding(&calls, "said: github site acme/web as app")
        .expect("the labels pass opened the factory's repository");
    let line = calls[site].clone();
    assert!(
        line.contains(&format!("app {APP_ID}")),
        "industry's own App, by the ID of the settings: {line}"
    );
    let setup = holding(&calls, "/bin/tehas setup ").expect("setup ran");
    assert!(
        install < site && site < setup,
        "between the install and the setup: {calls:#?}"
    );
}

/// On the direct path, with no upstream named, a create asks nothing of
/// the labels: neither the write nor the read, not even a site on the
/// factory's repository.
#[test]
fn a_direct_create_asks_nothing_of_the_labels() {
    let d = Dirs::new();
    let fake = fresh_release_machine();
    run_create(&fake, &d, &d.release()).expect("the create reaches its end");
    assert!(fake.labels.asks().is_empty(), "{:#?}", fake.labels.asks());
    assert!(
        common::labels_runs(&fake.port).is_empty(),
        "the factory pins its own labels on the direct path"
    );
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.contains("github site acme/web")),
        "{:#?}",
        fake.calls()
    );
}

/// The client's files are back where they were, and the error says the
/// words every other failure after the push carries.
fn assert_put_back(fake: &Fake, e: &str) {
    assert!(
        e.contains("the client's files are as they were before the run"),
        "the put back ran and says so: {e}"
    );
    let calls = fake.calls();
    assert!(
        calls
            .iter()
            .any(|c| c.contains("back /etc/tehas/upstream-kept /etc/tehas/upstream tehas")),
        "the kept files came back: {calls:#?}"
    );
    assert!(
        fake.files_under(CLIENT_DIR).is_empty(),
        "{:#?}",
        fake.files_under(CLIENT_DIR)
    );
    assert!(
        fake.files_under("/etc/tehas/upstream-kept").is_empty(),
        "{:#?}",
        fake.files_under("/etc/tehas/upstream-kept")
    );
}

/// When the write succeeds but the read of the repository's labels holds
/// no row of the table, the create stops naming that label, before
/// `tehas setup` ever runs: an absent row is no footing for a cycle. The
/// client's files, which went on before the installer, are put back.
#[test]
fn a_create_stops_naming_a_label_the_read_does_not_hold() {
    let d = Dirs::new();
    let s = beside(&d, named_listener());
    let fake = fresh_release_machine();
    publish_signed(&fake, &s.factories["acme-web"].tag.clone());
    *fake.words.borrow_mut() = Some(upstream_open());
    let held: Vec<tehas_ports::Mark> = tehas_ports::laws::marks::factory_marks()
        .into_iter()
        .filter(|m| *m != tehas_ports::Mark::Epic)
        .collect();
    fake.labels.hold(held);
    let e = run_create(&fake, &d, &s).expect_err("the create stops");
    assert!(e.contains("epic"), "the missing label is named: {e}");
    assert!(e.contains("labels"), "{e}");
    assert!(e.contains("acme/web"), "{e}");
    assert_put_back(&fake, &e);
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.contains("/bin/tehas setup ")),
        "setup never ran: {calls:#?}"
    );
}

/// A repository that spells one of tehas's labels differently from the
/// table, `Epic` where the table says `epic`, holds the row all the same:
/// the site compares a label name ignoring ASCII case, and `prepare`
/// keeps the case the project's label has. The scripted read here names
/// that row as a project's own mark, which the real read gives no more
/// for a row name, knowing such a name for tehas's own: what the law
/// holds is the read back's own agreement with `prepare` on case,
/// whatever case the read hands it. The create the port's own check
/// allowed stands: the factory is set up and reaches its end.
#[test]
fn an_upstream_create_passes_a_repository_whose_labels_differ_from_the_table_in_case_alone() {
    let d = Dirs::new();
    let s = beside(&d, named_listener());
    let fake = fresh_release_machine();
    publish_signed(&fake, &s.factories["acme-web"].tag.clone());
    *fake.words.borrow_mut() = Some(upstream_open());
    let mut held: Vec<tehas_ports::Mark> = tehas_ports::laws::marks::factory_marks()
        .into_iter()
        .filter(|m| *m != tehas_ports::Mark::Epic)
        .collect();
    held.push(tehas_ports::Mark::Project(
        tehas_ports::MarkName::new("Epic").expect("Epic is a mark name"),
    ));
    fake.labels.hold(held);
    run_create(&fake, &d, &s).expect("the create reaches its end");
    assert_eq!(fake.labels.prepares(), 1, "the write is asked once");
    let calls = fake.calls();
    assert!(
        calls.iter().any(|c| c.contains("/bin/tehas setup ")),
        "the create set the factory up: {calls:#?}"
    );
}

/// A label that differs in more than case is no row of the table: where
/// the read holds `Epick` and no `epic`, the create still stops naming
/// `epic`, as it does for a row that is absent outright.
#[test]
fn a_create_stops_naming_a_label_that_differs_in_more_than_case() {
    let d = Dirs::new();
    let s = beside(&d, named_listener());
    let fake = fresh_release_machine();
    publish_signed(&fake, &s.factories["acme-web"].tag.clone());
    *fake.words.borrow_mut() = Some(upstream_open());
    let mut held: Vec<tehas_ports::Mark> = tehas_ports::laws::marks::factory_marks()
        .into_iter()
        .filter(|m| *m != tehas_ports::Mark::Epic)
        .collect();
    held.push(tehas_ports::Mark::Project(
        tehas_ports::MarkName::new("Epick").expect("Epick is a mark name"),
    ));
    fake.labels.hold(held);
    let e = run_create(&fake, &d, &s).expect_err("the create stops");
    assert!(e.contains("epic"), "the lacking row is named: {e}");
    assert!(e.contains("labels"), "{e}");
    assert!(e.contains("acme/web"), "{e}");
    assert_put_back(&fake, &e);
    let calls = fake.calls();
    assert!(
        !calls.iter().any(|c| c.contains("/bin/tehas setup ")),
        "setup never ran: {calls:#?}"
    );
}

/// A create of a fresh machine from a checkout, beside a named listener,
/// the kit's words open, with the factory's client files: the adapter
/// upstream's path from a checkout.
fn upstream_checkout(d: &Dirs) -> (Fake, settings::Settings) {
    let fake = fresh_machine();
    *fake.words.borrow_mut() = Some(upstream_open());
    let mut s = d.settings();
    s.gateway = Some(named_listener());
    let f = s.factories.get_mut("acme-web").unwrap();
    f.tag = PAST_THE_KIT.to_owned();
    d.client().give(f);
    (fake, s)
}

/// An upstream create from a checkout asks prepare once, on the factory's
/// repository, as industry's own App, before the install: the pass comes
/// before the push of the checkout and before `bootstrap.sh root`, so no
/// cycle ever reads a label that is not there.
#[test]
fn an_upstream_create_from_a_checkout_makes_the_labels_before_the_install() {
    let d = Dirs::new();
    let (fake, s) = upstream_checkout(&d);
    run_create(&fake, &d, &s).expect("the create reaches its end");
    let asks = fake.labels.asks();
    assert_eq!(
        fake.labels.prepares(),
        1,
        "the write is asked once: {asks:#?}"
    );
    assert!(
        asks.iter().any(|a| a.starts_with("site acme/web ")),
        "the pass opened the factory's repository: {asks:#?}"
    );
    assert!(
        asks.iter().any(|a| a == "writes Ours(Agent)"),
        "the handle is the App's own agent, not the factory's: {asks:#?}"
    );
    let calls = fake.calls();
    let site = holding(&calls, "said: github site acme/web as app")
        .expect("the labels pass opened the factory's repository");
    let line = calls[site].clone();
    assert!(
        line.contains(&format!("app {APP_ID}")),
        "industry's own App, by the ID of the settings: {line}"
    );
    let push = holding(&calls, "port push --recursive").expect("the install pushed the checkout");
    let root = holding(&calls, "./bootstrap.sh root").expect("the install ran the root step");
    assert!(
        site < push && site < root,
        "the labels come before the install: {calls:#?}"
    );
}

/// The factory's user, as the create's runs as that user name it.
fn the_factory_user() -> Who {
    Who::User {
        name: tehas(),
        session: Some(USER_IDS.uid),
    }
}

/// The labels industry made on the upstream's path are pinned by the
/// factory's own `tehas labels`, run as its user through its `env.sh`
/// once `tehas setup` has set the instance up: without the ready label's
/// pin the factory's credit judge refuses every person's ready label and
/// starts no work.
#[test]
fn an_upstream_create_pins_the_labels_as_the_factory_user_after_the_setup() {
    let d = Dirs::new();
    let (fake, r) = upstream_create(&d);
    r.expect("the create reaches its end");
    assert_eq!(
        common::labels_runs(&fake.port),
        [the_factory_user()],
        "once, as the factory's user"
    );
    let calls = fake.calls();
    let site = holding(&calls, "said: github site acme/web as app")
        .expect("the labels pass opened the factory's repository");
    let setup = holding(&calls, "/bin/tehas setup ").expect("setup ran");
    let labels = holding(
        &calls,
        "/home/tehas/tehas/env.sh; exec /home/tehas/tehas/bin/tehas labels",
    )
    .expect("tehas labels ran through the factory's env.sh");
    assert!(
        site < setup && setup < labels,
        "made, set up, pinned: {calls:#?}"
    );
}

/// From a checkout the pins come after the install, which sets the
/// instance up there, as the factory's user too.
#[test]
fn an_upstream_create_from_a_checkout_pins_the_labels_after_the_install() {
    let d = Dirs::new();
    let (fake, s) = upstream_checkout(&d);
    run_create(&fake, &d, &s).expect("the create reaches its end");
    assert_eq!(common::labels_runs(&fake.port), [the_factory_user()]);
    let calls = fake.calls();
    let install = holding(&calls, "./install.sh --check").expect("the install ran");
    let labels = holding(&calls, "/tehas/bin/tehas labels").expect("tehas labels ran");
    assert!(install < labels, "after the install: {calls:#?}");
}

/// A `tehas labels` that fails (78 when its tickets handle cannot open, 1
/// when a label is left unpinned) stops the create with what to run: it
/// never ends as if the factory could start work.
#[test]
fn a_create_whose_labels_are_not_pinned_stops_with_the_command_to_run() {
    for (exit, said, why) in [
        (
            78,
            "console labels: no tickets handle",
            "exit 78: the machine said \"console labels: no tickets handle\"",
        ),
        (
            1,
            "tehas labels: not pinned",
            "exit 1: the machine said \"tehas labels: not pinned\"",
        ),
    ] {
        let d = Dirs::new();
        let s = beside(&d, named_listener());
        let fake = fresh_release_machine();
        publish_signed(&fake, &s.factories["acme-web"].tag.clone());
        *fake.words.borrow_mut() = Some(upstream_open());
        common::factory_labels(&fake.port, exit, said);
        let e = run_create(&fake, &d, &s).expect_err("the create stops");
        assert!(e.contains(why), "the why: {e}");
        assert!(e.contains(queue::ticket::READY), "{e}");
        assert!(e.contains("no work starts"), "{e}");
        assert!(
            e.contains("Run `tehas labels` as tehas on the machine of acme-web"),
            "the command to run: {e}"
        );
        assert!(
            e.contains("`industry factory create acme-web` again"),
            "{e}"
        );
        assert_eq!(common::labels_runs(&fake.port), [the_factory_user()]);
    }
}

/// Each of the road's two calls, refused, stops the create before a
/// machine is asked and before a byte is pushed; with the road whole the
/// next run asks it anew and goes through the standing row whole.
#[test]
fn a_refused_road_call_stops_the_create_and_the_next_run_goes_through() {
    for refusal in [
        Outcome::Unavailable {
            why: tehas_ports::Passing::Unreachable,
            sent: tehas_ports::Sent::No,
        },
        Outcome::Forbidden,
    ] {
        let d = Dirs::new();
        let fake = fresh_machine();
        *fake.words.borrow_mut() = Some(login_open());
        let mut s = d.settings();
        s.gateway = Some(named_listener());
        let f = s.factories.get_mut("acme-web").unwrap();
        f.tag = PAST_THE_KIT.to_owned();
        d.client().give(f);
        *fake.cred_refusal.borrow_mut() = Some(refusal);
        let e = run_create(&fake, &d, &s).expect_err("the refusal stops the create");
        assert!(e.contains("nothing was touched"), "{e}");
        assert!(
            fake.calls().is_empty(),
            "no machine is asked: {:?}",
            fake.calls()
        );
        assert!(fake.pushed().is_empty(), "no byte is pushed");
        // The next run asks the road again: nothing of the refusal is kept.
        let again = checkout_create(&d, Some(login_open()));
        assert!(!again.calls().is_empty(), "the next run went through");
    }
}

/// A factory with an app of its own is given industry's app as its
/// millwright: the own-App arm asks industry's App's facts through the
/// credential port, after the two offline checks, and the pushed
/// instance.env names the answered login on the millwright's line beside
/// the factory's own ID. Before it the site is asked once whose key the
/// factory holds, over a port of its own; the rows' port is asked this alone.
#[test]
fn the_own_app_arm_asks_industrys_app_through_the_port_and_writes_the_millwright_line() {
    let d = Dirs::new();
    let s = with_factory_app(&d, "v2.0.0", true);
    let fake = fresh_release_machine();
    run_create(&fake, &d, &s).unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    assert!(
        env.contains(&format!("TEHAS_GITHUB_APP_ID={FACTORY_APP_ID}\n")),
        "the factory's own app: {env}"
    );
    assert!(
        env.contains("# Set by industry: its millwright, industry's app.\nTEHAS_MILLWRIGHT_APP=acme-industry[bot]\n"),
        "industry's app, answered by the port: {env}"
    );
    assert_eq!(
        *fake.own_app.asks.lock().unwrap(),
        ["acme/web as the app 77"],
        "whose key it is, once"
    );
    assert_eq!(
        fake.cred_asks(),
        ["app".to_owned()],
        "the millwright's ask, once, and nothing else"
    );
}

/// The facts carry the account also in the not-installed state, and the
/// millwright's read takes the account and no state word: a factory with
/// an App of its own whose repository holds no installation of industry's
/// App still creates, and the pushed instance.env names the answered
/// login on the millwright's line. The run's credential asks stay the
/// single app.
#[test]
fn a_factory_with_its_own_app_creates_though_industrys_app_is_not_installed() {
    let d = Dirs::new();
    let s = with_factory_app(&d, "v2.0.0", true);
    let fake = fresh_release_machine();
    *fake.cred.borrow_mut() = Some(uninstalled_road());
    run_create(&fake, &d, &s).unwrap();
    let env = Dirs::instance_env_pushed(&fake);
    assert!(
        env.contains("# Set by industry: its millwright, industry's app.\nTEHAS_MILLWRIGHT_APP=acme-industry[bot]\n"),
        "the account is answered though no installation stands: {env}"
    );
    assert_eq!(
        fake.cred_asks(),
        ["app".to_owned()],
        "the millwright's ask, once, and nothing else"
    );
}

/// A create on the road asks the road alone: its two calls, the facts and
/// the proof, in their order, and nothing beyond them. A factory paired to
/// the upstream names no app of its own, so no millwright ask joins the
/// road's two.
#[test]
fn a_road_install_asks_nothing_beyond_the_roads_two_calls() {
    let d = Dirs::new();
    let fake = checkout_create(&d, Some(login_open()));
    assert_eq!(
        fake.cred_asks(),
        ["app".to_owned(), "mint".to_owned()],
        "the road's two calls, in their order"
    );
}

/// The millwright's ask refused stops the run where the old direct ask
/// stopped it: the error names the kind of the answer, no machine is
/// asked, and no byte is pushed.
#[test]
fn a_refused_millwright_ask_stops_the_create_before_the_machine() {
    let d = Dirs::new();
    let s = with_factory_app(&d, "v2.0.0", true);
    let fake = fresh_release_machine();
    *fake.cred_refusal.borrow_mut() = Some(Outcome::Forbidden);
    let e = run_create(&fake, &d, &s).expect_err("the refusal stops the create");
    assert!(e.contains("may not"), "{e}");
    assert!(e.contains("nothing was touched"), "{e}");
    assert!(
        fake.calls().is_empty(),
        "no machine is asked: {:?}",
        fake.calls()
    );
    assert!(fake.pushed().is_empty(), "no byte is pushed");
}

// --- The factory's record of the project's id (tehas-app/tehas-factory#5226) ---

/// The script of the one question, as the machine is asked to run it.
const SCRIPT_API: &str =
    ". /home/tehas/tehas/env.sh; exec /home/tehas/tehas/current/bin/tehas api --json";

/// The one law of the question, in its shapes: where the release on the
/// machine carries no `project` at all, where its answer is null, where
/// the answer does not read and where the question cannot be asked at
/// all, nothing is said and the run goes on; `recorded` true answers
/// with silence; `recorded` false ends the command with the line naming
/// the command that is right there — `create` for the create's question,
/// `upgrade` for the upgrade's — and the answer's bytes travel no
/// further.
/// One shape of the record question: the answer's exit and stdout, and
/// the line it may give back.
type RecordShape = (i32, &'static str, Option<&'static str>);

#[test]
fn the_record_question_says_only_the_one_line_it_may() {
    let shapes: Vec<RecordShape> = vec![
        (1, "", None),
        (0, "", None),
        (0, "not json at all", None),
        (0, "{}", None),
        (0, "{\"project\":null}", None),
        (0, "{\"project\":{}}", None),
        (0, "{\"project\":{\"recorded\":\"yes\"}}", None),
        (0, "{\"project\":{\"recorded\":true}}", None),
        (
            0,
            "{\"project\":{\"recorded\":false}}",
            Some("the factory's own record holds no id for acme/web"),
        ),
    ];
    for (we, wo, want) in shapes {
        for upgrading in [false, true] {
            let fake = Fake::default();
            fake.answers_with(&format!("bash -c {SCRIPT_API}"), ran(we, wo.as_bytes(), ""));
            let line = provision::lifecycle::project_record(
                &fake,
                &machine(),
                USER_IDS,
                "acme-web",
                ROAD_REPO,
                upgrading,
            );
            match (line, want) {
                (None, None) => {}
                (Some(line), Some(want)) => {
                    assert!(line.contains(want), "exit {we} with answer {wo:?}: {line}");
                    let verb = if upgrading { "upgrade" } else { "create" };
                    assert!(
                        line.contains(&format!("industry factory {verb} acme-web"))
                            && line.contains("the factory keeps that id"),
                        "{line}"
                    );
                    assert!(fake.pushed().is_empty(), "the question pushes nothing");
                }
                (line, want) => {
                    panic!("exit {we} with answer {wo:?}: {line:?} not {want:?}")
                }
            }
        }
    }
    let fake = Fake::default();
    assert!(
        !provision::lifecycle::project_record(
            &fake,
            &machine(),
            USER_IDS,
            "acme-web",
            ROAD_REPO,
            false,
        )
        .is_some()
            && !fake
                .calls()
                .iter()
                .any(|c| c.contains("runuser") && c.contains("setup")),
        "and sets up nothing: {:?}",
        fake.calls()
    );
}
