//! Drain, undrain, upgrade, start, stop and destroy against the fake machine
//! world and a fake factory: what each asks, what it refuses, and that no
//! cycle is stopped.

use crate::common;

mod cut_back;
mod keys;
mod known;
mod machine_asked;
mod machine_words;
mod put_back;
mod reads;
mod ways;
mod words;

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use provision::Hold;
use provision::create::{Runner, SLICE_MEMORY_MAX};
use provision::lifecycle::{
    DRAIN_FOR, DRAIN_WAIT, Machine, STILL_EVERY, Stop, Upgrade, destroy, drain_held,
    forget_upgrade_drain, machine, start, stop, undrain, undrain_asked, undrain_held, upgrade,
    upgrade_marked,
};
use provision::{Backend, Factory, Output, RUN_TIMEOUT};
use provision::{
    Call, Ended, FakeMachines, Fault, Force, GuestCommand, GuestPath, Ids, Keep, LostAs,
    MachineName, Machines, Note, Op, Owner, Presence, Ran, Refusal, Run, Said, Target, Times,
    UserName, Who, odd,
};
use serde_json::{Value, json};
use tehas_ports::fake::{self, FakeSite, World};
use tehas_ports::{Credentials, Outcome, Site};

use crate::create::{CredCaused, CredLogged, CredRefused};

const STATUS: &str = include_str!("../../../factory-api/tests/fixtures/status.json");

const OWN_APP_ID: u64 = 77;
const OWN_APP_LOGIN: &str = "acme-a-app[bot]";

use crate::common::ended as out;

/// A person's drain of `name`, with `factory` to answer for its tehas.
async fn drain(
    f: &Fake,
    factory: &impl Backend,
    name: &str,
    bound: Duration,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    drain_held(f, factory, name, &asked(None), bound, None, say).await
}

/// Answers by the start of the command line. Several answers for one start
/// are given in turn, the last one again once the rest are used. A
/// `tehas limit clear` that succeeds clears the limit, as tehas does, so
/// `limit --json` reads no limit after it unless `clear_keeps` is set.
struct Fake {
    answers: Mutex<BTreeMap<String, VecDeque<Output>>>,
    calls: Mutex<Vec<String>>,
    clear_keeps: bool,
    /// The machines, with factory `a`'s running unless a test says
    /// otherwise.
    port: Port,
    /// How many calls the port had been asked at each of `calls`.
    seen: Mutex<Vec<usize>>,
    /// The kit's feature words the push is held to: the kit's own with the
    /// upstream's word closed when a test names no list of its own, the
    /// kit's own alone when it names None, and its own list when a law of
    /// the upstream path names one.
    words: Mutex<Option<Vec<&'static str>>>,
    /// tehas's releases on the fake code host, for the upgrade's root step
    /// (#2634).
    code: Code,
    /// `[backend] project`, none unless a test sets it.
    project: std::sync::OnceLock<String>,
    /// Host commands that exit 1 when their line holds the text, before any
    /// answer by its start.
    fails: Mutex<Vec<String>>,
    /// Whether the check of the tarball is kept among the calls, as its
    /// said line with `said ` in front: laws that pin the check before
    /// the first machine call turn it on.
    mark_check: Mutex<bool>,
    /// The recorded answers of the credential port's fake world: the
    /// group the labeler `alice` of the factory's file names, the App of
    /// the road and its installation on `acme/a`. The everyday run holds
    /// the whole road: the road's calls answer from rows, and no program
    /// of provision opens the App key. A law that wants a refusal takes
    /// the world back and changes a row.
    cred: Mutex<Option<World>>,
    /// The outcome every credential call answers when a law says the
    /// site is down or its budget spent; `None` takes the world.
    cred_refusal: Mutex<Option<Outcome>>,
    /// The cause the row's host names beside that outcome, if any.
    cred_cause: Mutex<Option<&'static str>>,
    /// So many reads of a release cannot reach its repository.
    code_down: Mutex<u32>,
    /// How the site answers the second file of a release's download.
    second_file: Mutex<Option<fake::Fault>>,
    /// After so many waits the credential calls that failed answer. Each wait is kept
    /// among the calls, as `pause <seconds>`.
    mended_after: Mutex<Option<usize>>,
    /// The credential calls made, in their order: `app`, `mint`, one
    /// entry per call.
    cred_calls: Arc<Mutex<Vec<String>>>,
    /// The scripted answers of the labels pass, and its ask log.
    labels: common::Labels,
    /// What the site says of the key of a factory's own app.
    own_app: common::OwnApp,
    /// The folder of [`Runner::plugin_records`], made when first asked for.
    records: std::sync::OnceLock<testing::TestDir>,
    /// A line that tehas refuses: while the machine's `instance.env` holds
    /// it, every question of the factory's own program ends 78.
    refuses: Mutex<Option<&'static str>>,
    /// What [`Runner::kit_tag`] says, when a law names it.
    kit: std::sync::OnceLock<String>,
    /// A line at which the command is interrupted.
    cut: Mutex<Option<&'static str>>,
    /// So many calls end well, of the host's and of the machine port's; it is
    /// interrupted at the last of them.
    cut_after: Mutex<Option<usize>>,
    interrupted: Arc<AtomicBool>,
    /// What is left after an interrupt, where a test says it.
    left: Mutex<Option<Duration>>,
    /// The factory's own state, which answers before the scripted answers.
    state: Mutex<Option<ways::State>>,
}

/// `tehas-app/tehas-factory` on tehas's fake site, public as the release
/// repository is by ruling, so a stranger is shown its releases.
struct Code(World);

impl Default for Code {
    fn default() -> Code {
        Code(World::new().named("tehas-app/tehas-factory"))
    }
}

impl Default for Fake {
    fn default() -> Fake {
        Fake {
            answers: Mutex::new(BTreeMap::new()),
            calls: Mutex::new(Vec::new()),
            clear_keeps: false,
            port: Port::default(),
            seen: Mutex::new(Vec::new()),
            // The everyday run: the push is held to the kit's words with
            // the upstream's closed, as on a kit that does not list it.
            // The laws of the upstream path name their own words.
            words: Mutex::new(Some(closed_words())),
            code: Code::default(),
            fails: Mutex::new(Vec::new()),
            mark_check: Mutex::new(false),
            // The everyday run answers the road's calls from the whole
            // road's rows: the labeler `alice` of the factory's file
            // names a group, the App of the road holds every permission
            // the road needs, installed on the factory's project.
            cred: Mutex::new(Some(whole_road())),
            cred_refusal: Mutex::new(None),
            cred_cause: Mutex::new(None),
            code_down: Mutex::new(0),
            second_file: Mutex::new(None),
            mended_after: Mutex::new(None),
            cred_calls: Arc::new(Mutex::new(Vec::new())),
            labels: common::Labels::default(),
            own_app: common::OwnApp::of(OWN_APP_LOGIN),
            records: std::sync::OnceLock::new(),
            project: std::sync::OnceLock::new(),
            refuses: Mutex::new(None),
            kit: std::sync::OnceLock::new(),
            cut: Mutex::new(None),
            cut_after: Mutex::new(None),
            interrupted: Arc::default(),
            left: Mutex::new(None),
            state: Mutex::new(None),
        }
    }
}

/// The App of the road the lifecycle laws answer with, in the shape a
/// mint answers, and its project.
const ROAD_LOGIN: &str = "acme-industry[bot]";
const ROAD_REPO: &str = "acme/a";

/// The world of a whole road for the factory `a` of these laws: the App
/// with every permission the road needs, installed on the project.
fn whole_road() -> World {
    use provision::releases::ROAD_GRANTS;
    World::new()
        .named(ROAD_REPO)
        .with_app(ROAD_LOGIN, &ROAD_GRANTS)
        .install(ROAD_REPO, "9876543210")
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
        self.keep(line.clone());
        if self.cut.lock().unwrap().is_some_and(|t| line.contains(t)) {
            self.interrupted.store(true, Ordering::Relaxed);
        }
        if self.fails.lock().unwrap().iter().any(|t| line.contains(t)) {
            return out(1, "", "refused");
        }
        if let Some(refused) = *self.refuses.lock().unwrap()
            && line.starts_with("tehas@a ")
            && machine_env(self).contains(refused)
        {
            return out(78, "", &format!("tehas: {refused} is refused"));
        }
        let state = self.state.lock().unwrap().clone();
        if let Some(answer) =
            state.and_then(|s| s.answers(&line, &all_settings(&self.port().files(&a()))))
        {
            return answer;
        }
        let mut answers = self.answers.lock().unwrap();
        let Some((_, queue)) = answers
            .iter_mut()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len())
        else {
            // A status no test names is fresh, written by a poll after
            // any clear, and holds nothing until cleared, as a factory's
            // that runs.
            if line.ends_with(" status --json") {
                return out(0, &polled(serde_json::from_str(STATUS).unwrap()), "");
            }
            let answer = out(0, "", "");
            Self::clear(&mut answers, &line, &answer, self.clear_keeps);
            return answer;
        };
        let answer = if queue.len() > 1 {
            queue.pop_front().unwrap()
        } else {
            queue[0].clone()
        };
        Self::clear(&mut answers, &line, &answer, self.clear_keeps);
        answer
    }

    fn clear(
        answers: &mut BTreeMap<String, VecDeque<Output>>,
        line: &str,
        answer: &Output,
        keeps: bool,
    ) {
        if let Some(factory) = line.strip_suffix(" limit clear")
            && answer.ok()
            && !keeps
        {
            answers.insert(format!("{factory} limit --json"), [no_limit()].into());
        }
    }

    fn held(&self, machine: &str) -> Option<Hold> {
        provision::hold_read(self, machine).unwrap()
    }

    fn keep(&self, line: String) {
        self.seen.lock().unwrap().push(self.port.0.calls().len());
        self.calls.lock().unwrap().push(line);
    }

    fn port(&self) -> &FakeMachines {
        &self.port.0
    }

    /// Factory `a`'s machine is at `p`.
    fn at(&self, p: Presence) -> &Self {
        self.port.0.machine(&a(), p);
        self
    }

    /// Factory `a`'s drain note says `text`.
    fn drain_note(&self, text: &str) -> &Self {
        self.port.0.set_note(&name(), Note::Drain, text).unwrap();
        self
    }

    /// Factory `a`'s record of its install says `text`.
    fn install_note(&self, text: &str) -> &Self {
        self.port.0.set_note(&name(), Note::Install, text).unwrap();
        self
    }

    /// Whether a call holds `part`.
    fn ran_part(&self, part: &str) -> bool {
        self.calls().iter().any(|c| c.contains(part))
    }

    /// Whether the port was asked `call`.
    fn did(&self, call: &Call) -> bool {
        self.port.0.calls().contains(call)
    }

    /// Every command line and every call of the port, in the order asked.
    fn calls(&self) -> Vec<String> {
        let lines = self.calls.lock().unwrap().clone();
        let seen = self.seen.lock().unwrap().clone();
        let port: Vec<String> = self.port.0.calls().iter().map(told).collect();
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

    /// The waits, in their order.
    fn pauses(&self) -> Vec<String> {
        let calls = self.calls();
        calls
            .into_iter()
            .filter(|c| c.starts_with("pause "))
            .collect()
    }

    fn ran(&self, start: &str) -> bool {
        self.calls().iter().any(|c| c.starts_with(start))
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

    fn interrupted(&self) -> bool {
        let cut = |after| self.calls.lock().unwrap().len() + self.port.0.calls().len() >= after;
        self.interrupted.load(Ordering::Relaxed) || self.cut_after.lock().unwrap().is_some_and(cut)
    }

    fn left(&self) -> Option<Duration> {
        let left = self.left.lock().unwrap();
        self.interrupted()
            .then(|| left.unwrap_or(provision::AFTER_INTERRUPT))
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.port.0
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.port.0
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.reply(format!("{program} {}", args.join(" "))))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn input(&self, program: &str, args: &[String], _: &[u8]) -> io::Result<Output> {
        Ok(self.reply(format!("input: {program} {}", args.join(" "))))
    }

    /// The tehas this fake's industry carries: past every tag made up here,
    /// but for a law of the upper end, which sets it.
    fn kit_tag(&self) -> &str {
        self.kit.get().map_or("v99.0.0", String::as_str)
    }

    fn kit_words(&self) -> Vec<&'static str> {
        self.words
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(factory_api::kit_words)
    }

    /// The seam the release read opens in production by starting the
    /// pinned adapter child: a law stands in for the child here, handing
    /// the fake world's site instead. This law's world is shown to a
    /// stranger, so the site stands for the stranger's eye. Nothing of
    /// the fetch can tell the two apart.
    fn release_site(
        &self,
        _repo: &str,
    ) -> Result<(Arc<dyn tehas_ports::Site>, bool), provision::releases::Unanswered> {
        let site = FakeSite::new(&self.code.0);
        let times = *self.code_down.lock().unwrap();
        if times > 0 {
            let release = fake::Op::CodeHost(fake::CodeHostOp::Release);
            let down = fake::Fault::Unreachable;
            return Ok((
                Arc::new(fake::Faulty::new(site).on(release, down).times(times)),
                true,
            ));
        }
        if let Some(fault) = *self.second_file.lock().unwrap() {
            let download = fake::Op::CodeHost(fake::CodeHostOp::Download);
            let faulty = fake::Faulty::new(site).on(download, fault).after(1);
            return Ok((Arc::new(faulty), true));
        }
        Ok((Arc::new(site), true))
    }

    /// The credential port of the road: the fake world's rows, or the
    /// one outcome of a law that says the site is down or its budget
    /// spent. The calls are logged, in their order, for the laws.
    fn credentials(&self, _repo: &str) -> Result<Box<dyn Credentials>, String> {
        if let Some(o) = self.cred_refusal.lock().unwrap().clone() {
            return Ok(Box::new(CredRefused { o }));
        }
        let world = self
            .cred
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "this law gives no credential world".to_owned())?;
        Ok(Box::new(CredLogged {
            inner: FakeSite::new(&world),
            log: Arc::clone(&self.cred_calls),
        }))
    }

    fn road_port(&self, repo: &str) -> Result<Box<dyn provision::releases::RoadPort>, String> {
        let refused = self.cred_refusal.lock().unwrap().clone();
        if let (Some(o), Some(cause)) = (refused, *self.cred_cause.lock().unwrap()) {
            return Ok(Box::new(CredCaused(CredRefused { o }, cause)));
        }
        let port = self.credentials(repo)?;
        Ok(Box::new(provision::releases::Causeless(port)))
    }

    /// The wait is kept and not waited.
    fn pause(&self, time: Duration) {
        let line = format!("pause {}", time.as_secs());
        if self.cut.lock().unwrap().is_some_and(|t| line.contains(t)) {
            self.interrupted.store(true, Ordering::Relaxed);
        }
        self.keep(line);
        if *self.mended_after.lock().unwrap() == Some(self.pauses().len()) {
            *self.cred_refusal.lock().unwrap() = None;
            *self.own_app.says.lock().unwrap() = Ok(OWN_APP_LOGIN.to_owned());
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

    /// The site of the labels pass: the factory's own repository, as
    /// industry's own App, by the ID of the settings: 1 here. The kept
    /// ask lets a law pin it between the install and the undrain.
    fn labels_site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        if repo == "acme/a" {
            self.keep(format!("github site {repo} as app 1"));
            return Ok(self.labels.site(repo, "app"));
        }
        Err(format!("{repo}: no row stands for it here"))
    }
}

impl Backend for Fake {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.reply(format!("tehas@{factory} {}", args.join(" "))))
    }
}

struct Port(FakeMachines);

impl Default for Port {
    fn default() -> Port {
        let m = FakeMachines::new();
        m.machine(&a(), Presence::Running);
        // Its factory user, and a systemd that sees its size of 8 GiB.
        let tehas = UserName::new("tehas").unwrap();
        m.user(
            &a(),
            &tehas,
            Ids {
                uid: 1001,
                gid: 1001,
            },
        );
        let slice = GuestCommand::new("systemctl", &SLICE_MEMORY_MAX).unwrap();
        let seen = Ran {
            ended: Ended::Exit(0),
            stdout: b"6442450944\n".to_vec(),
            said: String::new(),
        };
        m.answer(&a(), &Who::Root, &slice, &[seen]);
        // The release prints its settings rules for the install's check, and
        // takes every value of it: one answer per name and value pair.
        m.guest(|_, run, stdin, _| {
            if !run
                .cmd
                .program()
                .ends_with("/tehas/current/libexec/console")
            {
                return None;
            }
            let stdout = match run.cmd.args() {
                [s, r, j] if s == "settings" && r == "rules" && j == "--json" => {
                    RULES.as_bytes().to_vec()
                }
                [s, v] if s == "settings" && v == "valid" => {
                    b"0\0\0".repeat(stdin.iter().filter(|b| **b == 0).count() / 2)
                }
                _ => return None,
            };
            Some(ran(0, &stdout))
        });
        // The factory's user reads a file of the machine's, and root makes
        // a fresh work directory for the upgrade's root step (#2634).
        m.guest(
            |_, run, _, files| match (run.cmd.program(), run.cmd.args()) {
                ("cat", [dash, path]) if dash == "--" && matches!(run.who, Who::User { .. }) => {
                    Some(match files.get(&GuestPath::new(path).unwrap()) {
                        Some(bytes) => ran(0, bytes),
                        None => ran(1, b""),
                    })
                }
                ("mktemp", _) if run.who == Who::Root => {
                    let release = run
                        .cmd
                        .args()
                        .last()
                        .is_some_and(|t| t.starts_with("/root/tehas-release."));
                    let name = if release { RELEASE_WORK } else { WORK };
                    Some(ran(0, format!("{name}\n").as_bytes()))
                }
                _ => None,
            },
        );
        // The factory's `tehas labels` pins every label, the ready one
        // among them, unless a test says otherwise.
        common::factory_labels(&m, 0, "");
        Port(m)
    }
}

const RULES: &str = r#"{"api":1,"required":["TEHAS_REPO"],"roles":[],"settings":[
{"name":"TEHAS_REPO","rule":"repo","when":"required","default":null,"reason":"expected owner/name"}]}"#;

fn ran(code: i32, stdout: &[u8]) -> Ran {
    Ran {
        ended: Ended::Exit(code),
        stdout: stdout.to_vec(),
        said: String::new(),
    }
}

/// The factory's user, with its systemd manager reachable.
fn the_user() -> Who {
    Who::User {
        name: UserName::new("tehas").unwrap(),
        session: Some(1001),
    }
}

/// `cmd` as the factory's user exits `codes` in turn, the last again.
fn user_exits(f: &Fake, cmd: &[&str], codes: &[i32]) {
    let c = GuestCommand::new(cmd[0], &cmd[1..]).unwrap();
    let answers: Vec<Ran> = codes.iter().map(|code| ran(*code, b"")).collect();
    f.port().answer(&a(), &the_user(), &c, &answers);
}

/// The script `tehas update --to <tag>` runs in, as the factory's user.
fn update_script(tag: &str) -> String {
    format!(
        ". /home/tehas/tehas/env.sh; exec /home/tehas/tehas/current/bin/tehas update --to {tag}"
    )
}

/// The upgrade command as factory-api names it, which owns the words. The
/// tagged form names the release; the tagless heads only ask whether an
/// update ran, with its flag or without.
fn update_cmd(tag: &str) -> String {
    factory_api::factory::shown(&factory_api::factory::update_args(tag))
}

fn update_head() -> String {
    factory_api::factory::shown(&factory_api::factory::update_args("")[..1])
}

fn update_head_to() -> String {
    factory_api::factory::shown(&factory_api::factory::update_args("")[..2])
}

fn name() -> MachineName {
    MachineName::new("a").unwrap()
}

fn a() -> Target {
    Target::Factory(name())
}

/// A call of the port as `calls` shows it among the command lines.
fn told(c: &Call) -> String {
    match c {
        Call::State(t) => format!("port state {}", t.name()),
        Call::Exists(t) => format!("port exists {}", t.name()),
        Call::Start(t) => format!("port start {}", t.name()),
        Call::Stop(t) => format!("port stop {}", t.name()),
        Call::Delete(t, f) => format!("port delete {} {f:?}", t.name()),
        Call::Note(m, n) => format!("port note {} {n:?}", m.as_str()),
        Call::SetNote(m, n, text) => format!("port set note {} {n:?} {text}", m.as_str()),
        Call::ClearNote(m, n) => format!("port clear note {} {n:?}", m.as_str()),
        Call::Exec(t, run, _) => format!(
            "port exec {} as {:?}{} within {:?}: {} {}",
            t.name(),
            run.who,
            run.cwd
                .as_ref()
                .map_or(String::new(), |c| format!(" in {}", c.as_str())),
            run.within,
            run.cmd.program(),
            run.cmd.args().join(" ")
        ),
        Call::Push(t, from, to, tree) => {
            let owned = match (&to.owner, to.mode) {
                (Some(Owner::Root), Some(mode)) => {
                    format!(" as root:root mode {:04o}", mode.bits())
                }
                (Some(Owner::User(u)), Some(mode)) => {
                    format!(" as {0}:{0} mode {1:04o}", u.as_str(), mode.bits())
                }
                _ => String::new(),
            };
            format!(
                "port push{} {} {}{}{owned}",
                if *tree { " --recursive" } else { "" },
                from.as_str(),
                t.name(),
                to.path.as_str()
            )
        }
        Call::Put(t, to, _) => {
            let owner = match &to.owner {
                Owner::Root => "root",
                Owner::User(u) => u.as_str(),
                Owner::Group(_) => panic!("a put of a group's file: {to:?}"),
            };
            format!(
                "port put {}{} as {owner}:{owner} mode {:04o}",
                t.name(),
                to.path.as_str(),
                to.mode.bits()
            )
        }
        other => format!("port {other:?}"),
    }
}

fn drain_answer(running: &[u64]) -> Output {
    let v = json!({
        "api": 1,
        "drained": running.is_empty(),
        "running": running,
        "limit": {"state": "ok", "cycles": 0, "plan": false, "reason": "draining"},
    });
    // tehas 1.x exits 3 while cycles still run.
    out(if running.is_empty() { 0 } else { 3 }, &v.to_string(), "")
}

/// The status `v` as a poll after the undrain's clear writes it: its
/// `time` is later than any clear a law makes.
fn polled(mut v: Value) -> String {
    let later = chrono::Utc::now() + chrono::Duration::hours(1);
    v["time"] = json!(later.format("%Y-%m-%dT%H:%M:%SZ").to_string());
    v.to_string()
}

fn status(limit: Value) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    v["limit"] = limit;
    out(0, &polled(v), "")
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

/// The note a person's drain or stop asks for.
fn asked(reason: Option<&str>) -> Hold {
    Hold {
        since: "2026-11-01T10:00:00Z".to_owned(),
        by: "tehas".to_owned(),
        reason: reason.map(str::to_owned),
        stopped: false,
    }
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

// --- The machine's state ----------------------------------------------------

#[test]
fn the_machine_state_comes_from_the_port() {
    let f = Fake::default();
    assert_eq!(machine(&f, "a"), Ok(Machine::Running));
    f.at(Presence::Stopped);
    assert_eq!(machine(&f, "a"), Ok(Machine::Stopped));
    f.at(Presence::Missing);
    assert_eq!(machine(&f, "a"), Ok(Machine::Missing));
    assert!(f.port().calls().iter().all(Call::is_read));
}

/// The answer that a machine is gone is the strict read's: it costs the
/// state's read and the list's, a pair that disagrees is an error, and so
/// is a list that cannot answer.
#[test]
fn only_the_strict_read_says_a_machine_is_gone() {
    let f = Fake::default();
    f.at(Presence::Missing);
    assert_eq!(machine(&f, "a"), Ok(Machine::Missing));
    assert_eq!(f.port().calls(), [Call::State(a()), Call::Exists(a())]);

    // The state says it is gone and the host's list says it is there:
    // nothing is guessed from the pair.
    let f = Fake::default();
    f.at(Presence::Missing);
    f.port().exists_as(&a(), Ok(true));
    assert_eq!(
        machine(&f, "a"),
        Err("its state says it is not there and the host's list says it is".to_owned())
    );

    // A strict read that cannot answer never says gone either.
    let f = Fake::default();
    f.at(Presence::Missing);
    f.port().exists_as(
        &a(),
        Err(Fault::Unreachable(Said::new(
            "cannot reach the machine host",
        ))),
    );
    assert_eq!(
        machine(&f, "a"),
        Err("cannot reach the machine host".to_owned())
    );
}

#[test]
fn an_unclear_machine_state_is_an_error_not_missing() {
    let f = Fake::default();
    f.port().fail(
        Op::State,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    assert_eq!(machine(&f, "a"), Err("permission denied".to_owned()));
    f.port()
        .fail(Op::State, Times::Once, odd(Op::State, "Frozen"));
    assert!(machine(&f, "a").is_err());
}

/// A state the port cannot read is neither running nor stopped: nothing is
/// started, stopped or deleted on it.
#[tokio::test]
async fn an_odd_state_changes_nothing() {
    let f = Fake::default();
    f.at(Presence::Stopped);
    f.port()
        .fail(Op::State, Times::Always, odd(Op::State, "Thawing"));
    let e = start(&f, "a", &mut quiet()).unwrap_err();
    assert!(e.contains("Thawing"), "{e}");
    assert!(stop(&f, &f, "a", asked(None), &mut quiet()).await.is_err());
    assert!(destroy(&f, &f, "a", true, &mut quiet()).await.is_err());
    assert!(
        f.port().calls().iter().all(Call::is_read),
        "{:?}",
        f.calls()
    );
    assert!(!f.ran("tehas@"));
    assert_eq!(f.port().presence(&a()), Presence::Stopped);
}

/// Incus holds no machine by a name it refuses, so such a factory has no
/// machine and no note, and nothing is asked.
#[test]
fn a_name_incus_refuses_has_no_machine() {
    let f = Fake::default();
    assert_eq!(machine(&f, "1a"), Ok(Machine::Missing));
    assert_eq!(provision::hold_read(&f, "1a"), Ok(None));
    assert!(f.calls().is_empty(), "{:?}", f.calls());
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
    drain(&f, &f, "a", DRAIN_FOR, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    let mut expected = vec!["tehas@a limit --json".to_owned()];
    expected.extend(vec![format!("tehas@a drain --wait {DRAIN_WAIT} --json"); 4]);
    let asked: Vec<_> = f
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("tehas@a"))
        .collect();
    assert_eq!(asked, expected);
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

#[tokio::test]
async fn a_drain_that_exits_1_failed_whatever_it_printed() {
    // tehas 1.x answers not yet with 3; 1 is a drain that failed.
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    let running = drain_answer(&[12]);
    f.answer(
        "tehas@a drain",
        &[Output {
            status: Some(1),
            ..running
        }],
    );
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut |_: &str| {})
        .await
        .unwrap_err();
    assert!(e.contains("exit 1"), "{e}");
}

#[tokio::test]
async fn drain_waits_on_a_factory_that_exits_3_while_cycles_run() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[12]), drain_answer(&[])]);
    let mut said = Vec::new();
    drain(&f, &f, "a", DRAIN_FOR, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert_eq!(
        said,
        [
            "draining; waiting for #12 to finish",
            "drained: no cycle runs, and none starts until undrain",
        ]
    );
}

/// A factory whose `tehas drain --wait` takes its whole wait, as it does
/// while a cycle runs. With the clock paused the wait passes at once.
struct Slow<'a>(&'a Fake);

impl Backend for Slow<'_> {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        if args.first().is_some_and(|a| a == "drain") {
            tokio::time::sleep(Duration::from_secs(u64::from(DRAIN_WAIT))).await;
        }
        Backend::run(self.0, factory, args).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_drain_stops_waiting_at_its_bound_and_keeps_the_drain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[12, 14])]);
    let bound = Duration::from_secs(20 * 60);
    let began = tokio::time::Instant::now();
    let mut said = Vec::new();
    let e = drain(&f, &Slow(&f), "a", bound, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap_err();
    assert!(e.contains("#12, #14 still running after 20m"), "{e}");
    assert!(e.contains("the drain stays in place"), "{e}");
    assert!(e.contains("no cycle was stopped"), "{e}");
    assert!(tokio::time::Instant::now() - began >= bound);
    // Every call was a drain, the limit read or the drain's note: nothing
    // stopped a cycle and nothing cleared the drain.
    assert!(f.calls().iter().all(|c| {
        c == "tehas@a limit --json"
            || c == &format!("tehas@a drain --wait {DRAIN_WAIT} --json")
            || c.starts_with("port set note a Hold ")
    }));
    assert_eq!(said[0], "draining; waiting for #12, #14 to finish");
}

#[tokio::test(start_paused = true)]
async fn a_drain_says_it_still_waits_while_the_same_cycles_run() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[12])]);
    let mut said = Vec::new();
    drain(
        &f,
        &Slow(&f),
        "a",
        3 * STILL_EVERY + Duration::from_secs(10),
        &mut |l: &str| {
            said.push(l.to_owned());
        },
    )
    .await
    .unwrap_err();
    assert_eq!(
        said,
        [
            "draining; waiting for #12 to finish",
            "still waiting for #12 after 5m",
            "still waiting for #12 after 10m",
            "still waiting for #12 after 15m",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_change_in_the_cycles_is_said_at_once_and_restarts_the_still_line() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    // 5 s a call: 60 calls are the first 5 minutes.
    let mut answers = vec![drain_answer(&[12, 14]); 70];
    answers.extend(vec![drain_answer(&[12]); 70]);
    answers.push(drain_answer(&[]));
    f.answer("tehas@a drain", &answers);
    let mut said = Vec::new();
    drain(&f, &Slow(&f), "a", DRAIN_FOR, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert_eq!(
        said,
        [
            "draining; waiting for #12, #14 to finish",
            "still waiting for #12, #14 after 5m",
            "draining; waiting for #12 to finish",
            "still waiting for #12 after 10m",
            "drained: no cycle runs, and none starts until undrain",
        ]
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
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("exit 78"), "{e}");
}

#[tokio::test]
async fn drain_does_not_replace_a_persons_limit() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("quiet weekend"), "{e}");
    assert!(!f.ran("tehas@a drain"));
}

/// A limit with an end time, its reason written as JSON holds it.
fn a_limit_until(until: &str, reason: &str) -> Output {
    let v = json!({"api": 1, "state": "ok", "cycles": 0, "plan": false, "until": until, "reason": reason});
    limit_shown(&v.to_string())
}

/// What a drain over `limit` says before `tehas drain` first runs, and after.
async fn said_by_a_drain(limit: Output) -> (Vec<String>, Vec<String>) {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[limit]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    let (mut before, mut after) = (Vec::new(), Vec::new());
    drain(&f, &f, "a", DRAIN_FOR, &mut |l: &str| {
        let said = if f.ran("tehas@a drain") {
            &mut after
        } else {
            &mut before
        };
        said.push(l.to_owned());
    })
    .await
    .unwrap();
    (before, after)
}

/// A reason with all that a terminal or a shell could act on.
const HOSTILE: &str = "it's \"held\"\n$(touch x) `id`; \u{1b}[2J\u{202e}!";

/// [`HOSTILE`] as it is shown.
const HOSTILE_SHOWN: &str = r#"it's "held"\u{a}$(touch x) `id`; \u{1b}[2J\u{202e}!"#;

/// What a drain says of a limit of no cycles that ends at `END`: `reason`
/// as it is shown, up to the command that sets it again.
fn replaced_line(reason: &str, aside: &str) -> String {
    format!(
        "it holds a limit industry did not set: 0 cycles until {END}, reason {reason}; the drain replaces it, and an undrain does not put it back. To set it again after the undrain, run as the factory's user{aside}: "
    )
}

/// An end that is ahead.
const END: &str = "2126-10-17T14:05:00Z";

/// What `command` hands to `tehas` in a shell, a word on a line. It writes
/// nothing else and makes no file.
fn words_in_a_shell(command: &str) -> String {
    let dir = testing::TestDir::new("limit-line");
    let shell = format!("tehas() {{ printf '%s\\n' \"$@\"; }}\n{command}");
    let ran = std::process::Command::new("bash")
        .args(["-c", &shell])
        .current_dir(&*dir)
        .output()
        .unwrap();
    assert!(ran.stderr.is_empty(), "{command}");
    assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 0, "{command}");
    String::from_utf8(ran.stdout).unwrap()
}

/// A drain names a limit with an end time that industry did not set, its
/// cycles, its end and its reason, before it replaces it, with the line that
/// sets it again. In a shell that line is one `tehas limit set` with the very
/// reason, letters beyond ASCII too.
#[tokio::test]
async fn a_drain_names_a_persons_limit_with_an_end_before_it_replaces_it() {
    for reason in [
        "held for alpha",
        "tyhjennys: älä käynnistä, Åsa päättää yöllä",
        "it's \"held\"; $(touch x) `touch y` \\ !x",
    ] {
        let (before, after) = said_by_a_drain(a_limit_until(END, reason)).await;
        let word = format!("'{}'", reason.replace('\'', r"'\''"));
        assert_eq!(before.len(), 1, "{before:?}");
        let command = before[0].strip_prefix(&replaced_line(&word, ""));
        let command = command.unwrap_or_else(|| panic!("{before:?}"));
        assert_eq!(
            after,
            ["drained: no cycle runs, and none starts until undrain"]
        );
        assert_eq!(
            words_in_a_shell(command),
            format!("limit\nset\n--cycles\n0\n--plan\noff\n--until\n{END}\n--reason\n{reason}\n")
        );
    }

    let bare = format!(r#"{{"api":1,"state":"ok","cycles":1,"until":"{END}"}}"#);
    let (before, _) = said_by_a_drain(limit_shown(&bare)).await;
    let command = before[0].strip_prefix(&format!(
        "it holds a limit industry did not set: 1 cycle until {END}, no reason; the drain replaces it, and an undrain does not put it back. To set it again after the undrain, run as the factory's user: "
    ));
    assert_eq!(
        words_in_a_shell(command.unwrap_or_else(|| panic!("{before:?}"))),
        format!("limit\nset\n--cycles\n1\n--until\n{END}\n")
    );
}

/// A reason that hides something is shown in plain characters, and the line
/// that sets the limit again leaves it out and says so.
#[tokio::test]
async fn a_reason_that_hides_something_is_not_in_the_line_that_sets_the_limit_again() {
    for (reason, shown) in [
        (HOSTILE, HOSTILE_SHOWN),
        ("älä\u{7}", r"\u{e4}l\u{e4}\u{7}"),
    ] {
        let (before, _) = said_by_a_drain(a_limit_until(END, reason)).await;
        let word = format!("'{}'", shown.replace('\'', r"'\''"));
        let line = replaced_line(&word, " (its reason stands above and is not in the line)");
        let command = before[0].strip_prefix(&line);
        let command = command.unwrap_or_else(|| panic!("{before:?}"));
        assert!(!wire::view_list::hides(&before[0]), "{before:?}");
        assert_eq!(
            words_in_a_shell(command),
            format!("limit\nset\n--cycles\n0\n--plan\noff\n--until\n{END}\n")
        );
    }
}

/// A reason longer than the 200 characters that tehas keeps is cut where it
/// is shown, which is said, and is not in the line that sets the limit again.
/// One of 200 letters is whole in both.
#[tokio::test]
async fn a_reason_longer_than_tehas_keeps_is_cut_and_not_in_the_line() {
    let whole = "ä".repeat(200);
    let (before, _) = said_by_a_drain(a_limit_until(END, &whole)).await;
    let line = replaced_line(&format!("'{whole}'"), "");
    let command = before[0].strip_prefix(&line);
    let words = words_in_a_shell(command.unwrap_or_else(|| panic!("{before:?}")));
    assert!(words.ends_with(&format!("--reason\n{whole}\n")), "{words}");

    for (first, shown) in [("ä", "ä"), ("\u{7}", r"\u{7}")] {
        let kept = "x".repeat(199);
        let long = format!("{first}{kept}{}", "y".repeat(7000));
        let (before, _) = said_by_a_drain(a_limit_until(END, &long)).await;
        let line = replaced_line(
            &format!("'{shown}{kept}' (cut after 200 characters)"),
            " (its reason stands above and is not in the line)",
        );
        let command = before[0].strip_prefix(&line);
        assert_eq!(
            words_in_a_shell(command.unwrap_or_else(|| panic!("{before:?}"))),
            format!("limit\nset\n--cycles\n0\n--plan\noff\n--until\n{END}\n")
        );
    }
}

/// `tehas limit` shows the reason of every limit of the loop's own, so one
/// without a reason is a person's, also when it ends as soon as the loop's do.
#[tokio::test]
async fn a_drain_names_a_limit_with_no_reason_that_ends_within_minutes() {
    let end = (chrono::Utc::now() + chrono::Duration::seconds(60)).format("%Y-%m-%dT%H:%M:%SZ");
    let limit = format!(r#"{{"api":1,"state":"ok","cycles":0,"plan":false,"until":"{end}"}}"#);
    let (before, _) = said_by_a_drain(limit_shown(&limit)).await;
    let named = format!(
        "it holds a limit industry did not set: 0 cycles until {end}, no reason; the drain replaces it"
    );
    assert!(
        before.first().is_some_and(|l| l.starts_with(&named)),
        "{before:?}"
    );
}

/// A limit that the factory cannot read is not taken for none.
#[tokio::test]
async fn a_drain_says_that_it_replaces_a_limit_that_does_not_read() {
    let (before, _) = said_by_a_drain(limit_shown(r#"{"api":1,"state":"unreadable"}"#)).await;
    assert_eq!(
        before,
        [
            "the factory cannot read its limit, so which one it is cannot be told; the drain replaces it"
        ]
    );
}

/// Over a limit of the loop's own, an expired one, a drain or none, a drain
/// says nothing of a limit.
#[tokio::test]
async fn a_drain_over_no_persons_limit_says_nothing_of_one() {
    let expired = r#"{"api":1,"state":"expired","cycles":0,"plan":false,"until":"2026-10-17T14:05:00Z","reason":"held for alpha"}"#;
    for limit in [
        a_limit_until("2126-10-17T14:05:00Z", "industry: room given"),
        limit_shown(expired),
        a_drain(),
        no_limit(),
    ] {
        let (before, after) = said_by_a_drain(limit).await;
        assert!(before.is_empty(), "{before:?}");
        assert_eq!(
            after,
            ["drained: no cycle runs, and none starts until undrain"]
        );
    }
}

/// What an upgrade over `limit` says.
async fn said_by_an_upgrade(limit: &Output) -> Vec<String> {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer(
        "tehas@a limit --json",
        &[limit.clone(), limit.clone(), a_drain()],
    );
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    said
}

/// An upgrade names the limit of a person that its drain replaces, with the
/// line that sets it again, and at its undrain says that it is not put back,
/// without that line a second time.
#[tokio::test]
async fn an_upgrade_names_the_persons_limit_it_replaced_and_gives_its_line_once() {
    let said = said_by_an_upgrade(&a_limit_until(END, "älä käynnistä")).await;
    let gone =
        format!("the limit until {END} that the drain replaced is not put back, as said above");
    in_order(
        &said,
        &[
            &replaced_line("'älä käynnistä'", ""),
            "drained: no cycle runs",
            &gone,
            "undrained: the drain is cleared",
        ],
    );
    let lines = said
        .iter()
        .filter(|l| l.contains("run as the factory's user"));
    assert_eq!(lines.count(), 1, "{said:?}");
}

/// A limit whose end has passed by the undrain is not named there, and over
/// no limit of a person's an upgrade says nothing of one.
#[tokio::test]
async fn an_upgrade_names_no_limit_that_has_ended_or_is_no_persons() {
    let ended = said_by_an_upgrade(&a_limit_until("2026-10-17T14:05:00Z", "held for alpha")).await;
    assert!(
        ended.iter().any(|l| l.contains("the drain replaces it")),
        "{ended:?}"
    );
    assert!(
        !ended.iter().any(|l| l.contains("is not put back")),
        "{ended:?}"
    );

    // Not read, so no end of it was said before the drain.
    let unread = format!(r#"{{"api":1,"state":"unreadable","until":"{END}"}}"#);
    let said = said_by_an_upgrade(&limit_shown(&unread)).await;
    assert!(
        said.iter().any(|l| l.contains("cannot read its limit")),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|l| l.contains("as said above")),
        "{said:?}"
    );

    // Set again by the end of the upgrade: no drain stands to be cleared.
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let stands = a_limit_until(END, "held for alpha");
    f.answer("tehas@a limit --json", &[stands]);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(
        !said.iter().any(|l| l.contains("is not put back")),
        "{said:?}"
    );

    for limit in [a_limit_until(END, "industry: room given"), no_limit()] {
        let said = said_by_an_upgrade(&limit).await;
        assert!(
            !said.iter().any(|l| l.contains("the drain replace")),
            "{said:?}"
        );
    }
}

#[tokio::test]
async fn a_limit_in_an_unknown_state_is_neither_drained_nor_undrained() {
    let unknown = || limit_shown(r#"{"api":1,"state":"frozen","cycles":0}"#);
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[unknown()]);
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("does not know"), "{e}");
    assert!(!f.ran("tehas@a drain"));

    let f = Fake::default();
    f.answer("tehas@a limit --json", &[unknown()]);
    let e = undrain(&f, &f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("does not know"), "{e}");
    assert!(!f.ran("tehas@a limit clear"));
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
    undrain(&f, &f, "a", &mut quiet()).await.unwrap();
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
    let e = undrain(&f, &f, "a", &mut quiet()).await.unwrap_err();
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
    undrain(&f, &f, "a", &mut quiet()).await.unwrap();
    assert!(!f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn undrain_says_the_limit_it_left_and_the_one_it_cleared() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    let mut said = Vec::new();
    undrain(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(said, ["not drained, nothing to clear; its limit: none"]);

    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[limit_shown(
            r#"{"api":1,"state":"ok","cycles":1,"plan":true,"until":"2026-10-17T14:05:00Z","reason":"industry: room given"}"#,
        )],
    );
    let mut said = Vec::new();
    undrain(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        said,
        ["not drained, nothing to clear; its limit: ok until 2026-10-17T14:05:00Z"]
    );

    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_drain()]);
    let mut said = Vec::new();
    undrain(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        f.calls(),
        [
            "tehas@a limit --json",
            "tehas@a limit clear",
            "tehas@a limit --json",
            "tehas@a wake",
            "tehas@a limit --json",
            "tehas@a status --json"
        ],
        "the limit is read again after the clear, a poll asked, and then the status"
    );
    assert_eq!(
        said,
        ["undrained: the drain is cleared and the loop sets its limits again; its limit: none"]
    );
}

/// A drain as the factory's status shows it, held until cleared: the
/// status's limit carries no reason.
fn draining() -> Value {
    drained_limit()
}

/// The status of a factory whose last poll is older than ten minutes.
fn stale(limit: Value) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    v["limit"] = limit;
    v["stale"] = json!(true);
    out(3, &v.to_string(), "")
}

/// A status a poll wrote before the clear: fresh to the loop, but no word
/// of what the factory holds since.
fn before_the_clear(limit: Value) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    v["limit"] = limit;
    v["time"] = json!("2026-01-01T00:00:00Z");
    out(0, &v.to_string(), "")
}

/// The limit a status shows when nothing holds the factory.
fn no_status_limit() -> Value {
    json!({"state": "none"})
}

/// The dispatch timer and the poll an undrain names when no poll shows the
/// factory free.
fn names_the_timer(e: &str) {
    assert!(e.contains("tehas-dispatch.timer"), "{e}");
    assert!(e.contains("tehas wake"), "{e}");
}

/// A factory that was not drained: the undrain asks it for a poll, waits
/// for none, and says what it said before, whatever its status says
/// (tehas-app/tehas-industry#3197). A wake that fails is said and is no
/// failure, so an undrain of a factory that is down exits as before.
#[tokio::test(start_paused = true)]
async fn an_undrain_of_a_factory_not_drained_asks_a_wake_and_exits_as_before() {
    for (wake, status) in [
        (out(0, "", ""), status(no_status_limit())),
        (
            out(1, "", "tehas: down"),
            out(1, "", "tehas: no health file"),
        ),
        (out(0, "", ""), stale(draining())),
    ] {
        let f = Fake::default();
        f.answer("tehas@a limit --json", &[no_limit()]);
        f.answer("tehas@a wake", &[wake]);
        f.answer("tehas@a status --json", &[status]);
        let mut said = Vec::new();
        undrain(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
            .await
            .unwrap();
        assert_eq!(f.calls(), ["tehas@a limit --json", "tehas@a wake"]);
        assert_eq!(
            said.last().map(String::as_str),
            Some("not drained, nothing to clear; its limit: none"),
            "{said:?}"
        );
        assert!(!f.ran("tehas@a limit clear"));
    }
}

/// The clear, then a poll asked and `tehas limit` checked, then a status
/// written after the clear that shows no limit ends the undrain. A status
/// written before the clear is no word, even with no limit in it.
#[tokio::test(start_paused = true)]
async fn an_undrain_ends_on_a_status_newer_than_its_clear_that_shows_no_limit() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer(
        "tehas@a status --json",
        &[
            before_the_clear(no_status_limit()),
            status(no_status_limit()),
        ],
    );
    let mut said = Vec::new();
    undrain(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        f.calls(),
        [
            "tehas@a limit --json",
            "tehas@a limit clear",
            "tehas@a limit --json",
            "tehas@a wake",
            "tehas@a limit --json",
            "tehas@a status --json",
            "tehas@a status --json",
        ]
    );
    assert_eq!(
        said,
        ["undrained: the drain is cleared and the loop sets its limits again; its limit: none"]
    );
}

/// No status newer than the clear shows the factory free within two of the
/// dispatcher's polls: the undrain fails, names the dispatch timer and the
/// poll to ask, clears nothing again, and never says the factory is
/// undrained. A status that holds, is stale, was written before the clear
/// or does not read is waited out the same way.
#[tokio::test(start_paused = true)]
async fn an_undrain_with_no_poll_after_its_clear_fails_naming_the_timer() {
    for (status, words) in [
        (status(draining()), "its status still holds it"),
        (
            stale(draining()),
            "no poll has written its status since the clear",
        ),
        (
            before_the_clear(no_status_limit()),
            "no poll has written its status since the clear",
        ),
        (
            out(1, "", "tehas: no health file"),
            "its status does not read",
        ),
    ] {
        let f = Fake::default();
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.answer("tehas@a status --json", &[status]);
        let began = tokio::time::Instant::now();
        let mut said = Vec::new();
        let e = undrain(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
            .await
            .unwrap_err();
        assert!(tokio::time::Instant::now() - began >= Duration::from_secs(4 * 60));
        assert!(e.contains(words), "{e}");
        assert!(e.contains("after 4m"), "{e}");
        names_the_timer(&e);
        assert!(f.ran("tehas@a wake"), "{:#?}", f.calls());
        assert!(!said.iter().any(|l| l.contains("undrained")), "{said:?}");
        let clears = f
            .calls()
            .iter()
            .filter(|c| *c == "tehas@a limit clear")
            .count();
        assert_eq!(clears, 1, "{:#?}", f.calls());
        let reads = f
            .calls()
            .iter()
            .filter(|c| *c == "tehas@a status --json")
            .count();
        assert!(reads <= 17, "at most every 15 s: {reads}");
    }
}

/// A drain or a person's hold placed while the undrain waits is kept:
/// nothing clears it, and the undrain fails saying it stands. One that
/// `tehas limit` already shows just after the clear is kept the same way.
#[tokio::test(start_paused = true)]
async fn a_hold_placed_while_the_undrain_waits_is_kept() {
    for placed in [a_drain(), a_persons_limit()] {
        // Placed during the wait: a poll after the clear shows it.
        let f = Fake {
            clear_keeps: true,
            ..Fake::default()
        };
        f.answer(
            "tehas@a limit --json",
            &[a_drain(), no_limit(), no_limit(), placed.clone()],
        );
        f.answer(
            "tehas@a status --json",
            &[before_the_clear(draining()), status(draining())],
        );
        let mut said = Vec::new();
        let e = undrain(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
            .await
            .unwrap_err();
        assert!(e.contains("nothing is cleared"), "{e}");
        assert!(!said.iter().any(|l| l.contains("undrained")), "{said:?}");
        let clears = f
            .calls()
            .iter()
            .filter(|c| *c == "tehas@a limit clear")
            .count();
        assert_eq!(clears, 1, "{:#?}", f.calls());

        // Placed between the clear's own check and the poll asked.
        let f = Fake {
            clear_keeps: true,
            ..Fake::default()
        };
        f.answer("tehas@a limit --json", &[a_drain(), no_limit(), placed]);
        let e = undrain(&f, &f, "a", &mut quiet()).await.unwrap_err();
        assert!(e.contains("nothing is cleared"), "{e}");
        assert!(!f.ran("tehas@a status --json"), "{:#?}", f.calls());
        let clears = f
            .calls()
            .iter()
            .filter(|c| *c == "tehas@a limit clear")
            .count();
        assert_eq!(clears, 1, "{:#?}", f.calls());
    }
}

/// A person's hold is never cleared, whatever the status says.
#[tokio::test]
async fn an_undrain_keeps_a_persons_hold_while_the_status_holds() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    f.answer("tehas@a status --json", &[status(draining())]);
    let e = undrain(&f, &f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("a person set it"), "{e}");
    assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
}

#[tokio::test]
async fn an_undrain_whose_clear_did_not_take_fails() {
    let f = Fake {
        clear_keeps: true,
        ..Fake::default()
    };
    f.answer("tehas@a limit --json", &[a_drain()]);
    let mut said = Vec::new();
    let e = undrain(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap_err();
    assert!(e.contains("still holds its drain"), "{e}");
    assert!(said.is_empty(), "no undrained line: {said:?}");
}

#[tokio::test]
async fn an_undrain_that_cannot_read_the_limit_after_the_clear_fails() {
    for after in [
        out(1, "", "tehas: limit file unreadable"),
        limit_shown(r#"{"api":1,"state":"unreadable"}"#),
        // A state industry does not know.
        limit_shown(r#"{"api":1,"state":"frozen"}"#),
        a_persons_limit(),
    ] {
        let f = Fake {
            clear_keeps: true,
            ..Fake::default()
        };
        f.answer("tehas@a limit --json", &[a_drain(), after]);
        let e = undrain(&f, &f, "a", &mut quiet()).await.unwrap_err();
        assert!(e.starts_with("tehas limit clear ran, but"), "{e}");
    }
}

// --- The hold note -----------------------------------------------------------

#[tokio::test]
async fn a_drain_with_a_reason_is_held_until_undrain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    let mut said = Vec::new();
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("the owner keeps it down for the move")),
        DRAIN_FOR,
        None,
        &mut |l: &str| said.push(l.to_owned()),
    )
    .await
    .unwrap();
    let held = f.held("a").expect("a note");
    assert_eq!(
        provision::shown(Some(&held)),
        "held drained since 2026-11-01T10:00:00Z by tehas: the owner keeps it down for the move"
    );
    assert!(said.iter().all(|l| !l.contains("hold note")), "{said:?}");

    f.answer("tehas@a limit --json", &[a_drain()]);
    let mut said = Vec::new();
    undrain_held(&f, &f, "a", None, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(f.held("a"), None, "undrain clears the note");
    assert_eq!(provision::shown(None), "not held");
    assert_eq!(said.last().unwrap(), "the hold note is cleared");
}

#[tokio::test]
async fn a_drain_without_a_reason_says_so() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(&f, &f, "a", &asked(None), DRAIN_FOR, None, &mut quiet())
        .await
        .unwrap();
    assert_eq!(
        f.held("a").unwrap().line(),
        "drained since 2026-11-01T10:00:00Z by tehas: no reason given"
    );
}

#[tokio::test(start_paused = true)]
async fn a_drain_that_stops_waiting_keeps_its_note() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[12])]);
    let bound = Duration::from_secs(u64::from(DRAIN_WAIT) * 2);
    drain_held(
        &f,
        &Slow(&f),
        "a",
        &asked(Some("move")),
        bound,
        None,
        &mut quiet(),
    )
    .await
    .unwrap_err();
    assert_eq!(f.held("a").unwrap().reason.as_deref(), Some("move"));
}

#[tokio::test]
async fn a_refused_drain_leaves_no_note() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("move")),
        DRAIN_FOR,
        None,
        &mut quiet(),
    )
    .await
    .unwrap_err();
    assert_eq!(f.held("a"), None);
    assert!(f.port().never(|c| matches!(c, Call::SetNote(..))));
}

/// A note whose write got no answer may have been kept: the drain stands,
/// and the person is told the sweep may not show why.
#[tokio::test]
async fn a_note_write_that_times_out_leaves_the_drain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    f.port()
        .lose_answer(Op::SetNote, Times::Once, LostAs::NoAnswer);
    let mut said = Vec::new();
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("move")),
        DRAIN_FOR,
        None,
        &mut |l: &str| said.push(l.to_owned()),
    )
    .await
    .unwrap();
    assert!(
        said.iter()
            .any(|l| l
                == "incus: no answer in 25s; the drain holds, but the sweep will not show why"),
        "{said:?}"
    );
    assert_eq!(
        f.held("a").and_then(|h| h.reason).as_deref(),
        Some("move"),
        "the write was carried out"
    );
}

#[tokio::test]
async fn an_undrain_that_fails_keeps_the_note() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("move")),
        DRAIN_FOR,
        None,
        &mut quiet(),
    )
    .await
    .unwrap();
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a limit clear", &[out(1, "", "tehas: no")]);
    undrain_held(&f, &f, "a", None, &mut quiet())
        .await
        .unwrap_err();
    assert!(f.held("a").is_some());
}

/// The hold note goes once the clear of the drain is confirmed, before the
/// wait for a poll: an undrain whose wait runs out, or whose status does
/// not read, fails naming the timer and still leaves no note behind of a
/// drain that is gone.
#[tokio::test(start_paused = true)]
async fn an_undrain_whose_wait_fails_still_clears_the_note() {
    for status in [status(draining()), out(1, "", "tehas: no health file")] {
        let f = Fake::default();
        f.answer("tehas@a limit --json", &[no_limit()]);
        f.answer("tehas@a drain", &[drain_answer(&[])]);
        drain_held(
            &f,
            &f,
            "a",
            &asked(Some("move")),
            DRAIN_FOR,
            None,
            &mut quiet(),
        )
        .await
        .unwrap();
        assert!(f.held("a").is_some());
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.answer("tehas@a status --json", &[status]);
        let e = undrain_held(&f, &f, "a", None, &mut quiet())
            .await
            .unwrap_err();
        names_the_timer(&e);
        assert_eq!(f.held("a"), None, "the note went with the drain: {e}");
    }
}

// --- A person's undrain and the upgrade's mark ---------------------------------

/// `industry factory undrain` on a factory an upgrade left drained takes
/// the mark off, then the drain.
#[tokio::test]
async fn a_persons_undrain_clears_the_upgrade_mark_then_the_drain() {
    let f = Fake::default();
    f.drain_note("upgrade");
    f.answer("tehas@a limit --json", &[a_drain()]);
    undrain_asked(&f, &f, "a", None, &mut quiet())
        .await
        .unwrap();
    in_order(
        &f.calls(),
        &["port clear note a Drain", "tehas@a limit clear"],
    );
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// A mark that cannot be cleared stops the undrain before anything else:
/// the loop gives no limit to a factory under the mark, so one undrained
/// with it on would get none again. The drain and the mark are kept.
#[tokio::test]
async fn a_persons_undrain_whose_mark_does_not_clear_keeps_the_drain() {
    let f = Fake::default();
    f.drain_note("upgrade");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.port().fail(
        Op::ClearNote,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    let e = undrain_asked(&f, &f, "a", None, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("permission denied"), "{e}");
    assert!(e.contains("the drain is kept"), "{e}");
    assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    assert_eq!(upgrade_marked(&f, "a"), Ok(true));
}

/// A mark that does not read stops the undrain before anything else, as
/// the loop reads such a factory as marked: the drain is kept.
#[tokio::test]
async fn a_persons_undrain_whose_mark_does_not_read_keeps_the_drain() {
    let f = Fake::default();
    f.drain_note("upgrade");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.port().fail(
        Op::Note,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    let e = undrain_asked(&f, &f, "a", None, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("permission denied"), "{e}");
    assert!(e.contains("did not read"), "{e}");
    assert!(e.contains("the drain is kept"), "{e}");
    assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    assert!(
        f.port()
            .never(|c| matches!(c, Call::ClearNote(_, Note::Drain)))
    );
    assert_eq!(upgrade_marked(&f, "a"), Ok(true));
}

/// With no mark the undrain is the plain one: nothing is cleared but the
/// drain and the hold note.
#[tokio::test]
async fn a_persons_undrain_with_no_mark_is_the_plain_undrain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("move")),
        DRAIN_FOR,
        None,
        &mut quiet(),
    )
    .await
    .unwrap();
    f.answer("tehas@a limit --json", &[a_drain()]);
    let mut said = Vec::new();
    undrain_asked(&f, &f, "a", None, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert!(f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    assert_eq!(f.held("a"), None);
    assert_eq!(said.last().unwrap(), "the hold note is cleared");
    assert!(
        f.port()
            .never(|c| matches!(c, Call::ClearNote(_, Note::Drain)))
    );
}

#[tokio::test]
async fn a_stop_marks_the_drains_note_stopped_and_a_start_unmarks_it() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("move")),
        DRAIN_FOR,
        None,
        &mut quiet(),
    )
    .await
    .unwrap();
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    let later = Hold {
        since: "2026-11-01T11:00:00Z".to_owned(),
        ..asked(None)
    };
    stop(&f, &f, "a", later, &mut quiet()).await.unwrap();
    assert_eq!(
        f.held("a").unwrap().line(),
        "stopped since 2026-11-01T10:00:00Z by tehas: move",
        "held since the drain, with its reason"
    );

    assert_eq!(f.port().presence(&a()), Presence::Stopped);
    start(&f, "a", &mut quiet()).unwrap();
    assert_eq!(
        f.held("a").unwrap().line(),
        "drained since 2026-11-01T10:00:00Z by tehas: move",
        "the drain still holds after a start"
    );
}

#[tokio::test]
async fn a_stop_with_a_reason_replaces_the_drains() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("move")),
        DRAIN_FOR,
        None,
        &mut quiet(),
    )
    .await
    .unwrap();
    f.at(Presence::Stopped);
    stop(&f, &f, "a", asked(Some("down for the night")), &mut quiet())
        .await
        .unwrap();
    assert_eq!(
        f.held("a").unwrap().reason.as_deref(),
        Some("down for the night")
    );
}

#[test]
fn a_note_that_does_not_read_is_an_error() {
    let f = Fake::default();
    f.port().set_note(&name(), Note::Hold, "{not json").unwrap();
    let e = provision::hold_read(&f, "a").unwrap_err();
    assert!(e.starts_with("the hold note on a does not read: "), "{e}");
    f.port().fail(
        Op::Note,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    assert!(provision::hold_read(&f, "a").is_err());
    f.at(Presence::Missing);
    assert_eq!(
        provision::hold_read(&f, "a"),
        Ok(None),
        "no machine holds no note"
    );
}

#[test]
fn a_reason_stays_one_line_of_a_report() {
    assert!(provision::check_reason("down for the move").is_ok());
    assert!(provision::check_reason("  ").is_err());
    assert!(provision::check_reason("one\ntwo").is_err());
    assert!(provision::check_reason("one\ttwo").is_err());
    assert!(provision::check_reason(&"x".repeat(provision::HOLD_REASON_MAX + 1)).is_err());
    assert!(provision::check_reason(&"x".repeat(provision::HOLD_REASON_MAX)).is_ok());
}

#[test]
fn a_note_names_a_login_or_unknown() {
    assert_eq!(provision::who(Some("tehas")), "tehas");
    assert_eq!(provision::who(Some("")), "unknown");
    assert_eq!(provision::who(Some("a b")), "unknown");
    assert_eq!(provision::who(Some("x\n")), "unknown");
    assert_eq!(provision::who(None), "unknown");
}

// --- Start ------------------------------------------------------------------

#[test]
fn start_starts_a_stopped_machine_only() {
    let f = Fake::default();
    f.at(Presence::Stopped);
    start(&f, "a", &mut quiet()).unwrap();
    assert!(f.did(&Call::Start(a())));
    assert_eq!(f.port().presence(&a()), Presence::Running);

    let f = Fake::default();
    start(&f, "a", &mut quiet()).unwrap();
    assert!(f.port().never(|c| matches!(c, Call::Start(_))));

    let f = Fake::default();
    f.at(Presence::Missing);
    let e = start(&f, "a", &mut quiet()).unwrap_err();
    assert!(e.contains("industry factory create a"), "{e}");
    // Gone by the state and by the strict read alike, and no start.
    assert_eq!(f.port().calls(), [Call::State(a()), Call::Exists(a())]);
}

// --- Stop (rule 3) ----------------------------------------------------------

#[tokio::test]
async fn stop_stops_a_drained_machine() {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain --wait", &[drain_answer(&[])]);
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    assert!(f.did(&Call::Stop(a())));
}

#[tokio::test]
async fn stop_reads_a_status_that_exits_3() {
    let f = Fake::default();
    let drained = status(drained_limit());
    f.answer(
        "tehas@a status --json",
        &[out(3, &String::from_utf8(drained.stdout).unwrap(), "")],
    );
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain --wait", &[drain_answer(&[])]);
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    assert!(f.did(&Call::Stop(a())));
}

#[tokio::test]
async fn stop_refuses_a_factory_that_is_not_drained() {
    let f = Fake::default();
    f.answer(
        "tehas@a status --json",
        &[status(
            json!({"state": "ok", "cycles": 0, "plan": false, "until": "2026-10-17T14:05:00Z"}),
        )],
    );
    f.answer(
        "tehas@a limit --json",
        &[limit_shown(
            r#"{"api":1,"state":"ok","cycles":0,"plan":false,"until":"2026-10-17T14:05:00Z"}"#,
        )],
    );
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("industry factory drain a"), "{e}");
    assert!(!f.ran("tehas@a drain"), "stop does not start a drain");
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
}

#[tokio::test]
async fn stop_refuses_while_a_cycle_runs() {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain --wait", &[drain_answer(&[12])]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("#12"), "{e}");
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
}

/// What `tehas drain --wait` says while a poll has its lock for the whole wait:
/// not drained, and no cycle that it counts.
fn a_poll_runs() -> Output {
    let limit = json!({"state": "ok", "cycles": 0, "plan": false, "reason": "draining"});
    let v = json!({"api": 1, "drained": false, "running": [], "limit": limit});
    out(3, &v.to_string(), "")
}

/// A stop just after a drain waits for the poll that the drain asked for, says
/// so once, and stops the machine when the poll is over, however much longer
/// than one command's bound it runs.
#[tokio::test(start_paused = true)]
async fn stop_waits_for_a_poll_and_then_stops_the_machine() {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    let mut polls = vec![a_poll_runs(); 13];
    polls.push(drain_answer(&[]));
    f.answer("tehas@a drain --wait", &polls);
    let began = tokio::time::Instant::now();
    let mut said = Vec::new();
    stop(&f, &Slow(&f), "a", asked(None), &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert!(began.elapsed() > 3 * provision::RUN_TIMEOUT);
    assert_eq!(
        said[..2],
        [
            "the factory cannot say yet which cycles run: a poll of it may hold the lock, a cycle \
             may have ended without its record, or the folder of its cycles or its state store \
             cannot be read (tehas drain on the factory names the next step); waiting for its \
             answer",
            "stopped"
        ]
    );
    assert!(f.did(&Call::Stop(a())));
}

/// A factory that answers at once that it is not drained and runs no cycle is
/// not asked without a pause.
#[tokio::test(start_paused = true)]
async fn a_stop_pauses_between_two_asks_that_are_answered_at_once() {
    struct AtOnce<'a>(&'a Fake, std::sync::atomic::AtomicUsize);
    impl Backend for AtOnce<'_> {
        async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
            let asked = self.1.fetch_add(1, Ordering::Relaxed);
            assert!(asked < 1000, "asked again and again without a pause");
            Backend::run(self.0, factory, args).await
        }
    }
    let f = Fake::default();
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain --wait", &[a_poll_runs()]);
    let on = AtOnce(&f, 0.into());
    let e = stop(&f, &on, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("after 10m the factory cannot say"), "{e}");
    let asks = provision::lifecycle::POLL_FOR.as_secs() / u64::from(DRAIN_WAIT) + 1;
    assert_eq!(
        f.calls()
            .iter()
            .filter(|c| c.contains("drain --wait"))
            .count() as u64,
        asks
    );
}

/// A poll that outlasts the bound: the machine is not stopped, no cycle is, and
/// the words say that the factory stays drained. A cycle that the poll started
/// refuses the stop at once.
#[tokio::test(start_paused = true)]
async fn stop_gives_up_on_a_poll_at_its_bound_and_refuses_a_cycle_it_started() {
    for (then, says, waits) in [
        (
            a_poll_runs(),
            "after 10m the factory cannot say yet which cycles run: a poll of it may hold the \
             lock, a cycle may have ended without its record, or the folder of its cycles or its \
             state store cannot be read (tehas drain on the factory names the next step); nothing was changed, and the factory stays drained: run the same command again",
            provision::lifecycle::POLL_FOR,
        ),
        (
            drain_answer(&[12]),
            "cycles still run: #12",
            Duration::from_secs(10),
        ),
    ] {
        let f = Fake::default();
        f.answer("tehas@a status --json", &[status(drained_limit())]);
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.answer("tehas@a drain --wait", &[a_poll_runs(), then]);
        let began = tokio::time::Instant::now();
        let e = tokio::time::timeout(
            2 * provision::lifecycle::POLL_FOR,
            stop(&f, &Slow(&f), "a", asked(None), &mut quiet()),
        )
        .await
        .expect("the wait has a bound")
        .unwrap_err();
        assert_eq!(e, says);
        assert_eq!(began.elapsed(), waits, "{says}");
        assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
    }
}

/// A person's limit until cleared with cycles 0, and a limit in a state
/// industry does not know, are not industry's drain: the stop refuses them,
/// and never asks `tehas drain`, which would replace them with a drain.
#[tokio::test]
async fn stop_never_drains_over_a_limit_that_is_not_industrys_drain() {
    for (limit, says) in [
        (
            r#"{"api":1,"state":"ok","cycles":0,"plan":true,"reason":"maintenance by ops"}"#,
            "maintenance by ops",
        ),
        (
            r#"{"api":1,"state":"frozen","cycles":0,"reason":"draining"}"#,
            "does not know",
        ),
    ] {
        let f = Fake::default();
        f.answer("tehas@a status --json", &[status(drained_limit())]);
        f.answer("tehas@a limit --json", &[limit_shown(limit)]);
        f.answer("tehas@a drain --wait", &[drain_answer(&[])]);
        let e = stop(&f, &f, "a", asked(None), &mut quiet())
            .await
            .unwrap_err();
        assert!(e.contains(says), "{says} in {e}");
        assert!(!f.ran("tehas@a drain"), "{says}: no drain over it");
        assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
    }
}

/// The status is the last poll's, so it can predate a drain placed a
/// moment ago. The stop judges the drain by the limit the factory holds
/// now and the cycles it runs now, never by that poll: a drain that the
/// status does not show yet passes, and the stop still refuses when no
/// drain is held or a cycle runs.
#[tokio::test]
async fn stop_judges_the_drain_by_the_limit_now_not_the_last_poll() {
    let before = || status(json!({"state": "none"}));

    // Drained a moment ago: the poll has not seen it, the limit has.
    let f = Fake::default();
    f.answer("tehas@a status --json", &[before()]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain --wait", &[drain_answer(&[])]);
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    assert!(f.did(&Call::Stop(a())));

    // No drain held, now or at the poll: refused, and no drain placed.
    let f = Fake::default();
    f.answer("tehas@a status --json", &[before()]);
    f.answer("tehas@a limit --json", &[no_limit()]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert_eq!(e, "not drained: run industry factory drain a first");
    assert!(!f.ran("tehas@a drain"), "stop does not start a drain");
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));

    // Undrained since the poll that showed the drain: refused too.
    let f = Fake::default();
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[no_limit()]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert_eq!(e, "not drained: run industry factory drain a first");
    assert!(!f.ran("tehas@a drain"), "stop does not start a drain");
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));

    // Drained a moment ago with a cycle still running: refused.
    let f = Fake::default();
    f.answer("tehas@a status --json", &[before()]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain --wait", &[drain_answer(&[12])]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert_eq!(e, "cycles still run: #12");
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
}

/// A person's limit of 0 cycles that lasts until cleared holds the factory
/// as a drain does, but it is not one: the stop asks for tehas drain's own
/// limit, so it refuses, places no drain over the person's limit, stops
/// nothing and keeps no note.
#[tokio::test]
async fn stop_refuses_a_persons_lasting_limit_of_0_cycles() {
    for (shown, said) in [
        (
            r#"{"api":1,"state":"ok","cycles":0,"plan":false,"reason":"quiet weekend"}"#,
            "\"quiet weekend\"",
        ),
        (
            r#"{"api":1,"state":"ok","cycles":0,"plan":false}"#,
            "\"no reason\"",
        ),
    ] {
        let f = Fake::default();
        f.answer("tehas@a status --json", &[status(drained_limit())]);
        f.answer("tehas@a limit --json", &[limit_shown(shown)]);
        f.answer("tehas@a drain --wait", &[drain_answer(&[])]);
        let e = stop(&f, &f, "a", asked(None), &mut quiet())
            .await
            .unwrap_err();
        assert!(e.starts_with("not drained: "), "{e}");
        assert!(e.contains("a person set"), "{e}");
        assert!(e.contains(said), "{e}");
        assert!(e.contains("industry factory drain a"), "{e}");
        assert!(!f.ran("tehas@a drain"), "stop places no drain: {e}");
        assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
        assert_eq!(f.held("a"), None, "no note kept");
    }
}

#[tokio::test]
async fn stop_refuses_when_the_factory_cannot_say() {
    let f = Fake::default();
    f.answer(
        "tehas@a status --json",
        &[out(78, "", "tehas: no instance")],
    );
    assert!(stop(&f, &f, "a", asked(None), &mut quiet()).await.is_err());
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
}

/// Machines that cannot be reached stop nothing: the stop fails with what
/// was said, before it asks the factory anything, and keeps no note.
#[tokio::test]
async fn stop_fails_when_the_machines_cannot_be_reached() {
    let f = Fake::default();
    f.port().unreachable();
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert_eq!(e, "cannot reach the machine host");
    assert!(!f.ran("tehas@"));
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));

    // Reached for the state, not for the stop itself.
    let f = Fake::default();
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain --wait", &[drain_answer(&[])]);
    f.port().fail(
        Op::Stop,
        Times::Always,
        Fault::Unreachable(Said::new("cannot reach the machine host")),
    );
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert_eq!(e, "cannot reach the machine host");
    assert_eq!(f.port().presence(&a()), Presence::Running);
    assert!(f.port().never(|c| matches!(c, Call::SetNote(..))));
}

#[tokio::test]
async fn a_stopped_machine_is_left_as_it_is() {
    let f = Fake::default();
    f.at(Presence::Stopped);
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
    assert!(!f.ran("tehas@"));
    assert!(
        f.held("a").is_some_and(|h| h.stopped),
        "a stop on purpose is noted"
    );
}

// --- Destroy ----------------------------------------------------------------

#[tokio::test]
async fn destroy_needs_the_disk_named() {
    let f = Fake::default();
    f.at(Presence::Stopped);
    let e = destroy(&f, &f, "a", false, &mut quiet()).await.unwrap_err();
    assert!(e.contains("--delete-disk"), "{e}");
    assert!(f.calls().is_empty(), "refused before asking anything");
}

#[tokio::test]
async fn destroy_deletes_only_a_stopped_machine() {
    // A running machine whose factory answers normally is refused: the
    // everyday path of a healthy machine is unchanged.
    let f = Fake::default();
    let e = destroy(&f, &f, "a", true, &mut quiet()).await.unwrap_err();
    assert!(e.contains("industry factory stop a"), "{e}");
    assert!(f.port().never(|c| matches!(c, Call::Delete(..))));

    let f = Fake::default();
    f.at(Presence::Stopped);
    destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
    assert_eq!(f.port().calls().last(), Some(&Call::Delete(a(), Force::No)));
    assert_eq!(f.port().presence(&a()), Presence::Missing);

    let f = Fake::default();
    f.at(Presence::Missing);
    destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
    assert!(f.port().never(|c| matches!(c, Call::Delete(..))));
    // Gone by the state and by the strict read alike, and no delete.
    assert_eq!(f.port().calls(), [Call::State(a()), Call::Exists(a())]);
}

/// The machine's own words for a create that stopped before the instance
/// was pushed: `tehas limit` cannot source its `instance.env`.
fn no_instance_limit() -> Output {
    out(
        78,
        "",
        "/home/tehas/.config/tehas/instance.env: line 3: \
         /home/tehas/.config/tehas/instance.env: No such file or directory",
    )
}

/// The machine's own words for a create that stopped before the first
/// boot came up: `tehas status` has no health file, the dispatcher never
/// ran.
fn no_health_status() -> Output {
    out(
        3,
        "",
        "no health file at /home/tehas/tehas/live/health.json yet: \
         the dispatcher has not run",
    )
}

/// A machine whose create stopped early has nothing to drain: the drain
/// says drained in one plain line, names the next step, and runs no
/// drain and keeps no hold note.
#[tokio::test]
async fn drain_passes_on_a_machine_that_holds_no_instance() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_instance_limit()]);
    let mut said = Vec::new();
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("first boot broke")),
        DRAIN_FOR,
        None,
        &mut |l: &str| said.push(l.to_owned()),
    )
    .await
    .unwrap();
    assert_eq!(said.len(), 1, "one plain line: {said:?}");
    assert!(said[0].starts_with("drained"), "{said:?}");
    assert!(said[0].contains("no instance"), "{said:?}");
    assert!(said[0].contains("create"), "{said:?}");
    assert!(!f.ran("tehas@a drain"), "nothing to drain runs no drain");
    assert!(
        f.held("a").is_none(),
        "a machine that never ran keeps no hold note"
    );
}

/// A real read failure of an instance that is there still stops the
/// drain: only the factory's own words for a machine with no instance
/// pass, and they are told apart from a failure that is not their shape.
#[tokio::test]
async fn a_real_read_failure_of_an_instance_that_is_there_still_stops_a_drain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[out(1, "", "cannot reach tehas")]);
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("exit 1"), "{e}");
    assert!(!f.ran("tehas@a drain"));
}

/// The runner may keep two lines of a factory's `tehas`. The words for a
/// machine with no instance count in the first alone: spread over both they
/// are another failure, and the drain stops.
#[tokio::test]
async fn the_words_for_no_instance_are_read_in_one_line() {
    let first = String::from("tehas: /home/tehas/.config/tehas/instance.env: line 3 does not read");
    let f = Fake::default();
    let spread = format!("{first} / cat: /tmp/x: No such file or directory");
    f.answer("tehas@a limit --json", &[out(78, "", &spread)]);
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains(&format!("exit 78: it said \"{spread}\"")), "{e}");
    assert!(!f.ran("tehas@a drain"));

    let f = Fake::default();
    let mut words = no_instance_limit();
    words.stderr += " / tehas: run install.sh";
    f.answer("tehas@a limit --json", &[words]);
    drain(&f, &f, "a", DRAIN_FOR, &mut quiet()).await.unwrap();
    assert!(!f.ran("tehas@a drain"));

    // Of a program that is gone too, whose words end their line.
    let f = no_program_but_an_instance();
    let mut words = no_program();
    words.stderr += " / more";
    f.answer("tehas@a limit --json", &[words]);
    let mut said = Vec::new();
    drain(&f, &f, "a", DRAIN_FOR, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert!(said[0].contains("no tehas program"), "{said:?}");
    assert!(!f.ran("tehas@a drain"));
}

/// The stop of a half-created machine is idempotent: the status read's
/// own words for a machine whose dispatcher never ran stop it through
/// the port and exit as done.
#[tokio::test]
async fn stop_stops_a_machine_whose_factory_never_came_up() {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[no_health_status()]);
    let mut said = Vec::new();
    stop(&f, &f, "a", asked(None), &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert!(f.did(&Call::Stop(a())), "the half-created machine stops");
    assert!(said.iter().any(|l| l.starts_with("stopped")), "{said:?}");
    assert!(
        f.held("a").is_some_and(|h| h.stopped),
        "a stop on purpose is noted"
    );
    assert!(
        !f.ran("tehas@a drain"),
        "no drain is placed on a factory with no instance"
    );
}

/// The two shapes belong to their own commands and their own exits. A
/// half-created word from the wrong command or at the wrong exit is a
/// real failure: it keeps stopping the drain and the stop, and nothing
/// runs or is stopped on the machine.
#[tokio::test]
async fn a_half_created_word_from_the_wrong_command_or_exit_is_a_real_failure() {
    // The instance words at the wrong exit are refused by the drain.
    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[out(
            1,
            "",
            "/home/tehas/.config/tehas/instance.env: line 3: \
             /home/tehas/.config/tehas/instance.env: No such file or directory",
        )],
    );
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("exit 1"), "{e}");
    assert!(!f.ran("tehas@a drain"));

    // The health words belong to the status command only: the drain
    // meets them at the limit read and refuses them whatever the exit.
    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[out(
            3,
            "",
            "no health file at /home/tehas/tehas/live/health.json yet: \
             the dispatcher has not run",
        )],
    );
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("exit 3"), "{e}");
    assert!(!f.ran("tehas@a drain"));

    // The instance words belong to the limit command only: the stop
    // meets them at the status read and keeps the machine stopped or
    // running as it is.
    let f = Fake::default();
    f.answer("tehas@a status --json", &[no_instance_limit()]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("exit 78"), "{e}");
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));

    // The health words at the wrong exit keep the stop too.
    let f = Fake::default();
    f.answer(
        "tehas@a status --json",
        &[out(
            1,
            "",
            "no health file at /home/tehas/tehas/live/health.json yet: \
             the dispatcher has not run",
        )],
    );
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("exit 1"), "{e}");
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
}

/// A create that stopped before the launch leaves no machine at all: the
/// stop says so and is done, without a note and without asking the
/// factory anything.
#[tokio::test]
async fn stop_says_nothing_to_stop_when_the_machine_was_never_made() {
    let f = Fake::default();
    f.at(Presence::Missing);
    let mut said = Vec::new();
    stop(&f, &f, "a", asked(None), &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert!(
        said.iter().any(|l| l.contains("nothing to stop")),
        "{said:?}"
    );
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
    assert!(f.port().never(|c| matches!(c, Call::SetNote(..))));
    assert!(
        f.held("a").is_none(),
        "nothing holds a machine that is not there"
    );
    assert!(!f.ran("tehas@"));
}

/// A running machine is forced away only when both factory reads answer
/// their own shape: the status read for the dispatcher that never ran,
/// and the limit read for the instance that was never pushed. The machine
/// names no cycle either, so the forced delete stops nothing (rule 3
/// holds) and the machine goes with its disk without a stop first.
#[tokio::test]
async fn destroy_takes_a_running_machine_whose_factory_never_came_up() {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[no_health_status()]);
    f.answer("tehas@a limit --json", &[no_instance_limit()]);
    let mut said = Vec::new();
    destroy(&f, &f, "a", true, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        f.port().calls().last(),
        Some(&Call::Delete(a(), Force::Yes))
    );
    assert_eq!(f.port().presence(&a()), Presence::Missing);
    assert!(said.iter().any(|l| l.starts_with("destroyed")), "{said:?}");
    assert!(
        !f.ran("tehas@a drain"),
        "no drain is placed on a dead factory"
    );
}

/// The status words alone do not prove the machine holds no instance: a
/// dispatcher can stay down on a machine that ran. Only when the limit
/// read answers its own shape too is the machine forced away. When the
/// limit read answers a limit of its own, the destroy asks the no-force
/// delete, the port refuses the running machine, and the person is sent
/// the usual way. Nothing forceful is asked and the machine survives.
#[tokio::test]
async fn destroy_never_forces_on_the_status_words_alone() {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[no_health_status()]);
    f.answer("tehas@a limit --json", &[no_limit()]);
    let e = destroy(&f, &f, "a", true, &mut quiet()).await.unwrap_err();
    assert!(e.contains("industry factory stop a"), "{e}");
    assert!(
        f.port().never(|c| matches!(c, Call::Delete(_, Force::Yes))),
        "the force is never asked without the limit's own shape"
    );
    assert!(f.did(&Call::Delete(a(), Force::No)), "the delete is asked");
    assert_eq!(f.port().presence(&a()), Presence::Running);
    assert!(!f.ran("tehas@a drain"));
}

/// What `runuser` says, at exit 1, when the factory's program is not in
/// its user's home: the words of a machine whose create stopped during the
/// install, before tehas was there (tehas-app/tehas-industry#3179).
fn no_program() -> Output {
    out(
        1,
        "",
        "runuser: failed to execute /home/tehas/tehas/bin/tehas: No such file or directory",
    )
}

/// A create that stopped during the install leaves a running machine with
/// no tehas in the factory user's home: no cycle can run there. The stop
/// takes it as a factory that never came up and stops the machine, with
/// no drain; the destroy, whose two reads both meet the missing program,
/// takes the running machine away with its disk
/// (tehas-app/tehas-industry#3179).
#[tokio::test]
async fn a_machine_whose_create_stopped_in_the_install_is_stopped_and_destroyed() {
    let f = Fake::default();
    instance_there(&f, 1);
    f.answer("tehas@a status --json", &[no_program()]);
    let mut said = Vec::new();
    stop(&f, &f, "a", asked(None), &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert!(f.did(&Call::Stop(a())), "the half-installed machine stops");
    assert!(said.iter().any(|l| l.starts_with("stopped")), "{said:?}");
    assert!(
        !f.ran("tehas@a drain"),
        "no drain on a factory with no tehas"
    );

    let f = Fake::default();
    instance_there(&f, 1);
    f.answer("tehas@a status --json", &[no_program()]);
    f.answer("tehas@a limit --json", &[no_program()]);
    let mut said = Vec::new();
    destroy(&f, &f, "a", true, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        f.port().calls().last(),
        Some(&Call::Delete(a(), Force::Yes))
    );
    assert_eq!(f.port().presence(&a()), Presence::Missing);
    assert!(said.iter().any(|l| l.starts_with("destroyed")), "{said:?}");
    assert!(!f.ran("tehas@a drain"));
}

/// Whether the factory's instance is on `f`'s machine, as root's `test`
/// answers it.
fn instance_there(f: &Fake, code: i32) {
    let path = provision::create::instance_on_machine("tehas");
    let c = GuestCommand::new("test", &["-e", &path]).unwrap();
    f.port().answer(&a(), &Who::Root, &c, &[ran(code, b"")]);
}

/// A machine that holds the factory's instance and no tehas program.
fn no_program_but_an_instance() -> Fake {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[no_program()]);
    f.answer("tehas@a limit --json", &[no_program()]);
    instance_there(&f, 0);
    f
}

/// The machine answers root's look for the cycles that run so.
fn cycles_answer(f: &Fake, look: Ran) {
    f.port().guest(move |_, run, _, _| {
        let looks = run
            .cmd
            .args()
            .first()
            .is_some_and(|at| at == "/sys/fs/cgroup");
        (run.who == Who::Root && looks).then(|| look.clone())
    });
}

/// What that look finds where the units `cycles` run, as any user.
fn look(cycles: &[&str]) -> Ran {
    let mut found = "/sys/fs/cgroup/init.scope\n".to_owned();
    for unit in cycles {
        let at = "/sys/fs/cgroup/user.slice/user-1001.slice/user@1001.service/app.slice";
        found += &format!("{at}/{unit}\n");
    }
    ran(0, found.as_bytes())
}

/// The machine a first create leaves when it is cut after it pushed the
/// instance and before `tehas setup`: an instance and no tehas program, as
/// the release's installer writes no `~/tehas/bin`. No cycle ever ran there.
fn cut_before_setup() -> Fake {
    let f = no_program_but_an_instance();
    cycles_answer(&f, look(&[]));
    f
}

/// A machine whose first create was cut before setup is stopped
/// (tehas-app/tehas-industry#3219).
#[tokio::test]
async fn a_machine_whose_create_was_cut_before_setup_is_stopped() {
    let f = cut_before_setup();
    let mut said = Vec::new();
    stop(&f, &f, "a", asked(None), &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert!(f.did(&Call::Stop(a())), "{:#?}", f.calls());
    assert!(said[0].starts_with("stopped; "), "{said:?}");
    assert!(said[0].contains("no tehas program"), "{said:?}");
}

/// And it is destroyed, while it runs.
#[tokio::test]
async fn a_machine_whose_create_was_cut_before_setup_is_destroyed() {
    let f = cut_before_setup();
    let mut said = Vec::new();
    destroy(&f, &f, "a", true, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(f.port().presence(&a()), Presence::Missing);
    assert!(said[1].starts_with("destroyed"), "{said:?}");
    assert!(said[1].contains("no tehas program"), "{said:?}");
}

/// A drain of it says what the machine lacks, and that the stop and the
/// destroy take it.
#[tokio::test]
async fn a_drain_of_a_machine_whose_create_was_cut_before_setup_says_so() {
    let f = cut_before_setup();
    let mut said = Vec::new();
    let note = asked(None);
    drain_held(&f, &f, "a", &note, DRAIN_FOR, None, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert!(said[0].contains("no tehas program"), "{said:?}");
    assert!(said[0].contains("stop and destroy it"), "{said:?}");
}

/// A factory that lost its tehas program while a cycle runs is not one that
/// never came up: the drain, the stop and the destroy refuse it, name the
/// cycle, and leave the machine running. So they do where the look for the
/// instance or for its cycles gets no answer, an empty one among them: each
/// machine shows its own first folder. Where nothing answers, the words name
/// the way out, and it holds: a machine stopped by hand is
/// destroyed without a question (tehas-app/tehas-industry#3219).
#[tokio::test]
async fn a_factory_without_its_program_is_kept_while_a_cycle_may_run() {
    let at_work = "a cycle is still at work: #12 (tehas-cycle@12.service)";
    for (instance, units, says) in [
        (0, look(&["tehas-cycle@12.service"]), at_work),
        (0, ran(0, b""), "it did not find /sys/fs/cgroup/init.scope"),
        (0, ran(1, b""), "look which cycles run on a"),
        (2, look(&[]), "ask whether /home/tehas/"),
    ] {
        let lost = || {
            let f = no_program_but_an_instance();
            instance_there(&f, instance);
            cycles_answer(&f, units.clone());
            f
        };
        let f = lost();
        let note = asked(None);
        let e = drain_held(&f, &f, "a", &note, DRAIN_FOR, None, &mut quiet())
            .await
            .unwrap_err();
        assert!(e.contains(says), "{e}");

        let f = lost();
        let e = stop(&f, &f, "a", asked(None), &mut quiet())
            .await
            .unwrap_err();
        assert!(e.contains(says), "{e}");
        assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
        assert_eq!(f.held("a"), None, "no note of a stop that was not made");

        let f = lost();
        let e = destroy(&f, &f, "a", true, &mut quiet()).await.unwrap_err();
        assert!(e.contains(says), "{e}");
        assert!(f.port().never(|c| matches!(c, Call::Delete(..))));
        assert_eq!(f.port().presence(&a()), Presence::Running);
        let way_out = "then destroy it (sudo industry factory destroy a --delete-disk)";
        assert_eq!(e.contains(way_out), says != at_work, "{e}");
        f.at(Presence::Stopped);
        destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
        assert_eq!(f.port().presence(&a()), Presence::Missing);
    }
}

/// The drain of an upgrade asks too: a factory whose program goes between
/// the upgrade's reads and its drain is not moved while a cycle runs, and
/// its mark comes off again, as no drain was placed.
#[tokio::test]
async fn an_upgrades_drain_asks_for_the_cycles_of_a_factory_without_its_program() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a limit --json", &[no_limit(), no_program()]);
    instance_there(&f, 0);
    cycles_answer(&f, look(&["tehas-cycle@12.service"]));
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("tehas-cycle@12.service"), "{e}");
    assert!(!f.ran_part(&update_cmd("v2.31.0")), "{:#?}", f.calls());
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// Only `runuser`'s own words for the missing program, at its exit 1, are
/// that shape: the same words at another exit, a program that is there and
/// fails, and a missing file other than the factory's program are real
/// failures, and the stop keeps the machine running.
#[tokio::test]
async fn only_the_missing_program_at_runusers_exit_is_a_factory_that_never_came_up() {
    for (code, said) in [
        (
            127,
            "runuser: failed to execute /home/tehas/tehas/bin/tehas: No such file or directory",
        ),
        (1, "tehas: cannot read the state store"),
        (
            1,
            "runuser: failed to execute /home/tehas/tehas/bin/tehas: Permission denied",
        ),
        (
            1,
            "runuser: failed to execute /home/tehas/tehas/current/bin/tehas: No such file or directory",
        ),
    ] {
        let f = Fake::default();
        f.answer("tehas@a status --json", &[out(code, "", said)]);
        let e = stop(&f, &f, "a", asked(None), &mut quiet())
            .await
            .unwrap_err();
        assert!(e.contains(&format!("exit {code}")), "{said}: {e}");
        assert!(
            f.port().never(|c| matches!(c, Call::Stop(_))),
            "{said}: the machine keeps running"
        );
    }
}

/// A machine whose state will not read is not cleanly stopped either way:
/// the destroy asks the port to delete it, and a machine that the port
/// finds stopped or gone is destroyed or told done.
#[tokio::test]
async fn destroy_takes_a_machine_whose_state_will_not_read() {
    // The state cannot be read, and the port's delete finds it stopped.
    let f = Fake::default();
    f.at(Presence::Stopped);
    f.port().fail(
        Op::State,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
    assert_eq!(f.port().calls().last(), Some(&Call::Delete(a(), Force::No)));
    assert_eq!(f.port().presence(&a()), Presence::Missing);

    // The state says it is gone and the host's list says it is there, and
    // the delete finds it gone after all: the destroy is done.
    let f = Fake::default();
    f.at(Presence::Missing);
    f.port().exists_as(&a(), Ok(true));
    let mut said = Vec::new();
    destroy(&f, &f, "a", true, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert!(
        said.iter().any(|l| l.contains("nothing to destroy")),
        "{said:?}"
    );
}

/// The machine that really runs stays refused when its state will not
/// read: the delete without force answers its refusal, and the person is
/// sent the usual way.
#[tokio::test]
async fn a_machine_that_really_runs_is_still_refused_when_its_state_will_not_read() {
    let f = Fake::default();
    f.port().fail(
        Op::State,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    let e = destroy(&f, &f, "a", true, &mut quiet()).await.unwrap_err();
    assert!(e.contains("industry factory stop a"), "{e}");
    assert!(f.port().never(|c| matches!(c, Call::Delete(_, Force::Yes))));
    assert_eq!(f.port().presence(&a()), Presence::Running);
}

// --- Upgrade ----------------------------------------------------------------

/// The App key as the secrets hold it: the fixture, in the base64 an
/// env line takes.
fn key_b64() -> String {
    use base64::Engine;
    let pem = include_str!("../../fixtures/test-app-key.pem");
    base64::engine::general_purpose::STANDARD.encode(pem)
}

/// The industry's app key as its secrets hold it.
fn key_line() -> String {
    format!("INDUSTRY_GITHUB_APP_KEY={}\n", key_b64())
}

/// Another App's key, a valid one of its own, in the base64 an env line
/// takes: for a law that tells two Apps' keys apart.
fn other_key_b64() -> String {
    use base64::Engine;
    let pem = include_str!("../../fixtures/test-own-app-key.pem");
    base64::engine::general_purpose::STANDARD.encode(pem)
}

/// A repository with one factory at `tag`, and its tokens outside it.
struct Dirs {
    root: testing::TestDir,
    repo: PathBuf,
    secrets: PathBuf,
    settings: settings::Settings,
}

impl Dirs {
    /// The factory's own settings let it run plugins.
    fn runs_plugins(&mut self) {
        let f = self.settings.factories.get_mut("a").unwrap();
        f.domain = Some("a.example.org".to_owned());
        let file = f.dir.join("instance.env");
        let env = std::fs::read_to_string(&file).unwrap();
        let on = "TEHAS_PLUGIN=on\nTEHAS_DOMAIN=a.example.org\nTEHAS_PLUGIN_ACCESS=read\n";
        std::fs::write(file, env + on).unwrap();
    }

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
                repo: "tehas-app/tehas-factory".to_owned(),
            },
        )
    }

    fn with(tag: &str, source: settings::Source) -> Dirs {
        let root = testing::TestDir::new("industry-lifecycle-test");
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
                "[adapter]\napp_id = 123456\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n{from}\n\n\
                 [pool.main]\nceiling = 1\nmax_wait = 86400\n\n\
                 [size.small]\ncpus = 4\nmemory_gib = 8\nconcurrency = 3\n"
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
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        let env = secrets.join("a.env");
        // A secret the command reads and never exec's, so the 0600 is set
        // here: nothing of ours has it open for writing at an exec.
        std::fs::write(&env, key_line()).unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut settings = common::loaded();
        settings.models = Default::default();
        settings.refused = Default::default();
        settings.backend = settings::Backend::Incus {
            user: "tehas".to_owned(),
            image: settings::IMAGE_DEFAULT.to_owned(),
            source,
            project: None,
        };
        settings.pools = BTreeMap::from([(
            "main".to_owned(),
            settings::Pool {
                ceiling: Some(1),
                max_wait: 86_400,
                stuck_after: settings::STUCK_AFTER_DEFAULT,
                budget: settings::Budget::default(),
            },
        )]);
        settings.sizes = BTreeMap::from([(
            "small".to_owned(),
            settings::Size {
                cpus: 4,
                memory_gib: 8,
                concurrency: 3,
            },
        )]);
        settings.factories = BTreeMap::from([(
            "a".to_owned(),
            settings::Factory {
                annexes: None,
                models: Default::default(),
                name: "a".to_owned(),
                dir,
                tag: tag.to_owned(),
                pool: "main".to_owned(),
                size: "small".to_owned(),
                limits: settings::Size {
                    cpus: 4,
                    memory_gib: 8,
                    concurrency: 3,
                },
                cycles: None,
                priority: decision::Priority::Normal,
                wip: None,
                public: false,
                machine: settings::FactoryMachine::default(),
                budget: settings::Budget::default(),
                tickets: None,
                milestones: None,
                release: None,
                alerts: settings::Alerts::default(),
                repo: "acme/a".to_owned(),
                domain: None,
                om_outbox: None,
                sandbox: None,
                adapter_spki: Vec::new(),
                adapter_client_cert: None,
                adapter_client_key: None,
                adapter_origins: None,
                app: None,
            },
        )]);
        settings.gateway = None;
        settings.millwright = None;
        settings.workshop = None;
        settings.notes = Vec::new();
        settings.github = Some(settings::AdapterApp { app_id: 1 });
        settings.archive = None;
        settings.disk = Default::default();
        settings.developers = Default::default();
        settings.skills = Default::default();
        Dirs {
            root,
            repo,
            secrets,
            settings,
        }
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
    // Not behind, unless a test says so.
    f.answer(
        "tehas@a status --json",
        &[versions(from, from, Some(false))],
    );
    refuses_what_the_release_refuses(&f);
    f
}

/// What the `bootstrap.sh` of each released tehas takes, as its README says.
const RELEASED_PARTS: &str = include_str!("../fixtures/factory-bootstrap/released-parts.tsv");

/// The parts of the `bootstrap.sh` of `tag` and the options of its
/// `plugins`: its own line of [`RELEASED_PARTS`], or the one of the newest
/// release before it for a tag these tests make up.
fn released_parts(tag: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    let of = |t: &str| queue::milestone::Tag::parse(t).expect("a release tag");
    let row = RELEASED_PARTS
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .filter(|row| of(row[0]) <= of(tag))
        .max_by_key(|row| of(row[0]))
        .unwrap_or_else(|| panic!("no release at or before {tag}"));
    (row[2].split(' ').collect(), row[3].split(' ').collect())
}

/// The machine ends a `bootstrap.sh` call with 64 where the script of that
/// very release does: for a part it does not have, and for an option its
/// `plugins` part does not read.
fn refuses_what_the_release_refuses(f: &Fake) {
    f.port().guest(|_, run, _, _| {
        let (dir, script) = run.cmd.program().rsplit_once('/')?;
        let (_, tag) = dir.rsplit_once("/tehas-")?;
        let (part, rest) = run.cmd.args().split_first()?;
        if script != "bootstrap.sh" {
            return None;
        }
        let (parts, options) = released_parts(tag);
        let takes = parts.contains(&part.as_str())
            && (part != "plugins"
                || rest
                    .iter()
                    .filter(|a| a.starts_with("--"))
                    .all(|a| options.contains(&a.as_str())));
        (!takes).then(|| ran(64, b""))
    });
}

/// `tehas status --json` with `versions.platform`: the release the factory
/// runs, the newest one it knows of, and whether it is behind.
fn versions(release: &str, latest: &str, behind: Option<bool>) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    v["versions"] = json!({
        "platform": {"release": release, "latest": latest, "behind": behind},
        "rukas": {}
    });
    out(0, &polled(v), "")
}

/// The industry version every upgrade here is given: no crate's, so a read
/// of the crate's own `CARGO_PKG_VERSION` would show.
const INDUSTRY_VERSION: &str = "9.8.7";

/// What the clock every upgrade here passes in says. archive.rs's tests hold
/// what the archive does with the time.
const NOW: i64 = 1_800_000_000;

async fn run_upgrade(f: &Fake, d: &Dirs) -> (Result<(), Stop>, Vec<String>) {
    run_upgrade_with(f, d, false).await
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
    run_clocked(f, d, no_drain, tag, || NOW).await
}

/// The everyday run: the process is given as root, which is who a host
/// command is when it reaches the checkout check through sudo. The laws
/// of the check itself give another uid through [`run_clocked_as`].
async fn run_clocked(
    f: &Fake,
    d: &Dirs,
    no_drain: bool,
    tag: Option<&str>,
    clock: impl FnOnce() -> i64,
) -> (Result<(), Stop>, Vec<String>) {
    run_clocked_as(f, d, no_drain, tag, Some(0), clock).await
}

/// The clocked run with the process given as `me`: the effective user the
/// check of the checkout is told about.
async fn run_clocked_as(
    f: &Fake,
    d: &Dirs,
    no_drain: bool,
    tag: Option<&str>,
    me: Option<u32>,
    clock: impl FnOnce() -> i64,
) -> (Result<(), Stop>, Vec<String>) {
    let mut said = Vec::new();
    let r = run_saying(f, d, (no_drain, tag, me), clock, &mut |l: &str| {
        said.push(l.to_owned());
    })
    .await;
    (r, said)
}

/// The run of [`run_clocked_as`] that gives each line to `say` as it is said.
async fn run_saying(
    f: &Fake,
    d: &Dirs,
    (no_drain, tag, me): (bool, Option<&str>, Option<u32>),
    clock: impl FnOnce() -> i64,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    upgrade(
        f,
        f,
        &d.settings,
        Upgrade {
            host: &provision::layout::Layout::under(&d.root),
            repo: &d.repo,
            secrets: &d.secrets,
            name: "a",
            no_drain,
            tag,
            industry_version: INDUSTRY_VERSION,
            me,
        },
        clock,
        &mut |l: &str| {
            if *f.mark_check.lock().unwrap() && l.starts_with("check the tarball of tehas") {
                f.keep(format!("said: {l}"));
            }
            say(l);
        },
    )
    .await
}

/// The command with `--tag`, with the process given as `me`.
async fn run_tag_as(
    f: &Fake,
    d: &Dirs,
    tag: &str,
    me: Option<u32>,
) -> (Result<(), Stop>, Vec<String>) {
    run_clocked_as(f, d, false, Some(tag), me, || NOW).await
}

/// The exit code `industry factory upgrade` takes for this outcome, and what
/// it said: 78 for a value industry cannot use, having written nothing, 64
/// for a flag the settings do not allow, and 1 for a factory or its machine
/// that refused.
fn outcome(r: Result<(), Stop>) -> (u8, String) {
    match r {
        Ok(()) => (0, String::new()),
        Err(Stop::Settings(e)) => (78, e),
        Err(Stop::Usage(e)) => (64, e),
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
    d.settings.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: BTreeMap::from([("main".to_owned(), Vec::new())]),
        models: r#"{"providers":{"local":{"models":[{"id":"m"}]}}}"#.to_owned(),
        catalog: None,
        adapter_listen: None,
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: None,
        adapter_cert_next: None,
        adapter_server_spki: Vec::new(),
    });
}

#[tokio::test]
async fn upgrade_stops_before_the_drain_on_a_pool_with_no_servers() {
    let mut d = Dirs::release("v2.31.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v2.30.0", "v2.31.0");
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
async fn upgrade_of_an_instance_env_that_leaves_out_a_required_setting_stops_before_the_drain() {
    for d in [Dirs::release("v2.31.0"), Dirs::new("v2.31.0")] {
        std::fs::write(
            d.repo.join("factories/a/instance.env"),
            "TEHAS_REPO=acme/a\nTEHAS_CONTROL_ISSUE=7\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n",
        )
        .unwrap();
        let f = upgradable("v2.30.0", "v2.31.0");
        let (r, _) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 78, "{e}");
        assert!(e.contains("TEHAS_ALLOWED_LABELERS"), "{e}");
        assert!(e.contains("requires it"), "{e}");
        let calls = f.calls();
        assert!(
            !calls.iter().any(|c| c.contains("drain")
                || c.contains("limit")
                || c.contains("archive")
                || c.contains("update")),
            "{calls:#?}"
        );
    }
}

/// A factory's own instance.env that sets the login line, the fifth of
/// the adapter upstream's block and industry's to write, stops the
/// upgrade before the bump and the drain, with the push's own refusal
/// naming the line: the machine is not drained, limited or updated, and
/// nothing is pushed.
#[tokio::test]
async fn an_upgrade_refuses_a_hand_written_bot_login_line_before_the_bump_and_the_drain() {
    let d = Dirs::new("v2.31.0");
    std::fs::write(
        d.repo.join("factories/a/instance.env"),
        "TEHAS_REPO=acme/a\nTEHAS_CONTROL_ISSUE=7\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
         PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n\
         TEHAS_BOT_LOGIN=hand[bot]\n",
    )
    .unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("TEHAS_BOT_LOGIN is industry's to write"), "{e}");
    assert!(e.contains("take it out"), "{e}");
    assert!(!e.contains("hand[bot]"), "{e}");
    let calls = f.calls();
    assert!(
        !calls.iter().any(|c| c.contains("drain")
            || c.contains("limit")
            || c.contains("archive")
            || c.contains("update")),
        "{calls:#?}"
    );
}

/// The factory's instance.env is read as the shell reads it: a required
/// setting only a line of a here document names is not set.
#[test]
fn a_required_setting_named_only_in_a_here_document_is_not_set() {
    let d = Dirs::new("v2.31.0");
    std::fs::write(
        d.repo.join("factories/a/instance.env"),
        "TEHAS_REPO=acme/a\nPI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n\
         cat >/dev/null <<EOF\nTEHAS_ALLOWED_LABELERS=alice\nEOF\n",
    )
    .unwrap();
    let unset = provision::lifecycle::unset_required_of(&d.settings, "a");
    assert_eq!(unset.len(), 1, "{unset:?}");
    assert!(
        unset[0].contains("TEHAS_ALLOWED_LABELERS is not set"),
        "{unset:?}"
    );
}

#[tokio::test]
async fn upgrade_without_a_drain_runs_no_setup_so_an_empty_pool_is_no_reason_to_stop() {
    let mut d = Dirs::release("v2.31.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
}

#[tokio::test]
async fn upgrade_at_its_tag_already_has_nothing_to_refuse() {
    let mut d = Dirs::release("v2.30.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v2.30.0", "v2.30.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
}

#[tokio::test]
async fn upgrade_drains_swaps_the_checkout_installs_checks_and_undrains() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            "git clone --quiet --branch v2.31.0",
            " clear /home/tehas tehas-upgrade",
            "port push --recursive",
            ": mv -T /home/tehas/tehas/platform /home/tehas/tehas-upgrade/old",
            ": mv -T /home/tehas/tehas-upgrade/platform /home/tehas/tehas/platform",
            "./install.sh --check",
            "tehas@a api --json",
            &format!(
                "port exec a as Root within Within(25s): sh -c {} clear /home/tehas tehas-upgrade",
                provision::create::CLEAR_SH
            ),
            "tehas@a limit clear",
        ],
    );
    assert!(
        calls.iter().any(|c| c.starts_with("port push --recursive")
            && c.ends_with("a/home/tehas/tehas-upgrade/")),
        "staged beside ~/tehas, not in it: {calls:#?}"
    );
    assert!(said.contains(&"at v2.31.0".to_owned()), "{said:?}");
}

/// A checkout that its user cannot set aside is named, with the command that
/// gives it back to that user.
#[tokio::test]
async fn a_checkout_that_is_not_its_users_is_named_with_the_command_that_gives_it_back() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let at = "/home/tehas/tehas/platform";
    user_exits(&f, &["mv", "-T", at, "/home/tehas/tehas-upgrade/old"], &[1]);
    let (r, _) = run_upgrade(&f, &d).await;
    let said = format!("{:?}", r.unwrap_err());
    assert!(said.contains("set the old checkout aside"), "{said}");
    let gives = format!(" exec a -- chown -R tehas:tehas {at} gives it back");
    assert!(said.contains(&gives), "{said}");
}

/// Files of a user are written as that user: asked of every step of an
/// upgrade, from a checkout and from a release, on the adapter upstream's
/// path and off it, where it ends well and where its check fails.
#[tokio::test]
async fn files_of_a_user_are_written_as_that_user() {
    for (what, release, on_path) in [
        ("a checkout", false, false),
        ("a release", true, false),
        ("a release on the path", true, true),
    ] {
        for fails in [false, true] {
            let mut d = if release {
                Dirs::release("v2.31.0")
            } else {
                Dirs::new("v2.31.0")
            };
            let f = upgradable("v2.30.0", "v2.31.0");
            if release {
                publish(&f, "v2.31.0");
            }
            if on_path {
                beside_a_listener(&mut d, Some("gw.example.org"));
                *f.words.lock().unwrap() = Some(upstream_open());
                runs_on(&f, &upstream_block());
            }
            if fails {
                user_exits(&f, &["./install.sh", "--check"], &[1]);
            }
            let (r, _) = run_upgrade(&f, &d).await;
            assert_eq!(r.is_err(), fails, "{what}: {r:?}");
            let lines = common::guest_lines(f.port());
            let env = "/home/tehas/.config/tehas/env";
            assert!(
                lines.iter().any(|l| l.join(" ").contains(env)),
                "{what}: the files were not reached: {lines:#?}"
            );
            let roots = common::roots_at_home(f.port());
            assert!(roots.is_empty(), "{what}, {fails}: {roots:#?}");
        }
    }
}

/// The old checkout is removed once the upgrade is proven: machines out of
/// reach then are said, and the upgrade still ends as it should, undrained
/// and unmarked.
#[tokio::test]
async fn an_old_checkout_out_of_reach_is_said_not_a_failed_upgrade() {
    // Out of reach for the last run on the machine alone: every run of the
    // install has had its answer.
    let whole = upgradable("v2.30.0", "v2.31.0");
    run_upgrade(&whole, &Dirs::new("v2.31.0")).await.0.unwrap();
    let runs = whole
        .port()
        .calls()
        .iter()
        .filter(|c| c.op() == Op::Exec)
        .count();
    // The last run on the machine before the undrain: the two after it
    // start the timers and paths and ask after the dispatch timer, once
    // the drain is cleared.
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.port().fail(
        Op::Exec,
        Times::Nth(runs - 3),
        Fault::Unreachable(Said::new("cannot reach the machine host")),
    );
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(
        said.contains(
            &"the old checkout in /home/tehas/tehas-upgrade was not removed: \
              cannot reach the machine host"
                .to_owned()
        ),
        "{said:?}"
    );
    in_order(
        &f.calls(),
        &[
            "port exec a as Root",
            "port clear note a Drain",
            "tehas@a limit clear",
            "list-unit-files",
            "systemctl --user is-active --quiet tehas-dispatch.timer",
        ],
    );
}

/// A factory at its tag whose install is on record as done is left alone,
/// drained or not: only the notes on its machine are read.
#[tokio::test]
async fn upgrade_at_the_tag_already_does_nothing() {
    for limit in [no_limit(), a_drain()] {
        let d = Dirs::new("v2.30.0");
        let f = upgradable("v2.30.0", "v2.30.0");
        f.answer("tehas@a limit --json", &[limit]);
        f.install_note("done v2.30.0");
        let before = f.calls().len();
        let (r, said) = run_upgrade(&f, &d).await;
        r.unwrap();
        assert_eq!(
            f.calls()[before..],
            [
                "tehas@a api --json",
                "port note a Drain",
                "port note a Install"
            ]
        );
        assert_eq!(said, ["already at v2.30.0"]);
    }
}

/// Once its install is begun again, as for a new key, an upgrade to the tag the
/// factory runs installs, and the record says that it is done.
#[tokio::test]
async fn upgrade_at_the_tag_installs_what_was_begun_again() {
    for note in [Some("done v2.31.0"), None] {
        let d = Dirs::release("v2.31.0");
        let f = upgradable("v2.31.0", "v2.31.0");
        if let Some(text) = note {
            f.install_note(text);
        }
        let l = provision::layout::Layout::under(&d.root);
        let (held, there) =
            provision::lifecycle::begin_again(&f, &l, "a", "v2.31.0").expect("the record is kept");
        assert!(held.is_some() && there);
        drop(held);
        let (r, said) = run_upgrade(&f, &d).await;
        r.unwrap();
        assert_eq!(installs(&f.calls()), 1, "{said:?} {:#?}", f.calls());
        assert_eq!(
            provision::install_read(&f, "a"),
            Ok(Some(provision::Install::Done("v2.31.0".to_owned())))
        );
    }
}

/// A factory at work at its tag that no record of its install tells of, or
/// one of another release, is left alone too, and the command says how to do
/// the install where an upgrade had stopped on the way. A person's limit is
/// no drain, and is left as it is.
#[tokio::test]
async fn upgrade_at_the_tag_with_no_record_says_so_and_touches_nothing() {
    for note in [None, Some("done v2.29.0")] {
        for limit in [no_limit(), a_persons_limit()] {
            let d = Dirs::new("v2.30.0");
            let f = upgradable("v2.30.0", "v2.30.0");
            f.answer("tehas@a limit --json", &[limit]);
            if let Some(text) = note {
                f.install_note(text);
            }
            let before = f.calls().len();
            let (r, said) = run_upgrade(&f, &d).await;
            r.unwrap();
            assert_eq!(
                f.calls()[before..],
                [
                    "tehas@a api --json",
                    "port note a Drain",
                    "port note a Install",
                    "tehas@a limit --json"
                ]
            );
            assert_eq!(said.len(), 2, "{said:?}");
            assert_eq!(said[0], "already at v2.30.0");
            for part in [
                "end your development sessions",
                "sudo industry factory drain a",
                "sudo industry factory upgrade a --tag v2.30.0",
            ] {
                assert!(said[1].contains(part), "{part}: {said:?}");
            }
        }
    }
}

/// What cannot be read is never "already at": the record of the install,
/// one that is not in its words, and the limit of a factory without one stop
/// the command, with nothing changed.
#[tokio::test]
async fn upgrade_at_the_tag_that_cannot_tell_whether_it_finished_stops() {
    for (case, says) in [
        ("the record is lost", "permission denied"),
        ("the record is odd", "sudo industry factory create a"),
        ("the limit is lost", "limit busy"),
    ] {
        let d = Dirs::new("v2.30.0");
        let f = upgradable("v2.30.0", "v2.30.0");
        match case {
            "the record is lost" => {
                f.port().fail(
                    Op::Note,
                    Times::Always,
                    Fault::Unreachable(Said::new("permission denied")),
                );
            }
            "the record is odd" => {
                f.install_note("half way");
            }
            _ => {
                f.answer("tehas@a limit --json", &[out(1, "", "tehas: limit busy")]);
            }
        }
        let before = f.port().calls().len();
        let (r, said) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{case}: {e}");
        assert!(e.contains(says), "{case}: {e}");
        assert!(e.contains("cannot be told"), "{case}: {e}");
        assert!(said.is_empty(), "{case}: {said:?}");
        assert!(
            f.port().calls()[before..].iter().all(Call::is_read),
            "{case}: {:#?}",
            f.calls()
        );
    }
}

/// The record goes on before the first change of the factory and is done
/// only after its timers have started. One that cannot be kept before stops
/// the upgrade with the factory where it was; one that cannot be kept after
/// is said and undoes nothing.
#[tokio::test]
async fn an_upgrade_keeps_the_record_of_its_install() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    run_upgrade(&f, &d).await.0.unwrap();
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            "port set note a Install begun v2.31.0",
            "port push",
            &update_cmd("v2.31.0"),
            "tehas@a limit clear",
            "list-unit-files",
            "port set note a Install done v2.31.0",
        ],
    );

    for (nth, moved) in [(1, false), (2, true)] {
        let f = upgradable("v2.30.0", "v2.31.0");
        f.port().fail(
            Op::SetNote,
            Times::Nth(nth),
            Fault::Unreachable(Said::new("permission denied")),
        );
        let (r, said) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, u8::from(!moved), "{e}");
        assert_eq!(f.ran_part(&update_cmd("v2.31.0")), moved);
        let told = if moved { said.join("\n") } else { e };
        assert!(told.contains("permission denied"), "{told}");
        assert_eq!(told.contains("stays drained"), !moved, "{told}");
    }
}

/// An upgrade whose timers did not start is not done, after its own undrain
/// or under a person's drain: the next run sets the factory up again and
/// starts them.
#[tokio::test]
async fn an_upgrade_whose_timers_did_not_start_is_finished_by_the_next() {
    for persons in [false, true] {
        let d = Dirs::release("v2.31.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        if persons {
            f.answer("tehas@a limit --json", &[a_drain()]);
        }
        f.port().guest(|_, run, _, _| {
            let units = run.cmd.args().iter().any(|a| a.contains("list-unit-files"));
            units.then(|| ran(1, b""))
        });
        let (code, e) = outcome(run_upgrade(&f, &d).await.0);
        assert_eq!(code, 1, "{e}");
        assert_eq!(e.contains("did not all start"), !persons, "{e}");
        assert_eq!(
            provision::install_read(&f, "a"),
            Ok(Some(provision::Install::Begun("v2.31.0".to_owned())))
        );
        let before = f.calls().len();
        let (r, _) = run_upgrade(&f, &d).await;
        assert!(r.is_err(), "the timers still do not start");
        assert_eq!(installs(&f.calls()[before..]), 1);
    }
}

/// An undrain says that the upgrade it leaves behind did not finish, also
/// when only its wait for a poll fails; after one that did, it says nothing
/// of it. Of the plugins it says something once the factory is undrained, and
/// only where an install has begun.
#[tokio::test(start_paused = true)]
async fn an_undrain_says_that_the_install_did_not_finish() {
    for (note, waits, says) in [
        ("begun v2.31.0", true, true),
        ("begun v2.31.0", false, true),
        ("done v2.31.0", true, false),
        ("", true, false),
    ] {
        let f = Fake::default();
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.answer("tehas@a api --json", &[api("v2.31.0")]);
        if !waits {
            f.answer("tehas@a status --json", &[stale(no_status_limit())]);
        }
        if !note.is_empty() {
            f.install_note(note);
        }
        f.drain_note("upgrade");
        let mut words = closed_words();
        words.push(factory_api::PLUGIN_FLEET);
        *f.words.lock().unwrap() = Some(words);
        let mut said = Vec::new();
        let done = undrain_asked(&f, &f, "a", None, &mut |l: &str| said.push(l.to_owned())).await;
        assert_eq!(done.is_ok(), waits, "{done:?}");
        let told = said.iter().any(|l| {
            l.contains("install of v2.31.0")
                && l.contains("sudo industry factory upgrade a --tag v2.31.0 finishes it")
        });
        assert_eq!(told, says, "{said:?}");
        let plugins = "the plugins of a may be switched off";
        let of_them = said.iter().any(|l| l.contains(plugins));
        assert_eq!(of_them, waits && says, "{said:?}");
        assert!(
            !said.iter().any(|l| l.contains("factory create")),
            "{said:?}"
        );
    }
}

/// A stopped run with `--tag` says how to go on with that tag, as a run
/// without it may take a newer release; one that ends does not.
#[tokio::test]
async fn a_stopped_upgrade_to_a_tag_says_to_give_the_tag_again() {
    for fails in [true, false] {
        let d = Dirs::release("v2.31.0");
        let f = upgradable("v2.31.0", "v2.30.0");
        if fails {
            user_exits(&f, &["./install.sh", "--check"], &[1]);
        }
        let (r, said) = run_tag(&f, &d, "v2.30.0").await;
        assert_eq!(r.is_err(), fails, "{r:?}");
        let told = said
            .iter()
            .any(|l| l.contains("run sudo industry factory upgrade a --tag v2.30.0"));
        assert_eq!(told, fails, "{said:?}");
    }
}

#[tokio::test]
async fn a_factory_drained_before_stays_drained() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(!f.ran("tehas@a limit clear"));
    assert!(said.iter().any(|l| l.contains("stays drained")), "{said:?}");
    // Drained, its timers and paths still start, once, after the install.
    assert_eq!(at_each(&f.calls(), "list-unit-files").len(), 1);
}

#[tokio::test]
async fn a_drain_an_earlier_upgrade_left_is_cleared_when_this_one_succeeds() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.drain_note("upgrade");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "port set note a Drain upgrade",
            "tehas@a drain --wait",
            "port clear note a Drain",
            "tehas@a limit clear",
        ],
    );
    assert!(
        !said.iter().any(|l| l.contains("stays drained")),
        "{said:?}"
    );
}

/// The mark goes on before the drain, so the loop never meets the
/// upgrade's drain unmarked, and comes off before the undrain, so no
/// factory is undrained under it (tehas-app/tehas-industry#3196).
#[tokio::test]
async fn an_upgrade_marks_its_drain_and_clears_the_mark_after() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "port set note a Drain upgrade",
            "tehas@a drain --wait",
            "port clear note a Drain",
            "tehas@a limit clear",
        ],
    );
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// A mark that cannot be set stops the upgrade before its drain, with
/// nothing touched.
#[tokio::test]
async fn an_upgrade_whose_mark_is_not_set_stops_before_the_drain() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.port().fail(
        Op::SetNote,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("permission denied"), "{e}");
    assert!(e.contains("stops before its drain"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
    assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// A drain that never stood leaves no mark: here a person's limit, met by
/// the drain's own read, refuses it before anything is placed.
#[tokio::test]
async fn an_upgrade_whose_drain_never_stood_leaves_no_mark() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a limit --json", &[no_limit(), a_persons_limit()]);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("a person set until cleared"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
    in_order(
        &f.calls(),
        &["port set note a Drain upgrade", "port clear note a Drain"],
    );
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// The upgrade with `backend` answering the factory's commands.
async fn run_upgrade_on<B: Backend>(f: &Fake, backend: &B, d: &Dirs) -> Result<(), Stop> {
    upgrade(
        f,
        backend,
        &d.settings,
        Upgrade {
            host: &provision::layout::Layout::under(&d.root),
            repo: &d.repo,
            secrets: &d.secrets,
            name: "a",
            no_drain: false,
            tag: None,
            industry_version: INDUSTRY_VERSION,
            me: Some(0),
        },
        || NOW,
        &mut quiet(),
    )
    .await
}

/// tehas-app/tehas-industry#3322: an interrupt ends the wait for a cycle at
/// once and moves nothing. The drain stands under its mark, and the same
/// command goes on from there.
#[tokio::test(start_paused = true)]
async fn an_upgrade_interrupted_while_it_drains_is_finished_by_the_next() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a drain", &[drain_answer(&[12])]);
    *f.cut.lock().unwrap() = Some("tehas@a drain");
    let began = tokio::time::Instant::now();
    let (code, e) = outcome(run_upgrade_on(&f, &Slow(&f), &d).await);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("interrupted while it drained"), "{e}");
    assert!(e.contains("a is drained or may be"), "{e}");
    assert!(began.elapsed() < Duration::from_secs(60), "waited on");
    assert_eq!(upgrade_marked(&f, "a"), Ok(true));
    assert!(!f.ran_part("update --to"), "{:#?}", f.calls());
    *f.cut.lock().unwrap() = None;
    f.interrupted.store(false, Ordering::Relaxed);
    f.answer("tehas@a api --json", &[api("v2.30.0"), api("v2.31.0")]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    let (r, _) = run_upgrade(&f, &d).await;
    assert_eq!(outcome(r), (0, String::new()));
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// Once the drain is cleared the timers start, interrupted or not: a factory
/// undrained with its timers off would start no work and say nothing.
#[tokio::test]
async fn an_interrupt_after_the_undrain_still_starts_the_timers() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.cut.lock().unwrap() = Some("tehas@a limit clear");
    let (r, _) = run_upgrade(&f, &d).await;
    assert_eq!(outcome(r), (0, String::new()));
    let calls = f.calls();
    let cleared = calls.iter().position(|c| c.contains("limit clear"));
    let started = calls
        .iter()
        .rposition(|c| c.contains("tehas-dispatch.timer"));
    assert!(started > cleared, "{calls:#?}");
}

/// One create or upgrade of a factory at a time: the lock is the work's, one
/// for each factory, and free once the work is gone.
#[test]
fn one_change_of_a_factory_at_a_time() {
    use std::os::unix::fs::PermissionsExt;
    let root = testing::TestDir::new("change-lock");
    let l = provision::layout::Layout::under(root.path());
    let lock = |name: &str| provision::lifecycle::change_lock(&l, name);
    let held = lock("a").unwrap();
    assert!(held.is_some());
    // The second is told the unit of the first.
    let group = std::fs::read_to_string("/proc/self/cgroup").unwrap();
    let unit = group.trim().rsplit('/').next().unwrap();
    assert!(matches!(lock("a"), Err(settings::Locked::Held(u)) if u == unit));
    // What is no name of a unit is not shown as one.
    for odd in ["", "a.service: done\nb", "\u{1b}[2J"] {
        std::fs::write(l.factory_lock("a"), odd).unwrap();
        assert!(matches!(lock("a"), Err(settings::Locked::Held(u)) if u.is_empty()));
    }
    assert!(lock("b").unwrap().is_some(), "another factory's");
    drop(held);
    assert!(lock("a").unwrap().is_some());
    // The folder is root's alone to change, whatever it was before.
    let lock_file = l.factory_lock("a");
    let dir = lock_file.parent().unwrap();
    let mode = |mode| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode));
    mode(0o777).unwrap();
    assert!(lock("a").unwrap().is_some());
    assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o755);
    // A name that is none makes no file, and a link is no folder of root's.
    assert!(lock("../a").is_err());
    let moved = root.path().join("moved");
    std::fs::rename(dir, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, dir).unwrap();
    assert!(matches!(lock("a"), Err(settings::Locked::Failed(_))));
}

/// A backend and a runner that say at each factory command, and at each ask of
/// the machines (`machines`), whether the lock of factory `a` is free.
struct Locks<'a> {
    f: &'a Fake,
    l: provision::layout::Layout,
    seen: std::sync::Mutex<Vec<(String, bool)>>,
}

impl Locks<'_> {
    fn free(&self) -> bool {
        files::Lock::new().take(&self.l.factory_lock("a")).is_ok()
    }

    /// Whether the lock was free at each command that begins with `word`.
    fn at(&self, word: &str) -> Vec<bool> {
        let seen = self.seen.lock().unwrap();
        let at = seen.iter().filter(|(c, _)| c.starts_with(word));
        at.map(|(_, free)| *free).collect()
    }
}

impl Runner for Locks<'_> {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.f.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Runner::run(self.f, program, args)
    }

    fn input(&self, program: &str, args: &[String], given: &[u8]) -> io::Result<Output> {
        self.f.input(program, args, given)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        self.f.machine_host()
    }

    fn machines(&self) -> impl Machines + '_ {
        let seen = ("machines".to_owned(), self.free());
        self.seen.lock().unwrap().push(seen);
        self.f.machines()
    }
}

impl Backend for Locks<'_> {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        let seen = (args.join(" "), self.free());
        self.seen.lock().unwrap().push(seen);
        Slow(self.f).run(factory, args).await
    }
}

/// A drain and an undrain have the factory's lock until the drain and its note
/// stand, or are gone, and not for the wait after it: an undrain can end a
/// drain that waits for a cycle. A create or upgrade that comes meanwhile is
/// told what has the lock.
#[tokio::test(start_paused = true)]
async fn a_drain_and_an_undrain_hold_the_lock_until_the_drain_has_changed() {
    let root = testing::TestDir::new("drain-lock");
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[12]), drain_answer(&[])]);
    let l = provision::layout::Layout::under(root.path());
    let on = Locks {
        f: &f,
        l: l.clone(),
        seen: std::sync::Mutex::default(),
    };
    let lock = provision::lifecycle::drain_lock(&l, "a").unwrap();
    assert!(lock.is_some());
    let Err(settings::Locked::Held(by)) = provision::lifecycle::change_lock(&l, "a") else {
        panic!("an upgrade began beside a drain");
    };
    let said = provision::lifecycle::at_work(&by);
    assert_eq!(said, "a drain or undrain of it has just begun");
    drain_held(&on, &on, "a", &asked(None), DRAIN_FOR, lock, &mut quiet())
        .await
        .unwrap();
    assert_eq!(on.at("limit"), [false], "held before the drain");
    assert_eq!(on.at("drain"), [false, true], "free once the drain stands");
    assert!(!on.at("machines")[0], "held for the hold note");
    assert!(on.at("machines")[1..].iter().all(|free| *free), "no longer");

    f.answer("tehas@a limit --json", &[a_drain(), no_limit()]);
    on.seen.lock().unwrap().clear();
    let lock = provision::lifecycle::drain_lock(&l, "a").unwrap();
    undrain_asked(&on, &on, "a", lock, &mut quiet())
        .await
        .unwrap();
    assert_eq!(on.at("limit clear"), [false], "held until the clear");
    assert_eq!(on.at("wake"), [true], "free for the wait for a poll");
    // The mark, the hold note and its clear, and then the install's record.
    let machines = on.at("machines");
    assert_eq!(machines, [false, false, false, true], "held for the note");
    assert!(on.free());
}

/// A drain that stands and only runs out of its wait keeps its mark, so
/// the next upgrade takes the drain as its own and the loop leaves it
/// alone; before, the drain stood unmarked and was later read as a
/// person's.
#[tokio::test(start_paused = true)]
async fn an_upgrade_whose_drain_wait_runs_out_keeps_the_drain_and_its_mark() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a drain", &[drain_answer(&[12])]);
    let (code, e) = outcome(run_upgrade_on(&f, &Slow(&f), &d).await);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("#12 still running after 30m"), "{e}");
    assert!(e.contains("the drain stays in place"), "{e}");
    assert!(!f.ran("tehas@a limit clear"), "never undrained");
    assert!(
        f.port()
            .never(|c| matches!(c, Call::ClearNote(_, Note::Drain)))
    );
    assert_eq!(upgrade_marked(&f, "a"), Ok(true));
}

/// A mark that cannot be cleared once the upgrade succeeded keeps the
/// drain, and says how to clear both: a factory undrained under the mark
/// would never be given a limit again.
#[tokio::test]
async fn an_upgrade_whose_mark_is_not_cleared_keeps_the_drain() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.port().fail(
        Op::ClearNote,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    let (r, said) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("permission denied"), "{e}");
    assert!(e.contains("industry factory undrain a"), "{e}");
    assert!(said.contains(&"at v2.31.0".to_owned()), "{said:?}");
    assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    assert_eq!(upgrade_marked(&f, "a"), Ok(true));
}

/// The loop's read of the mark: on, off, and a read that fails kept apart
/// from off.
#[test]
fn the_upgrade_mark_reads_on_off_and_failed() {
    let f = Fake::default();
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
    f.drain_note("upgrade");
    assert_eq!(upgrade_marked(&f, "a"), Ok(true));
    f.drain_note("something else");
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
    f.port().fail(
        Op::Note,
        Times::Once,
        Fault::Unreachable(Said::new("permission denied")),
    );
    let e = upgrade_marked(&f, "a").unwrap_err();
    assert!(e.contains("permission denied"), "{e}");
}

/// An upgrade resumed over an earlier upgrade's drain, whose drain read or
/// run then fails, keeps the mark: the earlier drain still stands, and an
/// unmarked drain would be read as a person's by the next upgrade.
#[tokio::test]
async fn a_resumed_upgrade_whose_drain_read_fails_keeps_the_mark() {
    for (limits, drain) in [
        // The drain's own read of the limit fails.
        (
            vec![a_drain(), out(1, "", "tehas: limit busy")],
            drain_answer(&[]),
        ),
        // The run of `tehas drain` fails.
        (vec![a_drain()], out(1, "", "tehas: lost")),
    ] {
        let d = Dirs::new("v2.31.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        f.drain_note("upgrade");
        f.answer("tehas@a limit --json", &limits);
        f.answer("tehas@a drain", &[drain]);
        let (r, said) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{e}");
        assert!(e.contains("the upgrade's mark stays on it"), "{e}");
        assert!(e.contains("industry factory undrain a"), "{e}");
        assert!(said.iter().any(|l| l.contains("mark stays")), "{said:?}");
        assert!(
            f.port()
                .never(|c| matches!(c, Call::ClearNote(_, Note::Drain))),
            "{:#?}",
            f.calls()
        );
        assert_eq!(upgrade_marked(&f, "a"), Ok(true));
    }
}

/// A fresh upgrade whose run of `tehas drain` fails or gives no answer may
/// have placed the drain all the same: it keeps the mark and says so. One
/// whose drain never ran, as its read of the limit failed first, takes the
/// mark off again.
#[tokio::test]
async fn a_fresh_upgrade_whose_drain_run_fails_keeps_the_mark() {
    for drain in [out(1, "", "tehas: lost"), out(124, "", "")] {
        let d = Dirs::new("v2.31.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        f.answer("tehas@a drain", &[drain]);
        let (r, _) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{e}");
        assert!(e.contains("the drain may stand"), "{e}");
        assert!(e.contains("industry factory undrain a"), "{e}");
        assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
        assert_eq!(upgrade_marked(&f, "a"), Ok(true));
    }
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer(
        "tehas@a limit --json",
        &[no_limit(), out(1, "", "tehas: limit busy")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
    in_order(
        &f.calls(),
        &["port set note a Drain upgrade", "port clear note a Drain"],
    );
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// The mark comes off before the undrain. When the undrain then fails while
/// the drain may still stand (its clear fails, or the read after it still
/// shows the drain), the mark goes on again, so the drain stays the
/// upgrade's and the loop leaves it alone.
#[tokio::test]
async fn an_upgrade_whose_undrain_fails_ends_with_its_drain_marked() {
    for keeps in [false, true] {
        let d = Dirs::new("v2.31.0");
        let mut f = upgradable("v2.30.0", "v2.31.0");
        if keeps {
            f.clear_keeps = true;
        } else {
            f.fails.lock().unwrap().push("limit clear".to_owned());
        }
        let (r, said) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{keeps}: {e}");
        assert!(e.contains("the upgrade's mark is set on it again"), "{e}");
        assert!(said.contains(&"at v2.31.0".to_owned()), "{said:?}");
        assert!(!said.iter().any(|l| l.contains("undrained")), "{said:?}");
        in_order(
            &f.calls(),
            &[
                "port clear note a Drain",
                "tehas@a limit clear",
                "tehas@a limit --json",
                "port set note a Drain upgrade",
            ],
        );
        assert_eq!(upgrade_marked(&f, "a"), Ok(true), "{keeps}");
        let last = Factory::new(&f, "a").limit_read().await.unwrap();
        assert!(last.limit.lasts(), "the drain stands: {keeps}");
    }
}

/// A mark that cannot be set again on a drain that may still stand is
/// said: the drain stands unmarked, and the undrain clears it.
#[tokio::test]
async fn an_upgrade_whose_mark_cannot_go_back_says_the_drain_stands_unmarked() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.fails.lock().unwrap().push("limit clear".to_owned());
    f.port().fail(
        Op::SetNote,
        // After the mark before the drain and the record of the install.
        Times::Nth(2),
        Fault::Unreachable(Said::new("permission denied")),
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("permission denied"), "{e}");
    assert!(e.contains("the drain stands unmarked"), "{e}");
    assert!(e.contains("`industry factory undrain a` clears it"), "{e}");
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// Once the clear is confirmed the drain is gone: an undrain that then
/// fails on the factory's status leaves the mark off, so no factory sits
/// under the mark with no drain.
#[tokio::test(start_paused = true)]
async fn an_upgrade_whose_clear_took_but_whose_status_lags_leaves_no_mark() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a status --json", &[stale(no_status_limit())]);
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(!said.iter().any(|l| l.contains("undrained")), "{said:?}");
    let clears = f
        .calls()
        .iter()
        .filter(|c| *c == "tehas@a limit clear")
        .count();
    assert_eq!(clears, 1, "{:#?}", f.calls());
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// Where each call that holds `part` stands among `calls`.
fn at_each(calls: &[String], part: &str) -> Vec<usize> {
    calls
        .iter()
        .enumerate()
        .filter(|(_, c)| c.contains(part))
        .map(|(i, _)| i)
        .collect()
}

/// The end of an upgrade undrains before the factory's timers and paths
/// start, then checks the dispatch timer, asks a poll, checks `tehas
/// limit` and waits for a status newer than the clear
/// (tehas-app/tehas-industry#3197). The timers start once, after the
/// undrain; the install before it starts none.
#[tokio::test]
async fn an_upgrade_undrains_before_its_timers_start_and_asks_a_poll() {
    for d in [Dirs::release("v2.30.0"), Dirs::new("v2.30.0")] {
        let f = upgradable("v2.30.0", "v2.31.0");
        let (r, said) = run_tag(&f, &d, "v2.31.0").await;
        r.unwrap();
        let calls = f.calls();
        assert_eq!(at_each(&calls, "list-unit-files").len(), 1, "{calls:#?}");
        in_order(
            &calls,
            &[
                "install.sh --check",
                "port clear note a Drain",
                "tehas@a limit clear",
                "tehas@a limit --json",
                "list-unit-files",
                "systemctl --user is-active --quiet tehas-dispatch.timer",
                "tehas@a wake",
                "tehas@a limit --json",
                "tehas@a status --json",
            ],
        );
        assert!(
            !calls
                .iter()
                .any(|c| c.contains("systemctl --user start tehas-dispatch.timer")),
            "an active timer is left as it is: {calls:#?}"
        );
        in_order(
            &said,
            &[
                "at v2.31.0",
                "start the enabled timers and paths",
                "start the dispatch timer where it is not active: already done",
                "undrained: the drain is cleared and the loop sets its limits again; its limit: none",
            ],
        );
    }
}

/// A dispatch timer that is not active once the timers and paths started
/// is started, as the factory's user, before the poll is asked.
#[tokio::test]
async fn an_upgrade_starts_a_dispatch_timer_that_is_not_active() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    user_exits(
        &f,
        &[
            "systemctl",
            "--user",
            "is-active",
            "--quiet",
            "tehas-dispatch.timer",
        ],
        &[3],
    );
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    r.unwrap();
    let calls = f.calls();
    let start = at_each(&calls, "systemctl --user start tehas-dispatch.timer");
    assert_eq!(start.len(), 1, "{calls:#?}");
    assert!(
        calls[start[0]].contains("as User"),
        "as the factory's user: {}",
        calls[start[0]]
    );
    in_order(
        &calls,
        &[
            "tehas@a limit clear",
            "list-unit-files",
            "systemctl --user start tehas-dispatch.timer",
            "tehas@a wake",
            "tehas@a status --json",
        ],
    );
}

/// No status newer than the upgrade's clear within two polls: the upgrade
/// fails, names the dispatch timer and the poll to ask, and never says the
/// factory is undrained. The clear took, so the mark stays off.
#[tokio::test(start_paused = true)]
async fn an_upgrade_with_no_poll_after_its_undrain_fails_naming_the_timer() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer(
        "tehas@a status --json",
        &[before_the_clear(no_status_limit())],
    );
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    names_the_timer(&e);
    assert!(!said.iter().any(|l| l.contains("undrained")), "{said:?}");
    assert!(f.ran("tehas@a wake"), "{:#?}", f.calls());
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// Issue 1507: an upgrade that stopped after the move leaves the factory at
/// its tag with the upgrade's drain on. The retry installs again and only
/// then undrains; it does not say "already at".
#[tokio::test]
async fn a_factory_at_its_tag_with_an_upgrades_drain_is_installed_again_before_the_undrain() {
    let d = Dirs::new("v2.30.0");
    let f = upgradable("v2.30.0", "v2.30.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.drain_note("upgrade");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            "git clone --quiet --branch v2.30.0",
            "./install.sh --check",
            "tehas@a api --json",
            "port clear note a Drain",
            "tehas@a limit clear",
        ],
    );
    assert!(
        !said.iter().any(|l| l.starts_with("already at")),
        "{said:?}"
    );
    assert!(said.contains(&"at v2.30.0".to_owned()), "{said:?}");
}

/// The same on the release route, where the machine answers the tag: the
/// answer is the login user's own tehas, and the mark says only that an
/// install was left owed. Neither proves an update of the tag, so the
/// retry runs `tehas update` again, and the setup follows it
/// (tehas-app/tehas-industry#2667).
#[tokio::test]
async fn a_release_at_its_tag_with_an_upgrades_drain_runs_the_update_and_setup_again() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.31.0", "v2.31.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.drain_note("upgrade");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            &update_cmd("v2.31.0"),
            "/home/tehas/tehas/current/bin/tehas setup",
            "tehas@a api --json",
            "port clear note a Drain",
            "tehas@a limit clear",
        ],
    );
}

/// The steps a second run of a stopped upgrade makes again: the install
/// from a release sets up, one from a checkout installs.
fn installs(calls: &[String]) -> usize {
    calls
        .iter()
        .filter(|c| {
            c.contains("/home/tehas/tehas/current/bin/tehas setup")
                || c.ends_with(": ./install.sh ")
        })
        .count()
}

/// An upgrade of factory `a` that moved it to v2.31.0 and stopped in its
/// install, on `d`; what stopped it is put right again.
async fn stopped_in_the_install(f: &Fake, d: &Dirs) {
    let check = ["./install.sh", "--check"];
    user_exits(f, &check, &[1]);
    let (r, _) = run_upgrade(f, d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("install.sh --check"), "{e}");
    user_exits(f, &check, &[0]);
}

/// A person drained the factory, and the upgrade then stopped between
/// `tehas update` and the end of the install. The second run of the same
/// command does the install, and the person's drain stays theirs: no run
/// marks it or clears it (tehas-app/tehas-industry#3221).
#[tokio::test]
async fn a_second_upgrade_of_a_factory_a_person_drained_finishes_the_install() {
    for d in [Dirs::release("v2.31.0"), Dirs::new("v2.31.0")] {
        let f = upgradable("v2.30.0", "v2.31.0");
        f.answer("tehas@a limit --json", &[a_drain()]);
        stopped_in_the_install(&f, &d).await;
        let before = f.calls().len();
        let (r, said) = run_upgrade(&f, &d).await;
        r.unwrap();
        let calls = f.calls()[before..].to_vec();
        assert_eq!(installs(&calls), 1, "{said:?} {calls:#?}");
        assert!(
            !said.iter().any(|l| l.starts_with("already at")),
            "{said:?}"
        );
        assert!(said.iter().any(|l| l.contains("stays drained")), "{said:?}");
        assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
        assert!(
            f.port()
                .never(|c| matches!(c, Call::SetNote(_, Note::Drain, _))),
            "{:#?}",
            f.calls()
        );
        // Finished, a third run has nothing to do.
        let before = f.calls().len();
        let (r, said) = run_upgrade(&f, &d).await;
        r.unwrap();
        assert_eq!(said, ["already at v2.31.0"]);
        assert_eq!(installs(&f.calls()[before..]), 0);
    }
}

/// The same factory made by an industry that left no record of the
/// upgrade: it runs the tag, holds a drain that is not an upgrade's, and
/// nothing says that the install was finished. The command does the install
/// at the same release, and leaves the drain.
#[tokio::test]
async fn a_drained_factory_at_its_tag_with_no_record_of_its_install_is_set_up_again() {
    for d in [Dirs::release("v2.31.0"), Dirs::new("v2.31.0")] {
        let f = upgradable("v2.31.0", "v2.31.0");
        f.answer("tehas@a limit --json", &[a_drain()]);
        let (r, said) = run_upgrade(&f, &d).await;
        r.unwrap();
        assert_eq!(installs(&f.calls()), 1, "{said:?} {:#?}", f.calls());
        assert!(said.iter().any(|l| l.contains("stays drained")), "{said:?}");
        assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
        assert_eq!(upgrade_marked(&f, "a"), Ok(false));
    }
}

/// An upgrade that set its own drain and stopped in the install is
/// remembered when a person then drains the factory, which makes the drain
/// theirs, or undrains it: the next run finishes the install in both.
#[tokio::test]
async fn a_stopped_upgrade_is_remembered_over_a_persons_drain_and_undrain() {
    for undrains in [false, true] {
        let d = Dirs::release("v2.31.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        stopped_in_the_install(&f, &d).await;
        assert_eq!(upgrade_marked(&f, "a"), Ok(true));
        if undrains {
            undrain_asked(&f, &f, "a", None, &mut quiet())
                .await
                .unwrap();
            f.answer("tehas@a limit --json", &[no_limit(), no_limit(), a_drain()]);
        } else {
            forget_upgrade_drain(&f, "a", &mut quiet());
        }
        assert_eq!(upgrade_marked(&f, "a"), Ok(false));
        let before = f.calls().len();
        let (r, said) = run_upgrade(&f, &d).await;
        r.unwrap();
        let calls = f.calls()[before..].to_vec();
        assert_eq!(installs(&calls), 1, "{undrains}: {said:?} {calls:#?}");
        assert_eq!(
            calls.iter().any(|c| c == "tehas@a limit clear"),
            undrains,
            "{said:?}"
        );
    }
}

/// The way back that a refused create names: an upgrade to the older tag that
/// stops at its `tehas update` is finished by the same command. The older
/// release's lines are on the machine then and the newer release is still in
/// use, and no upgrade asks which one that is, as a create does.
#[tokio::test]
async fn an_upgrade_back_that_stopped_at_the_update_is_finished_by_the_same_command() {
    let (newer, older) = ("v2.31.0", "v2.30.0");
    let d = Dirs::release(older);
    let f = upgradable(newer, older);
    user_exits(&f, &["bash", "-c", &update_script(older)], &[1, 0]);
    let (r, _) = run_tag(&f, &d, older).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("stays drained"), "{e}");
    assert!(
        f.ran("port set note a Install begun v2.30.0"),
        "{:#?}",
        f.calls()
    );
    let first = f.calls().len();

    f.answer("tehas@a api --json", &[api(newer), api(older)]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.drain_note("upgrade");
    let (r, said) = run_tag(&f, &d, older).await;
    assert_eq!(outcome(r), (0, String::new()), "{said:?}");
    let calls = f.calls();
    in_order(
        &calls[first..],
        &[
            "tehas@a drain --wait",
            "instance.env",
            &update_cmd(older),
            "/home/tehas/tehas/current/bin/tehas setup",
            "port clear note a Drain",
            "tehas@a limit clear",
        ],
    );
    assert!(f.ran("port set note a Install done v2.30.0"), "{calls:#?}");
    assert!(!calls.iter().any(|c| c.contains("readlink")), "{calls:#?}");
}

/// The retry's setup fails again: the factory stays drained and marked.
#[tokio::test]
async fn a_retry_whose_setup_fails_again_keeps_the_drain() {
    let d = Dirs::new("v2.30.0");
    let f = upgradable("v2.30.0", "v2.30.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.drain_note("upgrade");
    f.answer("git clone --quiet --branch v2.30.0", &[out(128, "", "no")]);
    let (r, _) = run_upgrade(&f, &d).await;
    let (_, e) = outcome(r);
    assert!(e.contains("stays drained"), "{e}");
    assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    assert!(
        f.port()
            .never(|c| matches!(c, Call::ClearNote(_, Note::Drain)))
    );
}

#[tokio::test]
async fn a_failed_upgrade_says_how_its_drain_ends() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.30.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (_, e) = outcome(r);
    assert!(
        e.contains("until an upgrade succeeds or `industry factory undrain a`"),
        "{e}"
    );
    assert!(f.did(&Call::SetNote(name(), Note::Drain, "upgrade".to_owned())));
    assert!(
        f.port()
            .never(|c| matches!(c, Call::ClearNote(_, Note::Drain)))
    );
}

#[tokio::test]
async fn upgrade_refuses_a_persons_limit() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("quiet weekend"), "{e}");
    assert!(!f.ran("tehas@a drain") && !f.ran("git clone"));
}

#[tokio::test]
async fn a_failed_install_leaves_the_factory_drained() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    user_exits(&f, &["./install.sh", "--check"], &[1]);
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
            .filter(|c| c.contains(" clear /home/tehas tehas-upgrade"))
            .count(),
        1,
        "only the clearing before; the old checkout is kept"
    );
}

/// An upgrade's install that fails at `failed`, a step after where the
/// install once started the timers and paths: the run exits 1, the drain
/// and its mark are kept, no limit is cleared, and the timers and paths
/// start exactly once, after the failed step.
async fn a_failed_install_step_starts_the_timers_once(failed: &[&str]) {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    user_exits(&f, failed, &[1]);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("stays drained"), "{e}");
    let calls = f.calls();
    assert!(f.ran("tehas@a drain --wait"), "{calls:#?}");
    assert!(!f.ran("tehas@a limit clear"), "{calls:#?}");
    assert!(f.did(&Call::SetNote(name(), Note::Drain, "upgrade".to_owned())));
    assert!(
        f.port()
            .never(|c| matches!(c, Call::ClearNote(_, Note::Drain)))
    );
    let step = failed.join(" ");
    let last_failed = *at_each(&calls, &step).last().expect("the failed step ran");
    let starts = at_each(&calls, "list-unit-files");
    assert_eq!(starts.len(), 1, "{calls:#?}");
    assert!(starts[0] > last_failed, "{calls:#?}");
}

#[tokio::test]
async fn a_failed_install_check_starts_the_timers_and_keeps_the_drain() {
    a_failed_install_step_starts_the_timers_once(&["./install.sh", "--check"]).await;
}

#[tokio::test]
async fn a_failed_mcp_restart_in_the_install_starts_the_timers_and_keeps_the_drain() {
    a_failed_install_step_starts_the_timers_once(&[
        "sh",
        "-c",
        "systemctl --user is-active --quiet tehas-mcp.service || exit 0; \
         exec systemctl --user try-restart tehas-mcp.service",
    ])
    .await;
}

#[tokio::test]
async fn a_wrong_tag_after_the_install_leaves_the_factory_drained() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.30.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("reports v2.30.0, not v2.31.0"), "{e}");
    assert!(!f.ran("tehas@a limit clear"));
    // The factory stays drained, and its timers and paths start all the
    // same, as the install started them before.
    assert_eq!(at_each(&f.calls(), "list-unit-files").len(), 1);
}

// --- Upgrade from a release ---------------------------------------------------

/// A run as the factory's user in its home, with its units reachable.
const UPDATE: &str =
    "port exec a as User { name: UserName(\"tehas\"), session: Some(1001) } in /home/tehas within";

#[tokio::test]
async fn upgrade_to_a_release_that_moves_a_pin_levels_the_tools_before_the_check() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    // Dependencies NOT OK until bootstrap.sh user has run, then all OK.
    user_exits(&f, &["./install.sh", "--check"], &[1, 0]);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "exec /home/tehas/tehas/current/bin/tehas update --to v2.31.0",
            "/home/tehas/tehas/current/bin/tehas setup",
            "./install.sh --check",
            "./bootstrap.sh user",
            "/home/tehas/tehas/bin/tehas update --pending",
            "./install.sh --check",
            "tehas@a limit clear",
        ],
    );
    assert!(
        said.contains(&provision::create::LEVEL_TOOLS.to_owned()),
        "{said:?}"
    );
}

#[tokio::test]
async fn upgrade_from_a_release_is_tehas_update_to_then_the_install_again() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            ": bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v2.31.0",
            "/home/tehas/tehas/current/bin/tehas setup --repo acme/a --labelers alice",
            " in /home/tehas/tehas/current ",
            "tehas@a api --json",
            "tehas@a limit clear",
        ],
    );
    assert!(
        calls
            .iter()
            .any(|c| c.contains(" in /home/tehas/tehas/current ")
                && c.ends_with("./install.sh --check")),
        "the install runs from the release: {calls:#?}"
    );
    let update = calls
        .iter()
        .find(|c| c.contains(&update_head_to()))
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
    assert!(said.contains(&"at v2.31.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn a_failed_tehas_update_leaves_the_factory_drained() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    user_exits(&f, &["bash", "-c", &update_script("v2.31.0")], &[1]);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains(&update_cmd("v2.31.0")) && e.contains("stays drained"),
        "{e}"
    );
    assert!(!f.ran("tehas@a limit clear"));
    assert!(!f.calls().iter().any(|c| c.contains("tehas setup")));
}

/// The instance files pushed before `tehas update`, as the fake recorded
/// them: each push naming a file of the instance directory.
fn early_pushes(calls: &[String]) -> Vec<String> {
    let head = update_head();
    let at = calls
        .iter()
        .position(|c| c.contains(&update_head_to()))
        .expect(&head);
    calls[..at]
        .iter()
        .filter(|c| c.starts_with("port push ") && c.contains(".config/tehas/instance/"))
        .cloned()
        .collect()
}

#[tokio::test]
async fn upgrade_from_a_release_pushes_the_instance_files_before_tehas_update() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    // The image is built by `tehas update`, on the files it finds on the
    // machine: they have to be pushed first (issue 133).
    let up = update_cmd("v2.31.0");
    in_order(
        &calls,
        &["tehas@a drain --wait", "instance/instance.env", up.as_str()],
    );
    // The machine runs v2.30.0: no pushed copy names the installation or
    // a login.
    for (_, to, text) in f.port().pushed() {
        let text = String::from_utf8(text).unwrap();
        if to.as_str().ends_with("/instance.env") {
            assert!(!text.contains("TEHAS_GITHUB_APP_INSTALLATION"), "{text}");
            assert!(!text.contains("TEHAS_BOT_LOGIN"), "{text}");
        }
    }
    let instance = provision::create::instance_on_machine("tehas");
    let dir = d.repo.join("factories/a");
    let pushed = early_pushes(&calls);
    // `port push <from> <to> as ...`: the machine's name is glued to the
    // destination, so compare the two paths on their own.
    let parts = |line: &str| {
        let a: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(a[..2], ["port", "push"], "{line}");
        assert_eq!(a[4..], ["as", "tehas:tehas", "mode", "0600"], "{line}");
        (a[2].to_owned(), a[3].to_owned())
    };
    // The push of `instance.env` is the only one industry reads from a
    // directory of its own: the copy with the size's concurrency, which is
    // gone once the run ends. Its contents are the install's tests.
    let copy = parts(&pushed[0]).0;
    // The prefix is the temp directory `create` writes into, not `/tmp`: a host
    // with TMPDIR set elsewhere, as a factory's sandbox has, puts that copy
    // there, and this assertion is about the copy's shape, not about where the
    // host keeps its temp files.
    let owned = format!("{}/industry-create-a-", std::env::temp_dir().display());
    assert!(
        copy.starts_with(&owned) && copy.ends_with("/instance.env"),
        "industry's own copy of instance.env: {copy}"
    );
    let dir_name = dir.display().to_string();
    let want = [
        (copy, format!("a{instance}/instance.env")),
        (
            format!("{dir_name}/models.json"),
            format!("a{instance}/models.json"),
        ),
        (
            format!("{dir_name}/settings.json"),
            format!("a{instance}/settings.json"),
        ),
    ];
    let got: Vec<(String, String)> = pushed.iter().map(|c| parts(c)).collect();
    assert_eq!(
        got, want,
        "every file of the factory's directory, the repository's own copy, \
         to the instance tehas builds its image on"
    );
}

#[tokio::test]
async fn upgrade_from_a_release_pushes_the_tokens_before_tehas_update() {
    // A factory's env from an older industry still held GH_CYCLE_TOKEN,
    // which tehas refuses: `tehas update` read it and stopped,
    // leaving the factory drained (issue 972). The upgrade pushes the tokens
    // `create` would, first.
    let d = Dirs::release("v2.31.0");
    let env = d.secrets.join("a.env");
    std::fs::write(&env, format!("{}GH_CYCLE_TOKEN=ghp_x\n", key_line())).unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    let to = "a/home/tehas/.config/tehas/env";
    let head = update_head();
    let update = calls
        .iter()
        .position(|c| c.contains(&update_cmd("v2.31.0")))
        .expect(&head);
    assert!(
        calls[..update]
            .iter()
            .any(|c| c.starts_with(&format!("port put {to} "))),
        "the tokens are pushed before tehas update: {calls:#?}"
    );
    let pushed: Vec<(String, String)> = f
        .port()
        .bodies()
        .into_iter()
        .map(|(t, p, text)| {
            (
                format!("{}{}", t.name(), p.as_str()),
                String::from_utf8(text).unwrap(),
            )
        })
        .collect();
    let first = pushed
        .iter()
        .find(|(dest, _)| dest == to)
        .map(|(_, text)| text.clone())
        .expect("a push of the tokens");
    assert!(!first.contains("GH_CYCLE_TOKEN"), "{first}");
    assert!(first.contains("TEHAS_MANAGER_VERSION=v9.8.7\n"), "{first}");
    // The install after it pushes the same text.
    let all: Vec<&String> = pushed
        .iter()
        .filter(|(dest, _)| dest == to)
        .map(|(_, text)| text)
        .collect();
    assert_eq!(all.len(), 2, "{pushed:#?}");
    assert_eq!(all[0], all[1]);
}

#[tokio::test]
async fn an_upgrade_that_cannot_make_the_tokens_touches_nothing() {
    // A token the settings refuse stops the upgrade before the drain, as it
    // stops `create` before the machine (AGENTS.md rule 2).
    let d = Dirs::release("v2.31.0");
    let env = d.secrets.join("a.env");
    std::fs::write(&env, format!("{}GH_TOKEN=ghp_x\n", key_line())).unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("GH_TOKEN"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
    assert!(!f.calls().iter().any(|c| c.contains(&update_head())));
}

#[tokio::test]
async fn an_upgrade_pushes_only_the_files_the_factory_has() {
    let d = Dirs::release("v2.31.0");
    std::fs::remove_file(d.repo.join("factories/a/settings.json")).unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let pushed: Vec<String> = early_pushes(&f.calls())
        .iter()
        .map(|c| {
            c.split_whitespace()
                .nth(3)
                .unwrap()
                .split('/')
                .next_back()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        pushed,
        ["instance.env", "models.json"],
        "a file the factory does not have is not pushed"
    );
}

#[tokio::test]
async fn no_drain_upgrade_pushes_no_instance_file() {
    // deploy/README.md: --no-drain runs only `tehas update --to <tag>`, so a
    // change to the instance still needs `industry factory create`.
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("port pu") && c.contains(".config/tehas/")),
        "--no-drain writes nothing to the machine: {calls:#?}"
    );
    assert!(calls.iter().any(|c| c.contains(&update_cmd("v2.31.0"))));
}

#[tokio::test]
async fn a_failed_push_of_the_instance_files_leaves_the_factory_drained() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.port().fail(
        Op::Push,
        Times::Always,
        Fault::Refused(Refusal::Invalid, Said::new("the container is read only")),
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("push instance.env"), "{e}");
    assert!(e.contains("stays drained"), "{e}");
    let calls = f.calls();
    assert!(
        !calls.iter().any(|c| c.contains(&update_head())),
        "no update after a push that failed: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("tehas setup")),
        "{calls:#?}"
    );
    assert!(!f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn no_drain_upgrade_sends_no_drain() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, said) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    let up = update_cmd("v2.31.0");
    in_order(&calls, &[up.as_str(), "tehas@a api --json"]);
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("tehas@a drain") || c.contains("tehas@a limit")),
        "no drain, undrain or limit call: {calls:#?}"
    );
    assert!(said.contains(&"at v2.31.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn no_drain_upgrade_leaves_a_persons_limit() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    assert!(!f.ran("tehas@a limit clear") && !f.ran("tehas@a drain"));
}

#[tokio::test]
async fn a_failed_no_drain_upgrade_does_not_claim_a_drain() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    user_exits(&f, &["bash", "-c", &update_script("v2.31.0")], &[1]);
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains(&update_cmd("v2.31.0")), "{e}");
    assert!(!e.contains("drained"), "{e}");
}

#[tokio::test]
async fn no_drain_upgrade_runs_only_tehas_update() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    assert!(calls.iter().any(|c| c.contains(&update_cmd("v2.31.0"))));
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("setup") || c.contains("install.sh")),
        "{calls:#?}"
    );
}

#[tokio::test]
async fn no_drain_upgrade_refuses_a_checkout_source() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("from a release"), "{e}");
    assert!(f.calls().iter().all(|c| !c.contains("git clone")));
}

// --- Upgrade with --tag -----------------------------------------------------

/// The command's own check of the settings checkout: git run as the
/// industry user, never as root in a checkout that user can change.
fn git_status(repo: &str) -> String {
    format!("runuser -u industry -- git -C {repo} status --porcelain -- factories/a/factory.toml")
}

#[tokio::test]
async fn upgrade_with_a_tag_bumps_factory_toml_after_reading_the_running_release() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v2.31.0"), "the file is the key");
    let calls = f.calls();
    let up = update_cmd("v2.31.0");
    in_order(
        &calls,
        &[
            "runuser -u industry -- git -C ",
            "tehas@a api --json",
            "tehas@a drain --wait",
            up.as_str(),
            "tehas@a api --json",
            "tehas@a limit clear",
        ],
    );
    assert!(
        said.contains(&"factories/a/factory.toml now says v2.31.0".to_owned()),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|l| l.contains("v2.31.0 and is not committed")
                && l.contains("pull request")
                && l.contains("nothing left to do here")),
        "the owner commits the settings change: {said:?}"
    );
}

/// A release without the read interface does not know its unit, which goes off
/// once, before the move and after the drain: the factory is read for as long as
/// the drain waits. No other move stops it.
#[tokio::test]
async fn the_read_server_is_off_before_a_move_to_a_release_without_it() {
    const OFF: &str = "systemctl --user disable --now tehas-read.service";
    let d = Dirs::release("v2.4.0");
    let f = upgradable("v2.4.0", "v2.3.1");
    run_tag(&f, &d, "v2.3.1").await.0.unwrap();
    let calls = f.calls();
    in_order(&calls, &["tehas@a drain", OFF, &update_cmd("v2.3.1")]);
    let off = calls.iter().filter(|c| c.contains(OFF)).count();
    assert_eq!(off, 1, "{calls:#?}");
    // One that does not go off is said and stops nothing.
    let d = Dirs::release("v2.4.0");
    let f = upgradable("v2.4.0", "v2.3.1");
    user_exits(&f, &OFF.split(' ').collect::<Vec<_>>(), &[1]);
    let (r, said) = run_tag(&f, &d, "v2.3.1").await;
    r.unwrap();
    assert!(
        said.iter()
            .any(|line| line
                .contains("offers no read interface, so its health may warn of that unit")),
        "{said:#?}"
    );
    for (from, to) in [
        ("v2.3.1", "v2.4.0"),
        ("v2.4.0", "v2.4.1"),
        ("v2.3.0", "v2.3.1"),
    ] {
        let d = Dirs::release(from);
        let f = upgradable(from, to);
        run_tag(&f, &d, to).await.0.unwrap();
        assert!(!f.calls().iter().any(|c| c.contains(OFF)), "{from} to {to}");
    }
}

/// The tag was merged before the run: nothing is written, so nothing is
/// said to be left to commit (tehas-app/tehas-industry#3273).
#[tokio::test]
async fn upgrade_to_the_tag_the_file_names_already_leaves_nothing_to_commit() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v2.31.0"));
    assert!(
        !said.iter().any(|l| l.contains("not committed")),
        "{said:?}"
    );
}

#[tokio::test]
async fn upgrade_moves_to_a_release_candidate_and_on_to_its_release() {
    let d = Dirs::release("v2.40.0");
    let f = upgradable("v2.40.0", "v2.41.0-rc.1");
    let (r, _) = run_tag(&f, &d, "v2.41.0-rc.1").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v2.41.0-rc.1"));
    assert!(
        f.calls()
            .iter()
            .any(|c| c.contains(&update_cmd("v2.41.0-rc.1"))),
        "{:#?}",
        f.calls()
    );
    for (from, to) in [
        ("v2.41.0-rc.1", "v2.41.0-rc.2"),
        ("v2.41.0-rc.2", "v2.41.0"),
    ] {
        let f = upgradable(from, to);
        let (r, _) = run_tag(&f, &d, to).await;
        r.unwrap();
        assert_eq!(d.factory(), factory_toml(to));
        assert!(
            f.calls().iter().any(|c| c.contains(&update_cmd(to))),
            "{:#?}",
            f.calls()
        );
    }
}

#[tokio::test]
async fn upgrade_to_a_tehas_older_than_lowest_is_refused_naming_both() {
    let d = Dirs::release("v2.30.0");
    let before = d.factory();
    let f = upgradable("v2.30.0", "v0.37.0");
    let (r, _) = run_tag(&f, &d, "v0.37.0").await;
    let (code, why) = outcome(r);
    assert_eq!(code, 78, "{why}");
    assert!(
        why.contains("v0.37.0") && why.contains(factory_api::LOWEST),
        "{why}"
    );
    assert_eq!(d.factory(), before, "factory.toml is not bumped");
    untouched(&f);
}

#[tokio::test]
async fn upgrade_without_a_tag_refuses_a_factory_toml_below_lowest() {
    let d = Dirs::release("v0.37.0");
    let f = upgradable("v0.37.0", "v0.37.0");
    let (r, _) = run_at(&f, &d, false, None).await;
    let (code, why) = outcome(r);
    assert_eq!(code, 78, "{why}");
    assert!(
        why.contains("v0.37.0") && why.contains(factory_api::LOWEST),
        "{why}"
    );
    untouched(&f);
}

#[tokio::test]
async fn upgrade_to_a_v2_prerelease_is_accepted() {
    // v2.0.0-rc.2 comes after LOWEST, v2.0.0-rc.1, in Tag's order: an
    // upgrade to it is accepted, not refused.
    let d = Dirs::release("v2.0.0-rc.1");
    let f = upgradable("v2.0.0-rc.1", "v2.0.0-rc.2");
    let (r, _) = run_tag(&f, &d, "v2.0.0-rc.2").await;
    let (code, why) = outcome(r);
    assert_eq!(code, 0, "not refused with 78: {why}");
    assert_eq!(
        d.factory(),
        factory_toml("v2.0.0-rc.2"),
        "the file is the key"
    );
    assert!(
        f.calls()
            .iter()
            .any(|c| c.contains(&update_cmd("v2.0.0-rc.2"))),
        "{:#?}",
        f.calls()
    );
}

#[tokio::test]
async fn upgrade_to_a_beta_below_the_floor_is_refused_naming_both() {
    // The floor is rc.1: a beta still pauses on the label and requires the
    // control-issue setting, so industry leaves it alone.
    let d = Dirs::release("v2.30.0");
    let before = d.factory();
    let f = upgradable("v2.30.0", "v2.0.0-beta.1");
    let (r, _) = run_tag(&f, &d, "v2.0.0-beta.1").await;
    let (code, why) = outcome(r);
    assert_eq!(code, 78, "{why}");
    assert!(
        why.contains("v2.0.0-beta.1") && why.contains(factory_api::LOWEST),
        "{why}"
    );
    assert_eq!(d.factory(), before, "factory.toml is not bumped");
    untouched(&f);
}

#[tokio::test]
async fn upgrade_to_a_1_x_release_is_refused_naming_both() {
    // The line 2.x starts at: a 1.x release is below LOWEST and is refused,
    // the sentence naming the tag and LOWEST (the v0.37.0 pin above covers
    // only the 0.x side).
    let d = Dirs::release("v2.30.0");
    let before = d.factory();
    let f = upgradable("v2.30.0", "v1.0.0");
    let (r, _) = run_tag(&f, &d, "v1.0.0").await;
    let (code, why) = outcome(r);
    assert_eq!(code, 78, "{why}");
    assert!(
        why.contains("v1.0.0") && why.contains(factory_api::LOWEST),
        "{why}"
    );
    assert_eq!(d.factory(), before, "factory.toml is not bumped");
    untouched(&f);
}

#[tokio::test]
async fn a_checkout_on_a_branch_is_not_a_release_to_refuse() {
    // --tag must be a release tag; a factory.toml may name a branch.
    let d = Dirs::new("main");
    let f = upgradable("main", "main");
    let (r, _) = run_at(&f, &d, false, None).await;
    r.unwrap();
}

#[tokio::test]
async fn upgrade_with_a_tag_installs_at_it_even_from_a_checkout() {
    // The machine follows factory.toml: the install clones at the tag the
    // file holds now, not the one the command started with.
    let d = Dirs::new("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v2.31.0"));
    assert!(
        f.calls()
            .iter()
            .any(|c| c.contains("git clone --quiet --branch v2.31.0")),
        "{:#?}",
        f.calls()
    );
}

#[tokio::test]
async fn an_upgrade_that_bumps_the_tag_and_fails_on_the_machine_says_it_is_not_committed() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    user_exits(&f, &["bash", "-c", &update_script("v2.31.0")], &[1]);
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains(&update_cmd("v2.31.0")) && e.contains("stays drained"),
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
            .any(|l| l.contains("factories/a/factory.toml now says v2.31.0")
                && l.contains("pull request")),
        "{said:?}"
    );
    assert_eq!(
        d.factory(),
        factory_toml("v2.31.0"),
        "the bump is left for the owner, not rolled back"
    );
}

#[tokio::test]
async fn upgrade_with_a_tag_refuses_a_dirty_factory_toml() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer(
        &git_status(&d.repo.display().to_string()),
        &[out(0, " M factories/a/factory.toml\n", "")],
    );
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(r);
    // 78, not 1: the command refused a setting it cannot use, before it
    // wrote anything.
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("not committed"), "{e}");
    // Nothing touched the machine: no port call, no factory command, and no
    // command line on the runner but the checkout's git, so no line of the
    // adapter's either.
    assert!(
        f.calls()
            .iter()
            .all(|c| !c.starts_with("tehas@a") && !c.starts_with("port ")),
        "nothing touched the machine: {:#?}",
        f.calls()
    );
    let lines = f.calls.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .all(|c| c.starts_with("runuser -u industry -- git ")),
        "only git, as the industry user, ran on the host: {lines:#?}"
    );
    assert_eq!(
        d.factory(),
        factory_toml("v2.30.0"),
        "the file is left as it is"
    );
}

#[tokio::test]
async fn upgrade_with_a_tag_refuses_a_checkout_it_cannot_read() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer(
        &git_status(&d.repo.display().to_string()),
        &[out(128, "", "fatal: not a git repository")],
    );
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("git status"), "{e}");
    assert_eq!(d.factory(), factory_toml("v2.30.0"));
}

/// The check that the file to be bumped holds no uncommitted change runs as
/// the industry user, on the one host line for a run as a user: root asks
/// no git of the checkout, so git never reads that user's config as root,
/// and no dubious ownership refusal can stop the bump (#2357).
#[tokio::test]
async fn upgrade_with_a_tag_checks_the_checkout_as_the_industry_user() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    r.unwrap();
    let calls = f.calls();
    let check = format!(
        "runuser -u industry -- git -C {} status --porcelain -- factories/a/factory.toml",
        d.repo.display()
    );
    assert!(calls.iter().any(|c| c == &check), "{calls:#?}");
    assert!(
        !calls.iter().any(|c| c.starts_with("git ")),
        "root asks no git of the checkout: {calls:#?}"
    );
}

/// Root reaches the check only through runuser, so git never reads that
/// user's checkout or config as root. The choice of that line may not
/// wait on any answer the host could give: root is decided first, and no
/// uid is asked of anyone.
#[tokio::test]
async fn as_root_the_upgrade_checks_the_checkout_through_runuser_and_asks_no_uid() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    r.unwrap();
    let calls = f.calls();
    let check = format!(
        "runuser -u industry -- git -C {} status --porcelain -- factories/a/factory.toml",
        d.repo.display()
    );
    assert!(calls.iter().any(|c| c == &check), "{calls:#?}");
    assert!(
        !calls.iter().any(|c| c.starts_with("git ")),
        "root asks no git of the checkout: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("id ")),
        "the line for root rests on no answer of the host: {calls:#?}"
    );
}

/// The industry user is what the elevated run of a host upgrade becomes,
/// and the machine's runuser refuses every caller that is not root, that
/// user among them: the user runs the check's git itself, and git reads a
/// checkout of its own user, so no dubious ownership refusal stops the
/// bump (#2357).
#[tokio::test]
async fn a_caller_that_is_the_industry_user_runs_the_checks_git_directly_in_process() {
    let me = 1000;
    // The clean checkout: the check passes with the user's own git, and
    // the upgrade goes on as it does on root's line.
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("id -u industry", &[out(0, "1000\n", "")]);
    let (r, _) = run_tag_as(&f, &d, "v2.31.0", Some(me)).await;
    r.unwrap();
    let check = format!(
        "git -C {} status --porcelain -- factories/a/factory.toml",
        d.repo.display()
    );
    let calls = f.calls();
    assert!(calls.iter().any(|c| c == &check), "{calls:#?}");
    assert!(
        !calls.iter().any(|c| c.starts_with("runuser ")),
        "the user's own git needs no runuser: {calls:#?}"
    );

    // A person's edit that is not committed yet: the same git sees it,
    // and the bump is refused as it is on root's line.
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("id -u industry", &[out(0, "1000\n", "")]);
    let check = format!(
        "git -C {} status --porcelain -- factories/a/factory.toml",
        d.repo.display()
    );
    f.answer(&check, &[out(0, " M factories/a/factory.toml\n", "")]);
    let (r, _) = run_tag_as(&f, &d, "v2.31.0", Some(me)).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("not committed"), "{e}");
    assert_eq!(
        d.factory(),
        factory_toml("v2.30.0"),
        "the edit is left to its author"
    );
}

/// A caller that is neither root nor the industry user is refused before
/// the checkout is read, by name: the check answers whether root may
/// later act on settings that user can write, so no third process may
/// drive it. The refusal says who it runs as, who it needs, and how to
/// run the command.
#[tokio::test]
async fn a_third_user_is_refused_before_any_git() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer("id -u industry", &[out(0, "1001\n", "")]);
    let (r, _) = run_tag_as(&f, &d, "v2.31.0", Some(1000)).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("1000"), "names who it runs as: {e}");
    assert!(e.contains("industry"), "names the user it needs: {e}");
    assert!(e.contains("1001"), "names that user's uid: {e}");
    assert!(e.contains("sudo"), "says how to run it: {e}");
    let calls = f.calls();
    assert!(
        calls.iter().any(|c| c == "id -u industry"),
        "the user's uid is asked of the host: {calls:#?}"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("git ") || c.starts_with("runuser ")),
        "no git ran, on either line: {calls:#?}"
    );
    assert_eq!(d.factory(), factory_toml("v2.30.0"), "nothing was written");
}

/// A process whose own uid `/proc` did not say takes root's line: it is
/// not known safe to run the check's git itself in a checkout the
/// industry user owns, and not known not to be root, so the fail-safe
/// line is the runuser one, which the machine lets through for root
/// alone, never a direct run on a guess. That line rests on no answer of
/// the host: whether the host would answer this process's own uid,
/// another one, or nothing at all, the runuser line runs, no git of the
/// checkout runs in process, and the user's uid is never asked.
#[tokio::test]
async fn a_process_the_machine_cannot_name_keeps_the_runuser_line_and_asks_no_uid() {
    let own = provision::layout::effective_uid(
        &std::fs::read_to_string("/proc/self/status").unwrap_or_default(),
    )
    .unwrap_or(1000);
    for answer in [Some(own), Some(own + 1), None] {
        // Clean: the check passes on root's line and the upgrade goes on
        // as it does for root.
        let d = Dirs::release("v2.30.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        match answer {
            Some(uid) => f.answer("id -u industry", &[out(0, &format!("{uid}\n"), "")]),
            None => f.answer(
                "id -u industry",
                &[out(1, "", "id: industry: no such user")],
            ),
        };
        let check = format!(
            "runuser -u industry -- git -C {} status --porcelain -- factories/a/factory.toml",
            d.repo.display()
        );
        let (r, _) = run_tag_as(&f, &d, "v2.31.0", None).await;
        r.unwrap();
        let calls = f.calls();
        assert!(
            calls.iter().any(|c| c == &check),
            "root's line ran: {calls:#?}"
        );
        assert!(
            !calls.iter().any(|c| c.starts_with("git ")),
            "an unknown caller runs no git itself: {calls:#?}"
        );
        assert!(
            !calls.iter().any(|c| c.starts_with("id ")),
            "the line for an unknown caller rests on no answer of the host: {calls:#?}"
        );

        // A person's edit that is not committed yet: the same line sees
        // it, and the bump is refused as it is on root's line.
        let d = Dirs::release("v2.30.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        match answer {
            Some(uid) => f.answer("id -u industry", &[out(0, &format!("{uid}\n"), "")]),
            None => f.answer(
                "id -u industry",
                &[out(1, "", "id: industry: no such user")],
            ),
        };
        let check = format!(
            "runuser -u industry -- git -C {} status --porcelain -- factories/a/factory.toml",
            d.repo.display()
        );
        f.answer(&check, &[out(0, " M factories/a/factory.toml\n", "")]);
        let (r, _) = run_tag_as(&f, &d, "v2.31.0", None).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 78, "{e}");
        assert!(e.contains("not committed"), "{e}");
        let calls = f.calls();
        assert!(
            calls.iter().any(|c| c == &check),
            "root's line ran: {calls:#?}"
        );
        assert!(
            !calls.iter().any(|c| c.starts_with("git ")),
            "an unknown caller runs no git itself: {calls:#?}"
        );
        assert!(
            !calls.iter().any(|c| c.starts_with("id ")),
            "the line for an unknown caller rests on no answer of the host: {calls:#?}"
        );
        assert_eq!(d.factory(), factory_toml("v2.30.0"), "nothing was written");
    }
}

#[tokio::test]
async fn upgrade_refuses_a_tag_that_is_not_a_release_tag() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_tag(&f, &d, "0.9").await;
    let (code, e) = outcome(r);
    // 78, not 1: a flag value industry cannot use is refused before anything
    // is written.
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("release tag"), "{e}");
    assert!(f.calls().is_empty(), "refused before asking anything");
    assert_eq!(d.factory(), factory_toml("v2.30.0"));
}

#[tokio::test]
async fn upgrade_without_a_tag_changes_no_settings() {
    let d = Dirs::new("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    run_upgrade(&f, &d).await.0.unwrap();
    assert_eq!(d.factory(), factory_toml("v2.31.0"));
    assert!(
        f.calls()
            .iter()
            .all(|c| !c.starts_with("runuser -u industry -- git ")),
        "no settings check, no settings change: {:#?}",
        f.calls()
    );
}

#[tokio::test]
async fn upgrade_without_a_tag_moves_a_release_factory_to_the_newest_release() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    f.answer(
        "tehas@a status --json",
        &[versions("v2.30.0", "v2.31.0", Some(true))],
    );
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v2.31.0"), "bumped as --tag does");
    let up = update_cmd("v2.31.0");
    in_order(
        &f.calls(),
        &[
            "tehas@a status --json",
            "runuser -u industry -- git -C ",
            "tehas@a drain --wait",
            up.as_str(),
        ],
    );
    assert!(!f.ran("curl"), "the factory names its newest release");
    assert!(
        said.contains(&"the factory says v2.31.0 is the newest release".to_owned()),
        "{said:?}"
    );
    assert!(
        said.iter().any(|l| l.contains("is not committed")),
        "{said:?}"
    );
}

#[tokio::test]
async fn upgrade_without_a_tag_keeps_a_factory_toml_the_factory_does_not_run() {
    // A release candidate in the file, and the factory still on the release
    // before it, which says it is behind an older one.
    let d = Dirs::release("v2.31.0-rc.1");
    let f = upgradable("v2.30.0", "v2.31.0-rc.1");
    f.answer(
        "tehas@a status --json",
        &[versions("v2.30.0", "v2.30.1", Some(true))],
    );
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v2.31.0-rc.1"));
    assert!(
        f.calls()
            .iter()
            .any(|c| c.ends_with(&update_cmd("v2.31.0-rc.1"))),
        "{:#?}",
        f.calls()
    );
    assert!(
        !said.iter().any(|l| l.contains("newest release")),
        "{said:?}"
    );
}

#[tokio::test]
async fn upgrade_without_a_tag_of_a_factory_that_is_not_behind_moves_nothing_in_the_file() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.31.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v2.31.0"));
    assert!(
        !f.ran("runuser -u industry -- git "),
        "no bump, so no check of the checkout"
    );
}

#[tokio::test]
async fn upgrade_that_cannot_find_the_newest_release_stops_before_the_machine() {
    let mut no_versions: Value = serde_json::from_str(STATUS).unwrap();
    no_versions.as_object_mut().unwrap().remove("versions");
    let cases = [
        ("unreadable", out(1, "", "tehas: no")),
        ("no versions", out(0, &no_versions.to_string(), "")),
        ("behind unknown", versions("v2.30.0", "v2.31.0", None)),
        ("no latest", {
            let mut v: Value = serde_json::from_str(STATUS).unwrap();
            v["versions"] = json!({"platform": {"release": "v2.30.0", "behind": true}});
            out(0, &v.to_string(), "")
        }),
        ("latest not a tag", versions("v2.30.0", "main", Some(true))),
    ];
    for (case, answer) in cases {
        let d = Dirs::release("v2.30.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        f.answer("tehas@a status --json", &[answer]);
        let (r, _) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{case}");
        assert!(e.contains("Pass --tag"), "{case}: {e}");
        assert_eq!(d.factory(), factory_toml("v2.30.0"), "{case}");
        assert!(
            !f.calls()
                .iter()
                .any(|c| c.starts_with("tehas@a") && !c.starts_with("tehas@a status")),
            "{case}: {:#?}",
            f.calls()
        );
    }
}

#[tokio::test]
async fn upgrade_with_a_tag_asks_no_one_for_the_newest_release() {
    let d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    // The factory would name a newer release, were it asked.
    f.answer(
        "tehas@a status --json",
        &[versions("v2.30.0", "v2.99.0", Some(true))],
    );
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    r.unwrap();
    // The one status read is the undrain's wait for a poll, after its
    // clear and the poll it asked: nothing before it asks the factory
    // which release is newest, and nothing goes by its answer.
    let calls = f.calls();
    let reads = at_each(&calls, "tehas@a status --json");
    assert_eq!(reads.len(), 1, "{calls:#?}");
    let wake = calls.iter().position(|c| c == "tehas@a wake").unwrap();
    assert!(wake < reads[0], "{calls:#?}");
    assert!(!calls.iter().any(|c| c.contains("v2.99.0")), "{calls:#?}");
    assert!(!said.iter().any(|l| l.contains("v2.99.0")), "{said:?}");
    assert_eq!(d.factory(), factory_toml("v2.31.0"));
    assert!(!f.ran("curl"));
}

// --- A factory's keys are read before it is touched (AGENTS.md rule 2) --------

/// Factory `a` in `[workshop]`, so an upgrade writes its MCP key.
fn with_workshop(d: &mut Dirs) {
    d.settings.workshop = Some(settings::Workshop {
        annexes: Vec::new(),
        listen: "127.0.0.1:8490".parse().unwrap(),
        factories: vec!["a".to_owned()],
        pass_minutes: 10,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        model: "m".to_owned(),
        pool: "main".to_owned(),
        public_text: false,
        url: None,
        tickets: settings::Tickets::Labels,
        senders: Default::default(),
    });
}

/// Nothing that changes the factory ran.
fn untouched(f: &Fake) {
    let up = update_head_to();
    for c in f.calls() {
        for changes in ["drain --wait", up.as_str(), "tehas setup", " clone "] {
            assert!(!c.contains(changes), "{c}");
        }
    }
}

#[tokio::test]
async fn upgrade_with_no_key_stops_before_the_drain() {
    for mut d in [Dirs::release("v2.31.0"), Dirs::new("v2.31.0")] {
        with_workshop(&mut d);
        let f = upgradable("v2.30.0", "v2.31.0");
        let (r, _) = run_upgrade(&f, &d).await;
        let (code, why) = outcome(r);
        assert_ne!(code, 0);
        assert!(why.contains("INDUSTRY_MCP_KEY_A"), "{why}");
        assert!(!why.contains("drained"), "nothing was drained: {why}");
        untouched(&f);
    }
}

#[tokio::test]
async fn upgrade_with_a_malformed_key_stops_before_the_drain() {
    let mut d = Dirs::release("v2.31.0");
    with_workshop(&mut d);
    std::fs::write(
        d.secrets.join("a.env"),
        format!("{}INDUSTRY_MCP_KEY_A=short\n", key_line()),
    )
    .unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, why) = outcome(r);
    assert_ne!(code, 0);
    assert!(why.contains("at least 32"), "{why}");
    untouched(&f);
}

#[tokio::test]
async fn upgrade_with_a_good_key_goes_on() {
    let mut d = Dirs::release("v2.31.0");
    with_workshop(&mut d);
    let key = "k".repeat(40);
    std::fs::write(
        d.secrets.join("a.env"),
        format!("{}INDUSTRY_MCP_KEY_A={key}\n", key_line()),
    )
    .unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(f.ran("tehas@a drain --wait"));
    assert!(f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn no_drain_writes_no_env_so_it_needs_no_key() {
    let mut d = Dirs::release("v2.31.0");
    with_workshop(&mut d);
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
}

/// A run of the factory's user whose command has `text` in it answers
/// `code`, printing `stdout` and saying `said`, before any answer given
/// earlier.
fn user_says(f: &Fake, text: &'static str, code: i32, stdout: &'static str, said: &'static str) {
    f.port().guest(move |_, run, _, _| {
        let line = format!("{} {}", run.cmd.program(), run.cmd.args().join(" "));
        (matches!(run.who, Who::User { .. }) && line.contains(text)).then(|| Ran {
            ended: Ended::Exit(code),
            stdout: stdout.as_bytes().to_vec(),
            said: said.to_owned(),
        })
    });
}

/// tehas's export answer, its vendored sample, naming `next` as the cursor
/// to keep.
fn export_answer(next: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../vendor/tehas/api/export.empty.json"
    ))
    .unwrap();
    v["next"] = serde_json::json!(next);
    v.to_string()
}

/// The host's Incus client says `version`.
fn on_incus(f: &Fake, version: Option<(u32, u32)>) {
    let version = version.map(|(major, minor)| provision::Version { major, minor });
    f.port().host(version, true, true);
}

/// Whether `run` is the factory's export of its cycles.
fn is_export(run: &Run) -> bool {
    run.cmd.args().join(" ").contains("tehas export --json")
}

/// Factory `a` with `[archive]` in a directory of the test's own, on a host
/// whose Incus copies a history, and its
/// archive job's answers: `mktemp` names the export's directory, the export
/// writes its cycles there and moves the cursor on, and the factory's tehas
/// has no analytics.
fn archived(d: &mut Dirs, f: &Fake) -> PathBuf {
    let dir = d.root.join("archive");
    std::fs::create_dir_all(&dir).unwrap();
    d.settings.archive = Some(settings::view::ArchiveSection { dir: dir.clone() });
    on_incus(f, Some((7, 7)));
    user_says(f, "mktemp -d", 0, "/var/tmp/industry-archive.up\n", "");
    user_says(f, "du -lsk", 0, "4\tx\n4\tx\n", "");
    let free = "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
                /dev/sda2 104857600 1 104857599 1% /\n";
    f.answer("df -Pk", &[out(0, free, "")]);
    f.port().guest(|_, run, _, files| {
        is_export(run).then(|| {
            let cycles = GuestPath::new("/var/tmp/industry-archive.up/cycles").unwrap();
            files.insert(cycles, Vec::new());
            ran(0, export_answer("5-1-1").as_bytes())
        })
    });
    user_says(
        f,
        "tehas/current/bin/tehas api --json",
        0,
        r#"{"api":1,"tehas":"v2.30.0","repo":"acme/a","features":["status"]}"#,
        "",
    );
    dir
}

#[tokio::test]
async fn an_upgrade_archives_after_the_drain_and_before_the_move() {
    let mut d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let dir = archived(&mut d, &f);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    let up = update_cmd("v2.31.0");
    in_order(
        &f.calls(),
        &[
            "port set note a Drain upgrade",
            "tehas@a drain --wait",
            "mktemp -d",
            "tehas export --json --after '0-1' '/var/tmp/industry-archive.up'",
            "port Pull(",
            "rm -rf -- /var/tmp/industry-archive.up",
            up.as_str(),
            "tehas@a limit clear",
        ],
    );
    assert_eq!(
        std::fs::read_to_string(provision::cursor_path(&dir, "a")).unwrap(),
        "5-1-1\n"
    );
    assert!(
        said.contains(&"archive before the upgrade".to_owned()),
        "{said:?}"
    );
}

/// The calls made before each read of the upgrade's clock.
async fn clock_reads(f: &Fake, d: &Dirs, no_drain: bool) -> (Result<(), Stop>, Vec<Vec<String>>) {
    let mut reads = Vec::new();
    let (r, _) = run_clocked(f, d, no_drain, None, || {
        reads.push(f.calls());
        NOW
    })
    .await;
    (r, reads)
}

#[tokio::test]
async fn the_clock_is_read_once_after_the_drain_and_before_the_archive() {
    let mut d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    archived(&mut d, &f);
    let (r, reads) = clock_reads(&f, &d, false).await;
    r.unwrap();
    assert_eq!(reads.len(), 1, "{reads:#?}");
    in_order(
        &reads[0],
        &["port set note a Drain upgrade", "tehas@a drain --wait"],
    );
    assert!(
        !reads[0].iter().any(|c| c.contains("mktemp -d")),
        "the archive had not started: {:#?}",
        reads[0]
    );
    assert!(f.calls().iter().any(|c| c.contains("mktemp -d")));
}

/// The time the clock gave is the analytics copy's: its name and the time its
/// fetch is kept at.
#[tokio::test]
async fn the_clock_s_time_names_the_analytics_copy_and_is_kept_as_its_fetch() {
    let mut d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let dir = archived(&mut d, &f);
    user_says(
        &f,
        "tehas/current/bin/tehas api --json",
        0,
        r#"{"api":1,"tehas":"v2.30.0","repo":"acme/a","features":["status","analytics"]}"#,
        "",
    );
    // The one run that writes the copy, known by where it writes.
    let wrote = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&wrote);
    f.port().guest(move |_, run, _, files| {
        let copy = "/var/tmp/industry-archive.up/analytics.db";
        let to = format!("analytics copy --to '{copy}'");
        run.cmd.args().join(" ").contains(&to).then(|| {
            seen.fetch_add(1, Ordering::SeqCst);
            let copy = GuestPath::new(copy).unwrap();
            files.insert(copy, b"SQLite format 3\0".to_vec());
            ran(0, br#"{"api":1,"schema":3,"from":1,"to":2,"runs":1}"#)
        })
    });
    let (r, reads) = clock_reads(&f, &d, false).await;
    r.unwrap();
    assert_eq!(wrote.load(Ordering::SeqCst), 1, "one run writes the copy");
    assert_eq!(reads.len(), 1, "{reads:#?}");
    let at = u64::try_from(NOW).unwrap();
    let copies: Vec<u64> = provision::copies(&dir, "a")
        .unwrap()
        .into_iter()
        .map(|(at, _)| at)
        .collect();
    assert_eq!(copies, [at], "the copy is named by the clock's time");
    let state = provision::read_state(&dir, "a").unwrap();
    assert_eq!(state.fetched, Some(at), "the fetch is kept at it");
}

#[tokio::test]
async fn the_clock_is_not_read_when_the_drain_fails() {
    let mut d = Dirs::release("v2.31.0");
    let f = Fake::default();
    f.answer("tehas@a api --json", &[api("v2.30.0")]);
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[out(78, "", "tehas: no instance")]);
    f.answer(
        "tehas@a status --json",
        &[versions("v2.30.0", "v2.30.0", Some(false))],
    );
    archived(&mut d, &f);
    let (r, reads) = clock_reads(&f, &d, false).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("exit 78"), "{e}");
    assert!(reads.is_empty(), "{reads:#?}");
}

#[tokio::test]
async fn the_clock_is_not_read_without_an_archive_job() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, reads) = clock_reads(&f, &d, false).await;
    r.unwrap();
    assert!(reads.is_empty(), "{reads:#?}");
}

#[tokio::test]
async fn a_failed_export_stops_the_upgrade_before_the_move_and_keeps_the_drain() {
    let mut d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    archived(&mut d, &f);
    user_says(&f, "tehas export --json", 1, "", "export: disk full");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.starts_with("the archive before the upgrade: "), "{e}");
    assert!(
        e.contains("disk full") && e.contains("stays drained"),
        "{e}"
    );
    let out = "take [archive] out of industry.toml, and put it back";
    assert!(e.contains(out), "{e}");
    assert!(e.contains("no factory of this host is archived"), "{e}");
    let calls = f.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.contains(&update_head()) || c.starts_with("port push")),
        "the factory is not touched after a failed archive: {calls:#?}"
    );
    assert!(!f.ran("tehas@a limit clear"));
    assert!(
        f.port()
            .never(|c| matches!(c, Call::ClearNote(_, Note::Drain)))
    );
}

#[tokio::test]
async fn a_fetch_of_the_analytics_that_fails_stops_the_upgrade() {
    let mut d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    archived(&mut d, &f);
    user_says(
        &f,
        "tehas/current/bin/tehas api --json",
        1,
        "",
        "tehas: not found",
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.starts_with("the archive before the upgrade: "), "{e}");
    assert!(!f.calls().iter().any(|c| c.contains(&update_head())));
}

#[tokio::test]
async fn an_archive_directory_that_is_not_there_stops_the_upgrade_before_anything() {
    let mut d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let dir = archived(&mut d, &f);
    std::fs::remove_dir(&dir).unwrap();
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("no archive directory"), "{e}");
    assert_eq!(f.calls(), Vec::<String>::new());
}

#[tokio::test]
async fn an_archive_another_run_holds_stops_the_upgrade_before_the_drain() {
    let mut d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let dir = archived(&mut d, &f);
    let _held = provision::archive_lock(&dir, "a").unwrap();
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("another archive holds"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
}

#[tokio::test]
async fn an_upgrade_without_a_drain_still_archives_before_the_move() {
    let mut d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    archived(&mut d, &f);
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    let up = update_cmd("v2.31.0");
    in_order(&calls, &["tehas export --json", up.as_str()]);
    assert!(
        !calls.iter().any(|c| c.contains("tehas@a drain")),
        "{calls:#?}"
    );
}

#[tokio::test]
async fn an_upgrade_without_an_archive_says_so_and_goes_on() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(
        said.iter().any(|l| l.contains("nothing is archived")),
        "{said:?}"
    );
    assert!(!f.calls().iter().any(|c| c.contains("tehas export")));
}

#[tokio::test]
async fn an_upgrade_at_its_tag_already_archives_nothing() {
    let mut d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.30.0");
    archived(&mut d, &f);
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(!f.calls().iter().any(|c| c.contains("tehas export")));
}

/// An upgrade that copies the history asks the host's Incus client before its
/// first write: an older one than 7.7, and one whose version does not read,
/// stops it with the factory as it was.
#[tokio::test]
async fn an_upgrade_that_archives_asks_for_incus_before_it_changes_anything() {
    for (version, stands, then) in [
        (Some((7, 6)), "Incus is 7.6; ", "Upgrade Incus, then"),
        (
            None,
            "the version of Incus could not be read; ",
            "Run incus --version and see what it says, then",
        ),
    ] {
        for (checkout, no_drain, tag) in [
            (false, false, Some("v2.31.0")),
            (false, false, None),
            (false, true, Some("v2.31.0")),
            (true, false, Some("v2.31.0")),
        ] {
            // Without a tag the file names the release to move to already.
            let file = if tag.is_some() { "v2.30.0" } else { "v2.31.0" };
            let mut d = if checkout {
                Dirs::new(file)
            } else {
                Dirs::release(file)
            };
            let f = upgradable("v2.30.0", "v2.31.0");
            let dir = archived(&mut d, &f);
            on_incus(&f, version);
            let (r, _) = run_at(&f, &d, no_drain, tag).await;
            let (code, e) = outcome(r);
            assert_eq!(code, 1, "{e}");
            let line = format!(
                "the archive before the upgrade: {stands}industry needs 7.7 or newer to copy a \
                 factory's history. {then} run this again"
            );
            assert!(e.starts_with(&line), "{e}");
            assert_eq!(d.factory(), factory_toml(file), "nothing is written");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
            let calls = f.calls();
            let update = update_head();
            for changes in ["drain", "set note", "port push", "port exec", &update] {
                assert!(
                    !calls.iter().any(|c| c.contains(changes)),
                    "{changes}: {calls:#?}"
                );
            }
            assert!(f.did(&Call::Version));
        }
    }
}

/// So does a history that takes no copy, with what stands there left as it is:
/// a `cycles` that is no folder, and a link at `cycles/cycles`.
#[tokio::test]
async fn an_upgrade_that_archives_asks_the_history_before_it_changes_anything() {
    let link = |at: &Path| std::os::unix::fs::symlink("elsewhere", at).unwrap();
    let file = |at: &Path| std::fs::write(at, "x").unwrap();
    type Laid<'a> = &'a dyn Fn(&Path);
    let cases: [(&str, Laid<'_>, &str); 3] = [
        ("cycles", &link, "a link"),
        ("cycles", &file, "a file"),
        ("cycles/cycles", &link, "a link"),
    ];
    for (at, lay, kind) in cases {
        for (checkout, no_drain, tag) in [
            (false, false, Some("v2.31.0")),
            (false, false, None),
            (false, true, Some("v2.31.0")),
            (true, false, Some("v2.31.0")),
        ] {
            // Without a tag the file names the release to move to already.
            let file = if tag.is_some() { "v2.30.0" } else { "v2.31.0" };
            let mut d = if checkout {
                Dirs::new(file)
            } else {
                Dirs::release(file)
            };
            let f = upgradable("v2.30.0", "v2.31.0");
            let dir = archived(&mut d, &f);
            let history = provision::history_dir(&dir, "a");
            let at = history.join(at);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            lay(&at);
            let (r, _) = run_at(&f, &d, no_drain, tag).await;
            let (code, e) = outcome(r);
            assert_eq!(code, 1, "{e}");
            let line = format!("the archive before the upgrade: {at:?} is {kind}, ");
            assert!(e.starts_with(&line), "{e}");
            assert!(!e.contains("drained"), "{e}");
            assert_eq!(d.factory(), factory_toml(file), "nothing is written");
            assert!(!history.join(provision::LOCK).exists());
            assert!(at.symlink_metadata().is_ok_and(|m| !m.is_dir()));
            let calls = f.calls();
            let update = update_head();
            for changes in ["drain", "set note", "port push", "port exec", &update] {
                assert!(
                    !calls.iter().any(|c| c.contains(changes)),
                    "{changes}: {calls:#?}"
                );
            }
        }
    }
}

/// An upgrade that copies no history never asks for the Incus it would need:
/// a factory without `[archive]`, and one at its tag already.
#[tokio::test]
async fn an_upgrade_that_archives_nothing_asks_nothing_of_the_copy() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    on_incus(&f, Some((7, 6)));
    run_upgrade(&f, &d).await.0.unwrap();
    assert!(f.calls().iter().any(|c| c.contains(&update_cmd("v2.31.0"))));
    assert!(!f.did(&Call::Version), "{:#?}", f.calls());

    let mut d = Dirs::release("v2.30.0");
    let f = upgradable("v2.30.0", "v2.30.0");
    archived(&mut d, &f);
    on_incus(&f, Some((7, 6)));
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(said.contains(&"already at v2.30.0".to_owned()), "{said:?}");
    assert!(!f.did(&Call::Version), "{:#?}", f.calls());
    // Under an upgrade's drain that one did not finish, so it copies.
    f.drain_note("upgrade");
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("Incus is 7.6; "), "{e}");
}

/// The first run of a factory never archived finds no history directory:
/// the lock makes it, at the history's mode.
#[test]
fn the_archive_lock_makes_the_history_directory() {
    let d = Dirs::release("v2.31.0");
    let dir = d.root.join("archive");
    std::fs::create_dir_all(&dir).unwrap();
    let _lock = provision::archive_lock(&dir, "a").unwrap();
    let history = provision::history_dir(&dir, "a");
    let mode = std::fs::metadata(&history).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, provision::HISTORY_DIR_MODE);
}

/// Run as root, `factory upgrade --tag` loads the settings again after the
/// bump as root loads them, from a copy of its own: a link in the checkout
/// is refused with its path before the machine is asked anything. The host
/// is in a folder of the test's, whose owner stands in for root.
#[tokio::test]
async fn upgrade_with_a_tag_loads_the_settings_again_as_root() {
    let d = Dirs::release("v2.30.0");
    let env = d.repo.join("factories/a/instance.env");
    let outside = d.root.join("elsewhere.env");
    std::fs::rename(&env, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &env).unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    match r {
        Err(Stop::Settings(e)) => assert!(
            e.contains("factories/a/instance.env is a symbolic link"),
            "{e}"
        ),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(
        !f.calls().iter().any(|c| c.contains("drain")),
        "{:#?}",
        f.calls()
    );
}

/// The bump of `--tag` goes through the settings' own edits, which follow
/// no link into the checkout: a link planted at the factory's
/// `factory.toml` stops the command with its path, its target is neither
/// read nor written, and the machine is asked nothing (#2357).
#[tokio::test]
async fn upgrade_with_a_tag_refuses_a_link_at_the_factory_file() {
    let d = Dirs::release("v2.30.0");
    let outside = d.root.join("outside.toml");
    std::fs::write(&outside, factory_toml("v9.9.9")).unwrap();
    let file = d.repo.join("factories/a/factory.toml");
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&outside, &file).unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    match r {
        Err(Stop::Settings(e)) => assert!(
            e.contains("factories/a/factory.toml is a symbolic link"),
            "{e}"
        ),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert_eq!(
        std::fs::read_to_string(&outside).unwrap(),
        factory_toml("v9.9.9"),
        "the file behind the link is not read into the bump, nor written"
    );
    assert!(
        !f.calls().iter().any(|c| c.contains("drain")),
        "{:#?}",
        f.calls()
    );
}

/// The same with a link at the factory's folder, a parent of the file the
/// bump writes: the command stops with its path and nothing below the
/// folder is touched (#2357).
#[tokio::test]
async fn upgrade_with_a_tag_refuses_a_link_at_the_factory_folder() {
    let d = Dirs::release("v2.30.0");
    let dir = d.repo.join("factories/a");
    let outside = d.root.join("elsewhere");
    std::fs::rename(&dir, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &dir).unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, _) = run_tag(&f, &d, "v2.31.0").await;
    match r {
        Err(Stop::Settings(e)) => assert!(e.contains("factories/a is a symbolic link"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert_eq!(
        std::fs::read_to_string(outside.join("factory.toml")).unwrap(),
        factory_toml("v2.30.0"),
        "nothing was written through the link"
    );
    assert!(
        !f.calls().iter().any(|c| c.contains("drain")),
        "{:#?}",
        f.calls()
    );
}

// --- The gateway's adapter upstream (#1773) -----------------------------------

/// Factory `a`, with its own models.json, beside industry's gateway with an
/// adapter listener named `gw.example.org` on 8481 and two pins, or, with
/// `name` None, a listener with no name.
fn beside_a_listener(d: &mut Dirs, name: Option<&str>) {
    d.settings.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: BTreeMap::from([("main".to_owned(), Vec::new())]),
        models: r#"{"providers":{"local":{"models":[{"id":"m"}]}}}"#.to_owned(),
        catalog: None,
        adapter_listen: Some("192.0.2.1:8481".parse().unwrap()),
        adapter_cert: Some("/etc/industry/adapter/cert.pem".into()),
        adapter_cert_key: Some("/etc/industry/adapter/key.pem".into()),
        adapter_name: name.map(str::to_owned),
        adapter_cert_next: None,
        adapter_server_spki: vec![[0x11; 32], [0x22; 32]],
    });
    // Its client certificate and key, for the push on the upstream path
    // (#2634), beside the repository.
    let files = crate::common::ClientFiles::at(&d.root.join("client"));
    files.give(d.settings.factories.get_mut("a").unwrap());
}

/// The gateway, the repository's `models.json` and the factory's client
/// lines on disk as `beside_a_listener` set them in memory: a `--tag`
/// upgrade loads the settings again after its bump, so a refusal that
/// is to come from the release or an App is met on the way, not by that
/// load of a half-written settings file.
fn on_disk_upstream(d: &mut Dirs) {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../settings/tests/fixtures/adapter-upstream");
    let cert = d.repo.join("adapter-cert.pem");
    std::fs::copy(fixtures.join("current.pem"), &cert).unwrap();
    let mut industry = std::fs::read_to_string(d.repo.join("industry.toml")).unwrap();
    industry.push_str(&format!(
        "\n[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480\"\n\
         adapter_listen = \"192.0.2.1:8481\"\nadapter_name = \"gw.example.org\"\n\
         adapter_cert = \"{}\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n",
        cert.display()
    ));
    std::fs::write(d.repo.join("industry.toml"), industry).unwrap();
    std::fs::write(
        d.repo.join("models.json"),
        r#"{"providers":{"local":{"baseUrl":"https://models.example/v1","apiKey":"unused","models":[{"id":"m"}]}}}"#,
    )
    .unwrap();
    let client = common::ClientFiles::at(&d.root.join("client"));
    let pin = client
        .pin
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let file = d.repo.join("factories/a/factory.toml");
    std::fs::write(
        &file,
        format!(
            "{}adapter_spki = [\"{pin}\"]\nadapter_client_cert = \"{}\"\n\
             adapter_client_key = \"{}\"\n",
            std::fs::read_to_string(&file).unwrap(),
            client.cert.display(),
            client.key.display()
        ),
    )
    .unwrap();
}

/// Every instance.env the upgrade pushed, in order.
fn pushed_envs(f: &Fake) -> Vec<String> {
    f.port()
        .pushed()
        .into_iter()
        .filter(|(_, to, _)| to.as_str().ends_with("/instance/instance.env"))
        .map(|(_, _, text)| String::from_utf8(text).unwrap())
        .collect()
}

/// With the word closed, as on a kit whose words lack it (the fixture: the
/// vendored kit's words with the word taken out), an upgrade beside a
/// named adapter listener pushes no upstream line before or after
/// `tehas update`, and gives setup the App key as it did.
#[tokio::test]
async fn with_the_upstream_word_closed_an_upgrade_keeps_the_app_key_path() {
    assert!(!closed_words().contains(&factory_api::ADAPTER_UPSTREAM));
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(closed_words());
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let envs = pushed_envs(&f);
    assert_eq!(envs.len(), 2, "before and after tehas update: {envs:#?}");
    for env in &envs {
        assert!(!env.contains("TEHAS_ADAPTER_UPSTREAM"), "{env}");
    }
    names_the_app_as_each_push_is_read(&envs, [ADAPTER_APP_ID, ADAPTER_APP_ID]);
    let calls = f.calls();
    assert!(
        calls.iter().any(|c| c.contains("/bin/tehas setup ")
            && c.ends_with("--app-key-file /home/tehas/.config/tehas/github-app.pem.setup")),
        "{calls:#?}"
    );
}

/// The kit word that opens the fifth line of the upstream's block, the
/// login the gateway's minted tokens act as. Industry holds no list of
/// it, so the laws below open and close it by its spelled out name.
const ADAPTER_UPSTREAM_LOGIN: &str = "adapter-upstream-login";

use crate::create::{closed_words, upstream_open};

/// The block the push writes beside [`beside_a_listener`], and the size's
/// line after it.
fn upstream_block() -> String {
    format!(
        "# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n\
         TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
         TEHAS_ADAPTER_UPSTREAM_SPKI=\"{} {}\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n\
         # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=3\n",
        "11".repeat(32),
        "22".repeat(32)
    )
}

/// The block the push writes when the login's word stands open too: the
/// five lines, the login of the App after the certificate's pair, and
/// the size's line after them.
fn login_block() -> String {
    format!(
        "# Set by industry: the gateway's adapter listener, its pins, the client certificate and the login its tokens act as.\n\
         TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
         TEHAS_ADAPTER_UPSTREAM_SPKI=\"{} {}\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n\
         TEHAS_BOT_LOGIN=\"acme-industry[bot]\"\n\
         # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=3\n",
        "11".repeat(32),
        "22".repeat(32)
    )
}

/// An upgrade from `from` to `to` with the word open beside a named
/// listener: the instance.env it pushed before and after `tehas update`,
/// and every call.
async fn upgrade_held(
    from: &str,
    to: &str,
    words: Option<Vec<&'static str>>,
) -> (Vec<String>, Vec<String>) {
    let mut d = Dirs::release(to);
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable(from, to);
    *f.words.lock().unwrap() = words;
    publish(&f, to);
    // The laws of the road below stand on the machine being on its road:
    // its instance.env carries the four lines industry pushed last. No
    // upgrade carries a factory that ran plain over to the gateway any
    // more (tehas-app/tehas-industry#2907), so every upgrade this helper
    // runs starts there, whatever tag the machine runs.
    runs_on(&f, &upstream_block());
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let up = update_cmd(to);
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "instance/instance.env",
            up.as_str(),
            "instance/instance.env",
            "/bin/tehas setup ",
        ],
    );
    let envs = pushed_envs(&f);
    names_the_app_as_each_push_is_read(&envs, app_names(from, to));
    (envs, calls)
}

/// The name each tehas reads the app by, as the tags of these laws go:
/// the 2.0 tags the 2.1 name, the made-up 2.30 and 2.31 tags tehas 2.2's.
fn app_name(tag: &str) -> &'static str {
    match tag {
        "v2.0.0" | "v2.0.0-rc.1" => OLD_APP_ID,
        "v2.30.0" | "v2.31.0" => ADAPTER_APP_ID,
        other => panic!("no name is written down here for {other}"),
    }
}

/// The names of the two pushes of an upgrade from `from` to `to`: the copy
/// before `tehas update` takes tehas 2.2's name only when both tags read
/// it, the install's copy the name `to` reads (tehas-app/tehas-industry#3181).
fn app_names(from: &str, to: &str) -> [&'static str; 2] {
    let both = app_name(from) == ADAPTER_APP_ID && app_name(to) == ADAPTER_APP_ID;
    let before = if both { ADAPTER_APP_ID } else { OLD_APP_ID };
    [before, app_name(to)]
}

/// The app's name tehas 2.2 reads, and the one 2.1 reads alone.
const ADAPTER_APP_ID: &str = "TEHAS_ADAPTER_APP_ID";
const OLD_APP_ID: &str = "TEHAS_GITHUB_APP_ID";

async fn upgrade_open(from: &str, to: &str) -> (Vec<String>, Vec<String>) {
    upgrade_held(from, to, Some(upstream_open())).await
}

/// A line for plugins, or a plugin that is on, stops the upgrade of a factory
/// before 2.1 before the drain, where it runs such a release and where it
/// would (#3372). The release is named first: nobody is told to write a line
/// that the release then refuses.
#[tokio::test]
async fn an_upgrade_from_or_to_a_release_before_plugins_is_refused_before_the_drain() {
    let opened = |from: &str, to: &str, fleet: bool| {
        let f = upgradable(from, to);
        let mut words = closed_words();
        if fleet {
            words.push(factory_api::PLUGIN_FLEET);
        }
        *f.words.lock().unwrap() = Some(words);
        publish(&f, to);
        f
    };
    let own = |d: &Dirs, lines: &str| {
        let file = d.settings.factories["a"].dir.join("instance.env");
        let env = std::fs::read_to_string(&file).unwrap();
        std::fs::write(file, format!("{env}{lines}\n")).unwrap();
    };
    let refuses = |f: &Fake, release: &str, says: &str, (code, e): (u8, String)| {
        assert_eq!(code, 78, "{e}");
        assert!(
            e.contains(&format!("a: tehas {release} runs no plugins")),
            "{e}"
        );
        assert!(e.contains(says), "{says}: {e}");
        assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
        assert!(pushed_envs(f).is_empty());
    };

    // Its own lines, on a kit with the word and without.
    let access = "TEHAS_PLUGIN=off\nTEHAS_PLUGIN_ACCESS=read";
    for (from, to, lines, refused) in [
        (
            "v2.0.1",
            "v2.31.0",
            "TEHAS_PLUGIN=on",
            Some(("v2.0.1", ": TEHAS_PLUGIN. ")),
        ),
        (
            "v2.0.1",
            "v2.31.0",
            access,
            Some(("v2.0.1", ": TEHAS_PLUGIN_ACCESS. ")),
        ),
        (
            "v2.0.0",
            "v2.0.1",
            "TEHAS_PLUGIN=on",
            Some(("v2.0.0", ": TEHAS_PLUGIN. ")),
        ),
        (
            "v2.1.0",
            "v2.0.1",
            "TEHAS_PLUGINS=x=y",
            Some(("v2.0.1", ": TEHAS_PLUGINS. ")),
        ),
        (
            "v2.1.0-beta.4",
            "v2.31.0",
            "TEHAS_PLUGIN=on",
            Some(("v2.1.0-beta.4", ": TEHAS_PLUGIN. ")),
        ),
        ("v2.1.0-beta.5", "v2.31.0", "TEHAS_PLUGIN=on", None),
        (
            "v2.0.1",
            "v2.31.0",
            "TEHAS_PLUGIN=off\nTEHAS_PLUGIN_ACCESS=",
            None,
        ),
        ("v2.0.1", "v2.31.0", "TEHAS_PLUGIN=0", None),
        ("v2.0.1", "v2.31.0", "# TEHAS_PLUGIN=on", None),
    ] {
        for fleet in [true, false] {
            let d = Dirs::release(to);
            own(&d, lines);
            let f = opened(from, to, fleet);
            let got = run_upgrade(&f, &d).await.0;
            match refused {
                Some((release, says)) => refuses(&f, release, says, outcome(got)),
                None => assert!(f.ran("tehas@a drain"), "{from} to {to}, {lines}: {got:?}"),
            }
        }
    }

    // A plugin that is on, with none of its lines there yet: only a kit that
    // writes them is refused.
    for fleet in [true, false] {
        let mut d = Dirs::release("v2.31.0");
        let mut listed = common::loaded_with(&entry("acme-web")).plugins;
        listed[0].factories = vec!["a".to_owned()];
        d.settings.plugins = listed;
        let f = opened("v2.0.1", "v2.31.0", fleet);
        let got = run_upgrade(&f, &d).await.0;
        if fleet {
            refuses(&f, "v2.0.1", "industry.toml: notes. ", outcome(got));
        } else {
            assert!(f.ran("tehas@a drain"), "{got:?}");
        }
    }

    // From a checkout the release it runs reads nothing of the push.
    let d = Dirs::new("v2.31.0");
    own(&d, "TEHAS_PLUGIN=on");
    let f = opened("v2.0.1", "v2.31.0", true);
    let got = run_upgrade(&f, &d).await.0;
    assert!(f.ran("tehas@a drain"), "{got:?}");

    // With `--tag` too, and the tag is not written.
    let d = Dirs::release("v2.0.1");
    own(&d, "TEHAS_PLUGIN=on");
    let f = opened("v2.0.1", "v2.31.0", true);
    let got = run_tag(&f, &d, "v2.31.0").await.0;
    refuses(&f, "v2.0.1", ": TEHAS_PLUGIN. ", outcome(got));
    assert_eq!(d.factory(), factory_toml("v2.0.1"));

    // A plugin that is turned on while the command runs is asked the same,
    // when the tag is written.
    let d = Dirs::release("v2.0.1");
    let file = d.repo.join("industry.toml");
    let was = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, was + &entry("a")).unwrap();
    let f = opened("v2.0.1", "v2.31.0", true);
    let got = run_tag(&f, &d, "v2.31.0").await.0;
    refuses(&f, "v2.0.1", "industry.toml: notes. ", outcome(got));
    assert_eq!(d.factory(), factory_toml("v2.31.0"));

    // One that a failed upgrade left drained is told how to take that back.
    let d = Dirs::release("v2.31.0");
    own(&d, "TEHAS_PLUGIN=on");
    let f = opened("v2.0.1", "v2.31.0", true);
    f.drain_note("upgrade");
    let (_, e) = outcome(run_upgrade(&f, &d).await.0);
    assert!(e.contains("sudo industry factory undrain a"), "{e}");
}

/// A word that the release a factory runs, or the one it goes to, does not
/// take stops the upgrade before the drain (#3382).
#[tokio::test]
async fn an_upgrade_at_a_release_that_does_not_take_a_grant_is_refused_before_the_drain() {
    for (on, from, to, refused) in [
        ("a", "v2.2.1", "v2.31.0", Some("v2.2.1")),
        ("a", "v2.3.0", "v2.2.1", Some("v2.2.1")),
        ("a", "v2.3.0", "v2.31.0", None),
        // One that is given none goes on as before, however old it is.
        ("other", "v2.0.0-rc.1", "v2.0.1", None),
        ("other", "v2.0.1", "v2.2.1", None),
    ] {
        let mut d = Dirs::release(to);
        let mut listed = common::loaded_with(&entry("acme-web")).plugins;
        listed[0].factories = vec![on.to_owned()];
        listed[0].grants = Some("skill:greet2".to_owned());
        d.settings.plugins = listed;
        let f = upgradable(from, to);
        let mut words = closed_words();
        words.push(factory_api::PLUGIN_FLEET);
        *f.words.lock().unwrap() = Some(words);
        publish(&f, to);
        let file = d.settings.factories["a"].dir.join("instance.env");
        let env = std::fs::read_to_string(&file).unwrap();
        if on == "a" {
            std::fs::write(file, format!("{env}TEHAS_PLUGIN=on\n")).unwrap();
        }
        let got = run_upgrade(&f, &d).await.0;
        let Some(release) = refused else {
            assert!(f.ran("tehas@a drain"), "{from} to {to}: {got:?}");
            continue;
        };
        let (code, e) = outcome(got);
        assert_eq!(code, 78, "{e}");
        assert!(
            e.contains(&format!("a: tehas {release} does not take these grants"))
                && e.contains("skill:greet2 (from tehas 2.3.0-alpha.3 on)"),
            "{e}"
        );
        assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
        assert!(pushed_envs(&f).is_empty());
    }
}

/// A `[[plugin]]` entry in `industry.toml`, on for factory `on`.
fn entry(on: &str) -> String {
    format!(
        "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/notes\"\ncommit = \"{}\"\nceiling = \"\"\ngrants = \"\"\nfactories = [\"{on}\"]\n",
        "1".repeat(40)
    )
}

/// A cap that industry doesn't hand on stops the upgrade before the drain,
/// and not in the factory's own install after it (#3380).
#[tokio::test]
async fn a_cap_of_the_factorys_own_is_refused_before_the_drain() {
    for (to, line, refused) in [
        ("v2.3.0-alpha.3", "TEHAS_PLUGIN_COMPONENT_MAX=1048576", true),
        ("v2.31.0", "TEHAS_PLUGIN_COMPONENT_MAX='1048576'", true),
        ("v2.31.0", "TEHAS_PLUGIN_COMPONENT_MAX=33554432", false),
        ("v2.31.0", "TEHAS_PLUGIN_COMPONENT_MAX=", false),
        ("v2.31.0", "# no cap", false),
        ("v2.2.1", "TEHAS_PLUGIN_COMPONENT_MAX=1048576", false),
    ] {
        let d = Dirs::release(to);
        let file = d.settings.factories["a"].dir.join("instance.env");
        let env = std::fs::read_to_string(&file).unwrap();
        std::fs::write(file, format!("{env}{line}\n")).unwrap();
        let f = upgradable("v2.2.0", to);
        publish(&f, to);
        let got = run_upgrade(&f, &d).await.0;
        if refused {
            let (code, e) = outcome(got);
            assert_eq!(code, 78, "{e}");
            for says in [
                "sets TEHAS_PLUGIN_COMPONENT_MAX to another number than 33554432",
                &format!("tehas {to} installs nothing"),
                "`--component-max 33554432`",
            ] {
                assert!(e.contains(says), "{says}: {e}");
            }
            assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
            assert!(pushed_envs(&f).is_empty());
        } else {
            assert!(f.ran("tehas@a drain"), "{to} {line}: {got:?}");
        }
    }

    // With `--tag` the tag is not written. Without a drain nothing is pushed
    // or installed, so nobody is stopped.
    for no_drain in [false, true] {
        let d = Dirs::release("v2.2.0");
        let file = d.settings.factories["a"].dir.join("instance.env");
        let env = std::fs::read_to_string(&file).unwrap();
        std::fs::write(file, format!("{env}TEHAS_PLUGIN_COMPONENT_MAX=1048576\n")).unwrap();
        let f = upgradable("v2.2.0", "v2.31.0");
        publish(&f, "v2.31.0");
        let got = run_at(&f, &d, no_drain, Some("v2.31.0")).await.0;
        if no_drain {
            assert!(!format!("{got:?}").contains("COMPONENT_MAX"), "{got:?}");
            assert_eq!(d.factory(), factory_toml("v2.31.0"), "{got:?}");
        } else {
            assert_eq!(outcome(got).0, 78);
            assert_eq!(d.factory(), factory_toml("v2.2.0"));
        }
    }
}

/// A plugin's version is held to its commit before the drain. A host that
/// is down stops an upgrade before the drain, or not at all: nothing is asked
/// after it, whatever the repository would say then (#3232).
#[tokio::test]
async fn an_upgrade_holds_a_plugins_version_before_the_drain() {
    let commit = "1".repeat(40);
    let mut d = Dirs::release("v2.31.0");
    let entry = |on: &str| {
        format!(
            "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/notes\"\nversion = \"1.2.0\"\ncommit = \"{commit}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"{on}\"]\n"
        )
    };
    let mut listed = common::loaded_with(&entry("acme-web")).plugins;
    listed[0].factories = vec!["a".to_owned()];
    d.settings.plugins = listed;
    d.runs_plugins();
    let open = || {
        let f = upgradable("v2.30.0", "v2.31.0");
        let mut words = closed_words();
        words.push(factory_api::PLUGIN_FLEET);
        *f.words.lock().unwrap() = Some(words);
        publish(&f, "v2.31.0");
        f
    };
    let at = |c: &str| out(0, &format!("{c}\tHEAD\n{c}\trefs/tags/v1.2.0\n"), "");
    let down = || out(128, "", "could not resolve host");

    let f = open();
    f.answer("sh -c ulimit ", &[at(&"2".repeat(40))]);
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("plugin notes: its version 1.2.0 is at"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
    assert!(pushed_envs(&f).is_empty());

    let f = open();
    f.answer("sh -c ulimit ", &[down()]);
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("never confirmed to this host"), "{e}");
    assert!(!e.contains("undrain"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());

    // The same on a factory an upgrade that failed left drained: the
    // refusal has both ways out, as commands to run.
    let f = open();
    f.answer("sh -c ulimit ", &[down()]);
    f.drain_note("upgrade");
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!(code, 78, "{e}");
    let repo = d.repo.display();
    for way in [
        format!("`sudo industry settings check --repo {repo}`"),
        format!(
            "if the factory is right as it is, `sudo industry factory undrain a --repo {repo}`"
        ),
    ] {
        assert!(e.contains(&way), "{way}: {e}");
    }

    // The repository's tag moves right after its one answer.
    let f = open();
    f.answer("sh -c ulimit ", &[at(&commit), at(&"2".repeat(40))]);
    plugin_stands(
        &f,
        vec![
            (commit.clone(), "unbuilt", None),
            (commit.clone(), "unbuilt", None),
            (commit.clone(), "ready", None),
        ],
    );
    run_upgrade(&f, &d).await.0.unwrap();
    let asked = f
        .calls()
        .iter()
        .filter(|c| c.starts_with("sh -c ulimit "))
        .count();
    assert_eq!(asked, 1);
    let envs = pushed_envs(&f);
    // It ran none before, and gets it once it is at its tag.
    let named: Vec<bool> = envs
        .iter()
        .map(|env| env.contains("TEHAS_PLUGIN_GRANTS_NOTES="))
        .collect();
    assert_eq!(named, [false, false, true]);

    // The settings read again after the bump list no plugin any more, which
    // is nothing to refuse.
    let f = open();
    f.answer("sh -c ulimit ", &[at(&commit)]);
    plugin_stands(&f, vec![(commit.clone(), "unbuilt", None)]);
    run_tag(&f, &d, "v2.31.0").await.0.unwrap();
    assert!(f.ran("tehas@a drain"), "{:#?}", f.calls());

    // They list one that was not there before: it is held as well, before
    // the drain, and the bump is said to be uncommitted.
    d.settings.plugins = Vec::new();
    let file = d.repo.join("industry.toml");
    let was = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, was + &entry("a")).unwrap();
    let of_a = d.repo.join("factories/a/factory.toml");
    std::fs::write(of_a, factory_toml("v2.30.0")).unwrap();
    let f = open();
    f.answer("sh -c ulimit ", &[at(&"2".repeat(40))]);
    let (done, said) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(done);
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("plugin notes: its version 1.2.0 is at"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
    assert!(
        said.iter().any(|l| l.contains("is not committed")),
        "{said:#?}"
    );
}

/// The factory of `f` answers `tehas plugin --json` with its plugin notes at
/// each of `rows` in turn, the last again and again: the commit, the state
/// and the refusal.
fn plugin_stands(f: &Fake, rows: Vec<(String, &'static str, Option<&'static str>)>) {
    let at = AtomicUsize::new(0);
    plugin_rows(f, move |_| {
        rows[at.fetch_add(1, Ordering::Relaxed).min(rows.len() - 1)].clone()
    });
}

/// The same, with the row that `row` makes of the machine's `instance.env`.
fn plugin_rows(
    f: &Fake,
    row: impl Fn(&str) -> (String, &'static str, Option<&'static str>) + Send + 'static,
) {
    let env = GuestPath::new(INSTANCE_ENV).unwrap();
    f.port().guest(move |_, run, _, files| {
        let asked = factory_api::plugin_args().join(" ");
        if !run.cmd.args().last()?.ends_with(&asked) {
            return None;
        }
        let env = files.get(&env).map_or(&[][..], Vec::as_slice);
        let (commit, state, refusal) = row(&String::from_utf8_lossy(env));
        let said = serde_json::json!({"api": 1, "plugins": [{
            "name": "notes", "kind": "plugin", "url": "https://example.org/acme/notes",
            "commit": commit, "grants": ["view"], "state": state, "refusal": refusal,
        }]});
        Some(ran(0, said.to_string().as_bytes()))
    });
}

/// A release that will not run a plugin, as one a factory moves back to and
/// the plugin is too new for, is moved to all the same: the factory is
/// undrained, and the command ends badly with the factory's reason (#3309).
#[tokio::test]
async fn a_plugin_the_new_release_refuses_does_not_stop_the_move() {
    let commit = "1".repeat(40);
    let mut d = Dirs::release("v2.30.0");
    let entry = format!(
        "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/acme/notes\"\ncommit = \"{commit}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n"
    );
    let mut listed = common::loaded_with(&entry).plugins;
    listed[0].factories = vec!["a".to_owned()];
    d.settings.plugins = listed;
    d.runs_plugins();
    let f = upgradable("v2.31.0", "v2.30.0");
    let mut words = closed_words();
    words.push(factory_api::PLUGIN_FLEET);
    *f.words.lock().unwrap() = Some(words);
    publish(&f, "v2.30.0");
    plugin_stands(
        &f,
        vec![
            (commit.clone(), "ready", None),
            (commit.clone(), "off", None),
            (
                commit,
                "refused",
                Some("it requires tehas 2.31, and this tehas is 2.30"),
            ),
        ],
    );
    let (done, said) = run_upgrade(&f, &d).await;
    let (_, e) = outcome(done);
    assert!(
        e.contains("plugin notes on a: not in force: the factory said \"it requires tehas 2.31"),
        "{e}"
    );
    assert!(said.iter().any(|l| l == "at v2.30.0"), "{said:#?}");
    assert!(!e.contains("drained"), "{e}");
    let envs = pushed_envs(&f);
    let off: Vec<bool> = envs
        .iter()
        .map(|env| env.contains("TEHAS_PLUGINS_OFF=\"notes\""))
        .collect();
    assert_eq!(off, [true, true, false], "{envs:#?}");
}

/// An upgrade that is cut in the middle leaves the plugins switched off, and
/// says so, as does the undrain after it. What ran stands on the factory, so
/// the next run switches it on: the same upgrade again, or the move back
/// (#3309).
#[tokio::test]
async fn after_a_cut_the_next_run_or_the_way_back_switches_the_plugins_on() {
    const WAIT: &str = "the plugins of a may be switched off";
    let commit = "1".repeat(40);
    let entry = format!(
        "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/acme/notes\"\ncommit = \"{commit}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n"
    );
    let mut listed = common::loaded_with(&entry).plugins;
    listed[0].factories = vec!["a".to_owned()];
    let at = |from: &str, to: &str, rows: &[&'static str]| {
        let f = upgradable(from, to);
        let mut words = closed_words();
        words.push(factory_api::PLUGIN_FLEET);
        *f.words.lock().unwrap() = Some(words);
        publish(&f, to);
        plugin_stands(
            &f,
            rows.iter().map(|s| (commit.clone(), *s, None)).collect(),
        );
        let mut d = Dirs::release(to);
        d.settings.plugins = listed.clone();
        d.runs_plugins();
        (f, d)
    };
    let is_off = |env: &String| {
        assert!(env.contains(&format!("notes@{commit}")), "{env}");
        env.contains("TEHAS_PLUGINS_OFF=\"notes\"")
    };

    let (f, d) = at("v2.30.0", "v2.31.0", &["ready"]);
    user_exits(&f, &["bash", "-c", &update_script("v2.31.0")], &[1]);
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains(WAIT), "{e}");
    assert_eq!(
        pushed_envs(&f).iter().map(is_off).collect::<Vec<_>>(),
        [true]
    );

    // Its mark is on the drain, and this factory's undrain starts nothing.
    let mut said = Vec::new();
    f.answer("tehas@a limit --json", &[a_drain(), no_limit()]);
    undrain_asked(&f, &f, "a", None, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert!(said.iter().any(|l| l.contains(WAIT)), "{said:#?}");

    for (from, to) in [("v2.31.0", "v2.31.0"), ("v2.31.0", "v2.30.0")] {
        let (f, d) = at(from, to, &["off", "off", "ready"]);
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.drain_note("upgrade");
        run_upgrade(&f, &d).await.0.unwrap();
        let off: Vec<bool> = pushed_envs(&f).iter().map(is_off).collect();
        assert_eq!(off, [true, true, false], "{to}");
    }

    // Undrained by a person, the factory has its tag and no mark: that its
    // plugins are off is what says that the upgrade did not finish.
    let (f, d) = at("v2.31.0", "v2.31.0", &["off", "off", "off", "ready"]);
    run_upgrade(&f, &d).await.0.unwrap();
    assert_eq!(pushed_envs(&f).iter().map(is_off).next_back(), Some(false));
    // They say it too where the record has the install of that tag as done.
    let (f, d) = at("v2.31.0", "v2.31.0", &["off", "off", "off", "ready"]);
    f.install_note("done v2.31.0");
    run_upgrade(&f, &d).await.0.unwrap();
    assert_eq!(pushed_envs(&f).iter().map(is_off).next_back(), Some(false));
    let (f, d) = at("v2.31.0", "v2.31.0", &["ready"]);
    run_upgrade(&f, &d).await.0.unwrap();
    assert!(pushed_envs(&f).is_empty());
}

/// What the exits of `tehas plugin --json` say of a factory: 78 is one that
/// was never set up only where its machine has no settings, and one whose
/// settings are broken elsewhere; 64 is a release without the command only
/// where its `tehas api` does not name it.
#[tokio::test]
async fn an_exit_that_may_hide_plugins_moves_no_factory() {
    let entry = format!(
        "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/acme/notes\"\ncommit = \"{}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n",
        "1".repeat(40)
    );
    let mut on = common::loaded_with(&entry).plugins;
    on[0].factories = vec!["a".to_owned()];
    let mut elsewhere = on.clone();
    elsewhere[0].factories = vec!["b".to_owned()];
    for (exit, there, listed, plugins, moves) in [
        (78, true, true, &on, false),
        (78, false, true, &on, true),
        (64, true, true, &on, false),
        (64, true, false, &on, true),
        (0, true, true, &on, true),
        // One that fails says nothing of what it runs.
        (1, true, true, &on, false),
        // With none on for it there is none to lose.
        (78, true, true, &elsewhere, true),
        (1, true, true, &elsewhere, true),
    ] {
        let f = upgradable("v2.30.0", "v2.31.0");
        let mut words = closed_words();
        words.push(factory_api::PLUGIN_FLEET);
        *f.words.lock().unwrap() = Some(words);
        publish(&f, "v2.31.0");
        f.port().guest(move |_, run, _, _| {
            let args = run.cmd.args();
            let line = args.last()?;
            if line.ends_with(&factory_api::plugin_args().join(" ")) {
                // One that runs none lists its adapter all the same.
                let row =
                    br#"{"api":1,"plugins":[{"name":"github","kind":"adapter","state":"ready"}]}"#;
                return Some(if exit == 0 {
                    ran(0, row)
                } else {
                    ran(exit, b"")
                });
            }
            if run.cmd.program() == "test" && line.ends_with("/instance.env") {
                return Some(ran(i32::from(!there), b""));
            }
            if line.ends_with(&factory_api::factory::api_args().join(" ")) {
                let sample = include_str!("../../../../vendor/tehas/api/api.sample.json");
                let mut api: serde_json::Value = serde_json::from_str(sample).unwrap();
                api["project"]["recorded"] = true.into();
                let words = api["features"].as_array_mut().unwrap();
                words.retain(|w| listed || w != "plugins");
                return Some(ran(0, api.to_string().as_bytes()));
            }
            None
        });
        let mut d = Dirs::release("v2.31.0");
        d.settings.plugins.clone_from(plugins);
        d.runs_plugins();
        let done = run_upgrade(&f, &d).await.0;
        if moves {
            // The answer stays what it was, so the end says that the plugin
            // is not in force; the factory was moved all the same.
            assert!(
                !pushed_envs(&f).is_empty(),
                "{exit} {there} {listed}: {done:?}"
            );
            assert!(plugins == &on || done.is_ok(), "{done:?}");
            continue;
        }
        let (code, e) = outcome(done);
        assert_eq!(code, 1, "{exit}: {e}");
        assert!(e.contains("ask the factory which plugins it runs"), "{e}");
        assert_eq!(e.contains("Put that file right"), exit == 78, "{e}");
        assert!(pushed_envs(&f).is_empty());
    }
}

/// A factory whose own settings do not let it run plugins is refused before
/// its drain, with what is missing: it would say of each plugin that it is
/// off, whatever is pushed, or could refuse every command.
#[tokio::test]
async fn a_factory_without_its_own_switch_is_not_moved() {
    let entry = format!(
        "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/acme/notes\"\ncommit = \"{}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n",
        "1".repeat(40)
    );
    let mut listed = common::loaded_with(&entry).plugins;
    listed[0].factories = vec!["a".to_owned()];
    let (domain, access) = ("TEHAS_DOMAIN=a.example.org\n", "TEHAS_PLUGIN_ACCESS=read\n");
    for (line, grants, lacks) in [
        (format!("{domain}{access}"), "view", Some("TEHAS_PLUGIN=on")),
        (
            format!("TEHAS_PLUGIN=off\n{domain}{access}"),
            "view",
            Some("TEHAS_PLUGIN=on"),
        ),
        (
            "TEHAS_PLUGIN=on\n".to_owned(),
            "view",
            Some("sets TEHAS_DOMAIN=<its name> and TEHAS_PLUGIN_ACCESS=<"),
        ),
        (
            format!("TEHAS_PLUGIN=on\n{domain}"),
            "view",
            Some("sets TEHAS_PLUGIN_ACCESS=<"),
        ),
        // An empty one is none, as the factory's own load has it.
        (
            format!("TEHAS_PLUGIN=on\nTEHAS_DOMAIN=\"\"\n{access}"),
            "view",
            Some("sets TEHAS_DOMAIN=<its name>"),
        ),
        (
            format!("TEHAS_PLUGIN=on\n{domain}TEHAS_PLUGIN_ACCESS=\n"),
            "view",
            Some("sets TEHAS_PLUGIN_ACCESS=<"),
        ),
        (format!("TEHAS_PLUGIN=1\n{domain}{access}"), "view", None),
        // Nothing of it is served, so it needs neither.
        ("TEHAS_PLUGIN=on\n".to_owned(), "menu product", None),
    ] {
        let f = upgradable("v2.30.0", "v2.31.0");
        let mut words = closed_words();
        words.push(factory_api::PLUGIN_FLEET);
        *f.words.lock().unwrap() = Some(words);
        publish(&f, "v2.31.0");
        plugin_stands(&f, vec![("1".repeat(40), "ready", None)]);
        let mut d = Dirs::release("v2.31.0");
        let file = d.repo.join("factories/a/instance.env");
        let env = std::fs::read_to_string(&file).unwrap();
        let env = format!("{env}{line}");
        d.settings.factories.get_mut("a").unwrap().domain =
            settings::env_value(&env, "TEHAS_DOMAIN").filter(|v| !v.is_empty());
        std::fs::write(&file, env).unwrap();
        // The plugin list alone, with the switch as `line` has it.
        d.settings.plugins.clone_from(&listed);
        d.settings.plugins[0].ceiling = grants.to_owned();
        d.settings.plugins[0].grants = Some(grants.to_owned());
        let done = run_upgrade(&f, &d).await.0;
        let Some(lacks) = lacks else {
            done.unwrap();
            continue;
        };
        let (code, e) = outcome(done);
        assert_eq!(code, 78, "{e}");
        assert!(
            e.contains(lacks) && e.contains(&file.display().to_string()),
            "{e}"
        );
        // What the file has is not repeated.
        assert!(!e.contains("a.example.org"), "{e}");
        assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
        assert!(pushed_envs(&f).is_empty());
    }
}

/// An upgrade moves a factory with the plugin it runs, and puts the version
/// the settings name in once the factory is at its tag, by the factory's own
/// update: the lines are there before it runs (#3309, #3315).
#[tokio::test]
async fn an_upgrade_moves_with_the_plugin_that_runs_and_then_puts_in_the_new_one() {
    let (old, new) = ("1".repeat(40), "2".repeat(40));
    let mut d = Dirs::release("v2.31.0");
    let entry = format!(
        "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/acme/notes\"\ncommit = \"{new}\"\nceiling = \"view menu\"\ngrants = \"view menu\"\nfactories = [\"acme-web\"]\n"
    );
    let mut listed = common::loaded_with(&entry).plugins;
    listed[0].factories = vec!["a".to_owned()];
    d.settings.plugins = listed;
    d.runs_plugins();
    let f = upgradable("v2.30.0", "v2.31.0");
    let mut words = closed_words();
    words.push(factory_api::PLUGIN_FLEET);
    *f.words.lock().unwrap() = Some(words);
    publish(&f, "v2.31.0");
    plugin_stands(
        &f,
        vec![
            (old.clone(), "ready", None),
            (old.clone(), "off", None),
            (new.clone(), "ready", None),
        ],
    );
    run_upgrade(&f, &d).await.0.unwrap();
    let envs = pushed_envs(&f);
    let [before, during, after] = &envs[..] else {
        panic!("{envs:#?}");
    };
    for env in [before, during] {
        assert!(env.contains(&format!("notes@{old}")), "{env}");
        assert!(env.contains(&format!("NOTES=\"{old} view\"")), "{env}");
        assert!(!env.contains(&new), "{env}");
        assert!(env.contains("TEHAS_PLUGINS_OFF=\"notes\""), "{env}");
    }
    assert!(!after.contains("TEHAS_PLUGINS_OFF"), "{after}");
    assert!(after.contains(&format!("notes@{new}")), "{after}");
    assert!(!after.contains(&old), "{after}");
    // Two updates to the tag: the move, and the one after the last write.
    let calls = f.calls();
    let at = |what: &str| calls.iter().rposition(|c| c.contains(what)).unwrap();
    let update = factory_api::factory::update_args("v2.31.0").join(" ");
    let updates = calls.iter().filter(|c| c.contains(&update)).count();
    assert_eq!(updates, 2, "{calls:#?}");
    assert!(at("/instance/instance.env") < at(&update));
}

/// The line that ran `tehas setup`.
fn setup_of(calls: &[String]) -> &str {
    calls
        .iter()
        .find(|c| c.contains("/bin/tehas setup "))
        .unwrap()
}

/// With the word open, from a release before the vendored kit's to one at
/// or past it: the push before `tehas update` carries no upstream line,
/// since the release the factory runs before the move would stop on it
/// (tehas-factory's operator spec, revision 14). The push after the update
/// carries the pair, and setup is given no App key.
#[tokio::test]
async fn from_a_release_before_the_kit_only_the_push_after_the_update_carries_the_pair() {
    let (envs, calls) = upgrade_open("v2.0.0", "v2.31.0").await;
    assert!(!envs[0].contains("TEHAS_ADAPTER_UPSTREAM"), "{}", envs[0]);
    assert!(envs[1].ends_with(&upstream_block()), "{}", envs[1]);
    assert!(!setup_of(&calls).contains("--app-"), "{calls:#?}");
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("github-app.pem.setup") && !c.ends_with(&common::key_removal())),
        "{calls:#?}"
    );
}

/// With the word open, from a release at or past the vendored kit's: the
/// release the factory runs takes the pair already, so the push before
/// `tehas update` keeps it, and the update runs with the upstream it had.
#[tokio::test]
async fn from_a_release_that_takes_the_upstream_both_pushes_carry_the_pair() {
    let (envs, calls) = upgrade_open("v2.30.0", "v2.31.0").await;
    for env in &envs {
        assert!(env.ends_with(&upstream_block()), "{env}");
    }
    assert!(!setup_of(&calls).contains("--app-"), "{calls:#?}");
}

/// Without the login's word the block is the four lines, byte for byte,
/// on both pushes, and no line names the login: the word of the line is
/// the kit's to give, and this fixture holds it closed, the kit's words
/// with the word taken out.
#[tokio::test]
async fn without_the_login_word_both_pushes_carry_the_four_lines() {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let envs = pushed_envs(&f);
    assert_eq!(envs.len(), 2, "before and after tehas update: {envs:#?}");
    for env in &envs {
        assert!(env.ends_with(&upstream_block()), "{env}");
        assert!(!env.contains("TEHAS_BOT_LOGIN"), "{env}");
    }
}

/// With the word open, to a release before the vendored kit's (a rollback),
/// the pair taken out of the settings: neither push writes the pair, and
/// setup is given the App key again.
#[tokio::test]
async fn to_a_release_before_the_kit_no_push_writes_the_pair() {
    let block = upstream_block();
    let u =
        upgraded_with_the_pair_taken_out("v2.30.0", "v2.0.0", Some(&block), |_| {}, |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(u.envs.len(), 2, "{:#?}", u.envs);
    for env in &u.envs {
        assert!(!env.contains("TEHAS_ADAPTER_UPSTREAM"), "{env}");
    }
    assert!(
        setup_of(&u.calls)
            .ends_with("--app-key-file /home/tehas/.config/tehas/github-app.pem.setup"),
        "{:#?}",
        u.calls
    );
}

/// With the word open, from a release that takes the upstream: the push
/// before `tehas update` writes the pair, so it removes the App key with
/// it, before the update; the install after it removes it again.
#[tokio::test]
async fn the_push_before_the_update_that_writes_the_pair_removes_the_app_key() {
    let (envs, calls) = upgrade_open("v2.30.0", "v2.31.0").await;
    assert!(envs[0].ends_with(&upstream_block()), "{}", envs[0]);
    let up = update_cmd("v2.31.0");
    let removal = common::key_removal();
    in_order(
        &calls,
        &[
            "instance/instance.env",
            "/.config/tehas/env as ",
            &removal,
            up.as_str(),
            "instance/instance.env",
            &removal,
            "/bin/tehas setup ",
        ],
    );
}

/// An upgrade of a factory on the gateway ends with no file of the key on its
/// machine, whichever it held, and the update already runs without one. One
/// that is at its tag has nothing to do and changes nothing: there a create
/// takes the key away.
#[tokio::test]
async fn an_upgrade_on_the_gateway_leaves_no_key_file_and_one_at_its_tag_changes_none() {
    for from in ["v2.2.0", "v2.30.0", "v2.31.0"] {
        let to = "v2.31.0";
        let mut d = Dirs::release(to);
        beside_a_listener(&mut d, Some("gw.example.org"));
        let f = upgradable(from, to);
        *f.words.lock().unwrap() = Some(upstream_open());
        publish(&f, to);
        runs_on(&f, &upstream_block());
        let paths = common::KEY_FILES.map(|n| format!("/home/tehas/.config/tehas/{n}"));
        for p in &paths {
            f.port().file(&a(), &GuestPath::new(p).unwrap(), b"a key\n");
        }
        let key = |p: &GuestPath| paths.iter().any(|k| k == p.as_str());
        let at_update = std::sync::Arc::new(Mutex::new(None));
        let (seen, all, up) = (at_update.clone(), paths.clone(), update_cmd(to));
        f.port().guest(move |_, run, _, files| {
            let args = run.cmd.args();
            if args
                .get(1)
                .is_some_and(|s| s == provision::create::KEYS_GONE_SH)
            {
                files.retain(|p, _| !common::key_goes(args, p.as_str()));
            }
            if args.join(" ").contains(&up) {
                let left = files.keys().filter(|p| all.iter().any(|k| k == p.as_str()));
                *seen.lock().unwrap() = Some(left.count());
            }
            None
        });
        run_upgrade(&f, &d).await.0.unwrap();
        let left = f.port().files(&a()).keys().filter(|p| key(p)).count();
        let update = *at_update.lock().unwrap();
        if from == to {
            assert_eq!((update, left), (None, paths.len()), "{from}");
        } else {
            assert_eq!((update, left), (Some(0), 0), "{from}");
        }
    }
}

/// With the word open, from a release before the kit's: the push before
/// `tehas update` writes no pair, so it leaves the App key; only the
/// install after the update, which writes the pair, removes it.
#[tokio::test]
async fn the_push_before_the_update_without_the_pair_leaves_the_app_key() {
    let (_, calls) = upgrade_open("v2.0.0", "v2.31.0").await;
    let up = update_cmd("v2.31.0");
    let update = calls.iter().position(|c| c.contains(&up)).unwrap();
    assert!(
        !calls[..update]
            .iter()
            .any(|c| c.contains(&common::key_removal())),
        "{calls:#?}"
    );
    assert!(
        calls[update..]
            .iter()
            .any(|c| c.contains(&common::key_removal())),
        "{calls:#?}"
    );
}

/// Where tehas keeps the factory's App key on the machine.
const APP_KEY: &str = "/home/tehas/.config/tehas/github-app.pem";

/// What `tehas update` of a release that takes the adapter upstream does
/// when the instance pushed under it names no upstream: without the App
/// key on the machine it ends 78 for want of a token, and with it it
/// builds and moves on. The answer reads the machine's own files, so the
/// law sees the key exactly as the update does.
fn update_wants_the_app_key(f: &Fake, to: &str) {
    let up = update_cmd(to);
    let key = GuestPath::new(APP_KEY).unwrap();
    f.port().guest(move |_, run, _, files| {
        let update = run.cmd.program() == "bash" && run.cmd.args().join(" ").contains(&up);
        update.then(|| ran(if files.contains_key(&key) { 0 } else { 78 }, b""))
    });
}

/// An upgrade of factory `a` from `from` to `to` with the word open beside
/// a named listener and the pair taken out of its `factory.toml`: the
/// factory ran on the path and its files hold no App key, and the settings
/// name neither half of the pair. Its machine's instance.env ends in
/// `current` when given, after `set` has prepared the fake.
async fn upgraded_with_the_pair_taken_out(
    from: &str,
    to: &str,
    current: Option<&str>,
    set: impl Fn(&Fake),
    dirs: impl FnOnce(&mut Dirs),
) -> Upgraded {
    let f = upgradable(from, to);
    publish(&f, to);
    set(&f);
    let mut d = Dirs::release(to);
    beside_a_listener(&mut d, Some("gw.example.org"));
    let a = d.settings.factories.get_mut("a").unwrap();
    a.adapter_client_cert = None;
    a.adapter_client_key = None;
    dirs(&mut d);
    *f.words.lock().unwrap() = Some(upstream_open());
    if let Some(block) = current {
        runs_on(&f, block);
    }
    let (r, said) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    Upgraded {
        code,
        e,
        envs: pushed_envs(&f),
        pushed: f
            .port()
            .pushed()
            .into_iter()
            .chain(f.port().bodies())
            .map(|(_, to, bytes)| (to.as_str().to_owned(), bytes))
            .collect(),
        calls: f.calls(),
        said,
        cred_calls: f.cred_calls.lock().unwrap().clone(),
        key: key_at_end(&f),
        marked: upgrade_marked(&f, "a").unwrap(),
        d,
    }
}

/// The push before `tehas update` of a factory whose pair is taken out
/// writes no upstream line, so the update reads an instance that names no
/// upstream and wants the App key the path had taken away. The upgrade
/// gives the machine back whole: the App key goes up before the update,
/// owned by the factory's user at mode 0600 as the install gives it, and
/// the factory comes back at the new tag.
#[tokio::test]
async fn the_upgrade_with_the_pair_taken_out_pushes_the_app_key_before_the_update() {
    let u = upgraded_with_the_pair_taken_out(
        "v2.30.0",
        "v2.31.0",
        Some(&upstream_block()),
        |f| {
            update_wants_the_app_key(f, "v2.31.0");
        },
        |_| {},
    )
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    let up = update_cmd("v2.31.0");
    let at = u.calls.iter().position(|c| c.contains(&up)).unwrap();
    let key = format!("{APP_KEY} as tehas:tehas mode 0600");
    assert!(
        u.calls[..at].iter().any(|c| c.ends_with(&key)),
        "the App key goes up before tehas update: {:#?}",
        u.calls
    );
    assert!(
        !u.envs[0].contains("TEHAS_ADAPTER_UPSTREAM"),
        "{}",
        u.envs[0]
    );
}

/// The retry of an upgrade that stopped finds the four lines gone from the
/// machine, its own last push having written the copy without them: the
/// key goes up anyway. The answer comes from the settings and the release
/// the factory runs, never from the machine's file, so a stopped run does
/// not close the door behind it.
#[tokio::test]
async fn the_retry_after_a_stopped_upgrade_pushes_the_app_key_before_the_update() {
    let u = upgraded_with_the_pair_taken_out(
        "v2.30.0",
        "v2.31.0",
        None,
        |f| {
            f.port().file(
                &a(),
                &GuestPath::new(INSTANCE_ENV).unwrap(),
                b"TEHAS_REPO=acme/a\n",
            );
            update_wants_the_app_key(f, "v2.31.0");
        },
        |_| {},
    )
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    let up = update_cmd("v2.31.0");
    let at = u.calls.iter().position(|c| c.contains(&up)).unwrap();
    let key = format!("{APP_KEY} as tehas:tehas mode 0600");
    assert!(
        u.calls[..at].iter().any(|c| c.ends_with(&key)),
        "the App key goes up again before the retry's update: {:#?}",
        u.calls
    );
}

/// The bytes the push before `tehas update` leaves at the machine's App
/// key file are a private key as the machine's `openssl` reads it: the
/// upgrade writes the same decoded key as the install, and the install's
/// own copy beside it holds those bytes too
/// (tehas-app/tehas-industry#2857).
#[tokio::test]
async fn the_push_before_the_update_writes_a_decoded_app_key() {
    let u = upgraded_with_the_pair_taken_out(
        "v2.30.0",
        "v2.31.0",
        Some(&upstream_block()),
        |f| {
            update_wants_the_app_key(f, "v2.31.0");
        },
        |_| {},
    )
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    let pem = include_bytes!("../../fixtures/test-app-key.pem");
    let at = |path: &str| {
        u.pushed
            .iter()
            .find(|(to, _)| to == path)
            .map(|(_, bytes)| bytes.as_slice())
    };
    let before = at(APP_KEY).expect("the push before the update writes the key file");
    let setup = at(&format!("{APP_KEY}.setup")).expect("the install pushes its own copy");
    assert!(
        before.starts_with(b"-----BEGIN"),
        "the key file holds a private key as openssl reads it: {}",
        String::from_utf8_lossy(before)
    );
    assert_eq!(
        before, pem,
        "the upgrade writes the decoded key, as the install does"
    );
    assert_eq!(
        before, setup,
        "the two copies the factory gets are the same bytes"
    );
}

/// Gives factory `a` an App of its own in the loaded settings, and its key in
/// the secrets beside what they hold.
fn an_app_of_its_own(d: &mut Dirs) {
    d.settings.factories.get_mut("a").unwrap().app = Some(settings::FactoryAdapter {
        app_id: OWN_APP_ID,
        slug: "acme-a-app".to_owned(),
    });
    let own = d.secrets.join("a.env");
    let mut text = std::fs::read_to_string(&own).unwrap();
    text.push_str(&format!("INDUSTRY_FACTORY_APP_KEY={}\n", other_key_b64()));
    std::fs::write(&own, text).unwrap();
}

/// The push before `tehas update` writes the key of the App its settings
/// name: a factory with an App of its own gets that App's key at the key
/// file, and the instance pushed beside it names that App's ID
/// (tehas-app/tehas-industry#2857).
#[tokio::test]
async fn the_push_before_the_update_writes_the_key_of_the_app_its_settings_name() {
    let u = upgraded_with_the_pair_taken_out(
        "v2.30.0",
        "v2.31.0",
        Some(&upstream_block()),
        |f| {
            update_wants_the_app_key(f, "v2.31.0");
        },
        an_app_of_its_own,
    )
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    let key = u
        .pushed
        .iter()
        .find(|(to, _)| to == APP_KEY)
        .map(|(_, bytes)| bytes.as_slice())
        .expect("the push before the update writes the key file");
    assert_eq!(
        key,
        include_bytes!("../../fixtures/test-own-app-key.pem"),
        "the machine is given the key of the App its settings name"
    );
    assert!(
        u.envs[0].contains(&format!("TEHAS_ADAPTER_APP_ID={OWN_APP_ID}")),
        "the instance beside the key names that App: {}",
        u.envs[0]
    );
    let other =
        String::from_utf8_lossy(include_bytes!("../../fixtures/test-app-key.pem")).to_string();
    let other_b64 = key_b64();
    for (to, bytes) in &u.pushed {
        let text = String::from_utf8_lossy(bytes);
        assert!(
            !text.contains(&other) && !text.contains(&other_b64),
            "the key of the App its settings name rides no other push: {to}"
        );
    }
}

/// Gives the factory an app of its own, and its secrets `key` as the key.
fn own_app(d: &mut Dirs, key: &str) {
    let toml = d.repo.join("factories/a/factory.toml");
    let named = format!("\n[adapter]\napp_id = {OWN_APP_ID}\nslug = \"acme-a-app\"\n");
    std::fs::write(&toml, factory_toml(&d.settings.factories["a"].tag) + &named).unwrap();
    d.settings.factories.get_mut("a").unwrap().app = Some(settings::FactoryAdapter {
        app_id: OWN_APP_ID,
        slug: "acme-a-app".to_owned(),
    });
    let own = d.secrets.join("a.env");
    let text = format!("{}INDUSTRY_FACTORY_APP_KEY={key}\n", key_line());
    std::fs::write(&own, text).unwrap();
}

/// The upgrade refused with nothing changed: no bump, no drain and no push.
async fn own_app_stops(f: &Fake, d: &Dirs, tag: Option<&str>) -> String {
    let file = d.repo.join("factories/a/factory.toml");
    let before = std::fs::read(&file).unwrap();
    let (r, _) = run_at(f, d, false, tag).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert_eq!(std::fs::read(&file).unwrap(), before, "no bump");
    let calls = f.calls();
    let changes = ["drain", "archive", "update", "port push", "port put"];
    assert!(
        !calls.iter().any(|c| changes.iter().any(|w| c.contains(w))),
        "nothing is changed: {calls:#?}"
    );
    e
}

/// Whose key the factory holds is asked before the bump and the drain, from
/// a release and from a checkout alike: a key of another app stops the
/// upgrade there, both apps named, and so does a question with no answer
/// (tehas-app/tehas-industry#3125).
#[tokio::test]
async fn a_key_of_another_app_stops_the_upgrade_before_the_bump_and_the_drain() {
    let site_failed = Outcome::Unavailable {
        why: tehas_ports::Passing::Server,
        sent: tehas_ports::Sent::No,
    };
    let answers = [
        (
            Ok("other-app[bot]".to_owned()),
            "is of the app other-app[bot], and its factory.toml names acme-a-app[bot] (ID 77)",
            1,
        ),
        (Err(Outcome::SignedOut), "the key is of another app", 1),
        // One that may pass is asked again.
        (Err(site_failed), "could not be asked", 4),
    ];
    for (says, why, asks) in answers {
        for mut d in [Dirs::release("v2.30.0"), Dirs::new("v2.30.0")] {
            own_app(&mut d, &other_key_b64());
            let f = upgradable("v2.30.0", "v2.31.0");
            *f.own_app.says.lock().unwrap() = says.clone();
            let e = own_app_stops(&f, &d, Some("v2.31.0")).await;
            assert!(e.contains(why), "{e}");
            let asked = f.own_app.asks.lock().unwrap().clone();
            assert_eq!(asked, vec!["acme/a as the app 77"; asks]);
        }
    }
}

/// The refusals that need no site stand there too: industry's own key, and
/// industry's own app.
#[tokio::test]
async fn industrys_own_key_or_app_stops_the_upgrade_before_the_bump_and_the_drain() {
    for mut d in [Dirs::release("v2.30.0"), Dirs::new("v2.30.0")] {
        let f = upgradable("v2.30.0", "v2.31.0");
        own_app(&mut d, &key_b64());
        let e = own_app_stops(&f, &d, Some("v2.31.0")).await;
        assert!(e.contains("in its secrets is industry's key"), "{e}");
        assert!(f.own_app.asks.lock().unwrap().is_empty());
        let f = upgradable("v2.30.0", "v2.31.0");
        own_app(&mut d, &other_key_b64());
        let id = settings::app_id(&d.settings).unwrap();
        let app = d.settings.factories.get_mut("a").unwrap().app.as_mut();
        app.unwrap().app_id = id;
        let e = own_app_stops(&f, &d, Some("v2.31.0")).await;
        assert!(
            e.contains(&format!("names the adapter's app of industry (ID {id})")),
            "{e}"
        );
        assert!(f.own_app.asks.lock().unwrap().is_empty());
    }
}

/// An upgrade from a checkout asks before its drain, and its install takes
/// the answer: the site is asked once, and the machine gets the key.
#[tokio::test]
async fn an_upgrade_from_a_checkout_asks_whose_key_it_is_once() {
    let mut d = Dirs::new("v2.31.0");
    own_app(&mut d, &other_key_b64());
    let f = upgradable("v2.30.0", "v2.31.0");
    run_upgrade(&f, &d).await.0.unwrap();
    assert_eq!(*f.own_app.asks.lock().unwrap(), ["acme/a as the app 77"]);
    assert_eq!(*f.cred_calls.lock().unwrap(), ["app"], "the millwright's");
    let envs = pushed_envs(&f);
    assert!(
        envs.iter()
            .all(|e| e.contains(&format!("TEHAS_ADAPTER_APP_ID={OWN_APP_ID}\n"))),
        "{envs:#?}"
    );
}

/// The upgrade of a factory with an app of its own names industry's app
/// as its millwright on both pushes: the answer comes from the pre-bump
/// Apps, asked once of the credential port with the other pre-bump
/// checks, and the pushes after the bump write the line from it rather
/// than asking the site again.
#[tokio::test]
async fn an_upgrade_carries_the_millwright_answer_from_before_the_bump() {
    let u = upgraded_with_the_pair_taken_out(
        "v2.30.0",
        "v2.31.0",
        Some(&upstream_block()),
        |f| {
            update_wants_the_app_key(f, "v2.31.0");
        },
        an_app_of_its_own,
    )
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(
        u.envs.len(),
        2,
        "before and after tehas update: {:#?}",
        u.envs
    );
    for env in &u.envs {
        assert!(
            env.contains("# Set by industry: its millwright, industry's app.\nTEHAS_MILLWRIGHT_APP=acme-industry[bot]\n"),
            "the millwright line, answered before the bump: {env}"
        );
    }
    assert_eq!(
        u.cred_calls,
        ["app".to_owned()],
        "asked once, before the bump, and the pushes after it carry that answer"
    );
}

/// A factory running a release before the vendored kit's never lost its
/// key to the path: the upgrade before the kit pushes no App key of its
/// own, and the machine keeps the one it holds.
#[tokio::test]
async fn the_upgrade_before_the_kit_pushes_no_app_key() {
    let u = upgraded_with_the_pair_taken_out(
        "v2.0.0",
        "v2.31.0",
        None,
        |f| {
            f.port()
                .file(&a(), &GuestPath::new(APP_KEY).unwrap(), b"pem\n");
        },
        |_| {},
    )
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert!(
        !u.calls
            .iter()
            .any(|c| { c.starts_with("port pu") && c.contains(APP_KEY) && !c.contains(".setup") }),
        "no App key of the upgrade reaches the machine: {:#?}",
        u.calls
    );
}

/// The factory that names its pair stays the gateway's: on the run from a
/// release that takes the upstream its App key is removed before the
/// update, and no key of the upgrade is pushed in its place.
#[tokio::test]
async fn the_upgrade_of_a_factory_that_names_the_pair_gets_no_app_key_before_the_update() {
    let (envs, calls) = upgrade_open("v2.30.0", "v2.31.0").await;
    let up = update_cmd("v2.31.0");
    let at = calls.iter().position(|c| c.contains(&up)).unwrap();
    assert!(
        !calls[..at]
            .iter()
            .any(|c| { c.starts_with("port pu") && c.contains(APP_KEY) && !c.contains(".setup") }),
        "the factory that names its pair is given no key: {calls:#?}"
    );
    assert!(
        calls[..at]
            .iter()
            .any(|c| c.ends_with(&common::key_removal())),
        "the removal stands in the key's place: {calls:#?}"
    );
    assert!(envs[0].ends_with(&upstream_block()), "{}", envs[0]);
}

/// With the word open, every `--no-drain` upgrade is refused with 64 before
/// anything is asked, drained, pushed or bumped (decision 1339): the root's
/// unit is rendered only in the install after a drain, and `--no-drain`
/// runs `tehas update` alone. On the path, between two tags on it, off it,
/// and never on it alike; the refusal names the upgrade without
/// `--no-drain`, which drains and undrains on its own.
#[tokio::test]
async fn with_the_upstream_word_open_a_no_drain_upgrade_stops_with_64() {
    for (from, to, tag) in [
        ("v2.31.0", "v2.31.0", None),
        ("v2.30.0", "v2.31.0", None),
        ("v2.30.0", "v2.31.0", Some("v2.31.0")),
        ("v2.30.0", "v2.0.0", None),
        ("v2.0.0", "v2.0.5", None),
    ] {
        let mut d = Dirs::release(to);
        beside_a_listener(&mut d, Some("gw.example.org"));
        let f = upgradable(from, to);
        *f.words.lock().unwrap() = Some(upstream_open());
        if from == "v2.30.0" || from == "v2.31.0" {
            runs_on(&f, &upstream_block());
        }
        let file = d.repo.join("factories/a/factory.toml");
        let before = std::fs::read(&file).ok();
        let (r, _) = run_at(&f, &d, true, tag).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 64, "{from} to {to}: {e}");
        assert!(
            e.contains("with the adapter upstream's word open an upgrade renders the root's unit in its drained install, so run it without --no-drain (`industry factory upgrade a`)"),
            "{e}"
        );
        assert_eq!(
            f.calls(),
            Vec::<String>::new(),
            "{from} to {to}: nothing asked"
        );
        assert!(f.port().pushed().is_empty(), "nothing pushed");
        assert_eq!(std::fs::read(&file).ok(), before, "factory.toml not bumped");
    }
}

/// With the word closed (the fixture: the vendored kit's words with the
/// word taken out, as they stood before the tag its PIN names), `--no-drain`
/// runs as it did: `tehas update` and nothing pushed, beside a named
/// listener too.
#[tokio::test]
async fn with_the_upstream_word_closed_a_no_drain_upgrade_runs() {
    for (from, to) in [("v2.30.0", "v2.31.0"), ("v2.30.0", "v2.0.0")] {
        let mut d = Dirs::release(to);
        beside_a_listener(&mut d, Some("gw.example.org"));
        let f = upgradable(from, to);
        *f.words.lock().unwrap() = Some(closed_words());
        let (r, _) = run_upgrade_with(&f, &d, true).await;
        r.unwrap();
        assert!(f.calls().iter().any(|c| c.contains(&update_cmd(to))));
        assert!(f.port().pushed().is_empty(), "nothing pushed");
    }
}

/// With the vendored kit's own words, which open the upstream, every
/// `--no-drain` upgrade is refused with 64 before anything is asked,
/// drained, pushed or bumped, whatever the tags and the path: the root's
/// unit is rendered only in the install after a drain. The refusal names
/// the upgrade without `--no-drain`, which drains and undrains on its own.
/// The closed path is held by the law beside it, on the closed fixture.
#[tokio::test]
async fn with_the_vendored_kit_s_own_words_a_no_drain_upgrade_stops_with_64() {
    for (from, to) in [("v2.30.0", "v2.31.0"), ("v2.30.0", "v2.0.0")] {
        let mut d = Dirs::release(to);
        beside_a_listener(&mut d, Some("gw.example.org"));
        let f = upgradable(from, to);
        *f.words.lock().unwrap() = Some(factory_api::kit_words());
        let file = d.repo.join("factories/a/factory.toml");
        let before = std::fs::read(&file).ok();
        let (r, _) = run_upgrade_with(&f, &d, true).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 64, "{from} to {to}: {e}");
        assert!(
            e.contains("with the adapter upstream's word open an upgrade renders the root's unit in its drained install, so run it without --no-drain (`industry factory upgrade a`)"),
            "{e}"
        );
        assert_eq!(
            f.calls(),
            Vec::<String>::new(),
            "{from} to {to}: nothing asked"
        );
        assert!(f.port().pushed().is_empty(), "nothing pushed");
        assert_eq!(std::fs::read(&file).ok(), before, "factory.toml not bumped");
    }
}

/// With the word open and no upstream to give, the upgrade stops with 78
/// and why, before the drain and before any push, and writes neither
/// line: no gateway, a gateway with no adapter listener, and a listener
/// with no name. It never falls back to the App key path: each factory
/// names its client pair, so it asked for the path.
#[tokio::test]
async fn with_the_upstream_word_open_and_no_upstream_an_upgrade_stops_with_78() {
    for case in 0..3 {
        let mut d = Dirs::release("v2.31.0");
        match case {
            0 => {
                // The factory names its client pair: it asked for the
                // path, so the absence of the upstream stops the upgrade
                // and does not fall back to the App key.
                beside_a_listener(&mut d, None);
                d.settings.gateway = None;
            }
            1 => {
                beside_a_listener(&mut d, None);
                let g = d.settings.gateway.as_mut().unwrap();
                g.adapter_listen = None;
            }
            _ => beside_a_listener(&mut d, None),
        }
        let why = settings::view::adapter_upstream(&d.settings, None).unwrap_err();
        let f = upgradable("v2.30.0", "v2.31.0");
        *f.words.lock().unwrap() = Some(upstream_open());
        let (r, _) = run_upgrade(&f, &d).await;
        assert_eq!(outcome(r), (78, format!("a: {why}")));
        assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
        assert!(f.port().pushed().is_empty(), "nothing pushed");
        assert_eq!(f.calls(), Vec::<String>::new(), "nothing asked");
    }
}

/// The vendored kit's own words open the upstream and the login, so an
/// upgrade held to no list of its own writes all five lines in both
/// pushes between two releases that take it (the login's line only after
/// its ask answers, a law of its own), pushes the client's certificate
/// and key after `tehas update`, runs the root step from the checked
/// release with the four options, and gives setup no App key.
#[tokio::test]
async fn with_the_vendored_kit_s_own_words_both_pushes_carry_the_five_lines_and_the_root_step_runs()
{
    assert!(factory_api::kit_words().contains(&factory_api::ADAPTER_UPSTREAM));
    assert!(factory_api::kit_words().contains(&ADAPTER_UPSTREAM_LOGIN));
    let (envs, calls) = upgrade_held("v2.30.0", "v2.31.0", Some(factory_api::kit_words())).await;
    for env in &envs {
        assert!(env.ends_with(&login_block()), "{env}");
        assert_eq!(
            env.lines()
                .filter(|l| l.starts_with("TEHAS_ADAPTER_UPSTREAM"))
                .count(),
            4,
            "{env}"
        );
    }
    let up = update_cmd("v2.31.0");
    let update = calls.iter().position(|c| c.contains(&up)).unwrap();
    let pushes: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.starts_with("port pu")
                && (c.contains("/etc/tehas/upstream/tehas/client.pem")
                    || c.contains("/etc/tehas/upstream/tehas/client.key"))
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(pushes.len(), 2, "{calls:#?}");
    assert!(pushes.iter().all(|i| *i > update), "{calls:#?}");
    assert_eq!(
        root_step_calls(&calls),
        root_step_of("v2.31.0", &options_of(URL, &pins(), CERT, KEY), REPO_ON),
        "the root step runs on the vendored kit's own words"
    );
    assert!(!setup_of(&calls).contains("--app-"), "{calls:#?}");
}

/// With the vendored kit's own words and no upstream to give, the upgrade
/// stops with 78 and why, before the drain and before any push, and never
/// falls back to the App key path: no gateway, a gateway with no adapter
/// listener, and a listener with no name. Each factory names its client
/// pair, so it asked for the path.
#[tokio::test]
async fn with_the_vendored_kit_s_own_words_and_no_upstream_an_upgrade_stops_with_78() {
    for case in 0..3 {
        let mut d = Dirs::release("v2.31.0");
        match case {
            0 => {
                // The factory names its client pair: it asked for the
                // path, so the absence of the upstream stops the upgrade
                // and does not fall back to the App key.
                beside_a_listener(&mut d, None);
                d.settings.gateway = None;
            }
            1 => {
                beside_a_listener(&mut d, None);
                let g = d.settings.gateway.as_mut().unwrap();
                g.adapter_listen = None;
            }
            _ => beside_a_listener(&mut d, None),
        }
        let why = settings::view::adapter_upstream(&d.settings, None).unwrap_err();
        let f = upgradable("v2.30.0", "v2.31.0");
        *f.words.lock().unwrap() = Some(factory_api::kit_words());
        let (r, _) = run_upgrade(&f, &d).await;
        assert_eq!(outcome(r), (78, format!("a: {why}")));
        assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
        assert!(f.port().pushed().is_empty(), "nothing pushed");
        assert_eq!(f.calls(), Vec::<String>::new(), "nothing asked");
    }
}

/// The block the push writes beside the settings of [`tagged_onto_the_path`],
/// with the one pin read from `current.spki`.
fn kit_block(pin_hex: &str) -> String {
    format!(
        "# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n\
         TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
         TEHAS_ADAPTER_UPSTREAM_SPKI=\"{pin_hex}\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n\
         # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=3\n"
    )
}

/// [`kit_block`] with the login's word open too, as the vendored kit's
/// own words hold it at the pin: the five lines, the login the fake
/// answers for the ask, under the comment that names it.
fn kit_login_block(pin_hex: &str) -> String {
    format!(
        "# Set by industry: the gateway's adapter listener, its pins, the client certificate and the login its tokens act as.\n\
         TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
         TEHAS_ADAPTER_UPSTREAM_SPKI=\"{pin_hex}\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n\
         TEHAS_BOT_LOGIN=\"acme-industry[bot]\"\n\
         # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=3\n"
    )
}

/// A factory held at a release before the kit's, with industry's gateway
/// naming its adapter listener and `with_files` saying whether
/// `factories/a/factory.toml` names its client certificate and key or only
/// its key, the certificate left unnamed so the refusal of the push names
/// it: the factory asked for the path either way, and none of its half
/// stands as the whole. The settings on disk, as a `--tag` upgrade reads
/// them again after the bump, and their loaded form joined to the `Dirs`
/// the command reads first. Returns the directories, and the loaded
/// factory's pin of the client certificate.
fn tagged_onto_the_path(with_files: bool) -> (Dirs, String) {
    asking_for_the_path_at("v2.1.0-beta.1", with_files)
}

/// [`tagged_onto_the_path`], its `factory.toml` at `tag`.
fn asking_for_the_path_at(tag: &str, with_files: bool) -> (Dirs, String) {
    let mut d = Dirs::release(tag);
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../settings/tests/fixtures/adapter-upstream");
    let cert = d.repo.join("adapter-cert.pem");
    std::fs::copy(fixtures.join("current.pem"), &cert).unwrap();
    std::fs::write(
        d.repo.join("industry.toml"),
        format!(
            "[adapter]\napp_id = 123456\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n\
             release_repo = \"tehas-app/tehas-factory\"\n\n\
             [pool.main]\nceiling = 1\nmax_wait = 86400\n\n\
             [size.small]\ncpus = 4\nmemory_gib = 8\nconcurrency = 3\n\n\
             [gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480\"\n\
             adapter_listen = \"192.0.2.1:8481\"\nadapter_name = \"gw.example.org\"\n\
             adapter_cert = \"{}\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n",
            cert.display()
        ),
    )
    .unwrap();
    std::fs::write(
        d.repo.join("models.json"),
        r#"{"providers":{"fleet":{"baseUrl":"http://192.0.2.1:8480/v1","apiKey":"$TEHAS_MODEL_KEY_FLEET","models":[{"id":"m"}]}}}"#,
    )
    .unwrap();
    let client = common::ClientFiles::at(&d.root.join("client"));
    let pin = client
        .pin
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let mut toml =
        format!("tag = \"{tag}\"\npool = \"main\"\nsize = \"small\"\nadapter_spki = [\"{pin}\"]\n");
    if with_files {
        toml.push_str(&format!(
            "adapter_client_cert = \"{}\"\nadapter_client_key = \"{}\"\n",
            client.cert.display(),
            client.key.display()
        ));
    } else {
        // The factory asked for the path and holds only half the pair:
        // the key is named, the certificate is not, and the refusal of
        // the push names the certificate.
        toml.push_str(&format!(
            "adapter_client_key = \"{}\"\n",
            client.key.display()
        ));
    }
    std::fs::write(d.repo.join("factories/a/factory.toml"), toml).unwrap();
    let loaded =
        provision::layout::load_settings(&provision::layout::Layout::under(&d.root), &d.repo)
            .unwrap_or_else(|p| panic!("{p}"))
            .settings;
    assert_eq!(
        loaded.factories["a"].adapter_client_cert.is_some(),
        with_files
    );
    d.settings.gateway = loaded.gateway.clone();
    let a = d.settings.factories.get_mut("a").unwrap();
    a.adapter_spki = loaded.factories["a"].adapter_spki.clone();
    a.adapter_client_cert = loaded.factories["a"].adapter_client_cert.clone();
    a.adapter_client_key = loaded.factories["a"].adapter_client_key.clone();
    (d, pin)
}

/// The vendored kit opens the word, so an upgrade of a factory held at a
/// release before the kit's to one at or past it with `--tag` is asked for
/// the four lines before anything is touched: a factory beside a named
/// listener that asked for the path and holds only its key, the
/// certificate unnamed, stops with 78 naming the missing setting and the
/// file that holds it, before the drain, before any push and before `tehas
/// update`, as `create` does and the contract promises ("On the path,
/// `factory create` and `factory upgrade` read and check each file before
/// anything is touched, and stop with `78`"). What is checked is the
/// target of the `--tag`, not the tag `factory.toml` held.
#[tokio::test]
async fn an_upgrade_tagged_onto_the_path_checks_the_client_files_before_the_drain() {
    let (d, _pin) = tagged_onto_the_path(false);
    let file = d.repo.join("factories/a/factory.toml");
    let before = std::fs::read(&file).unwrap();
    // the release on the path is the vendored kit's tag, so the law keeps
    // its meaning when the kit moves.
    let kit = kit_tag();
    let f = upgradable("v2.1.0-beta.1", kit);
    *f.words.lock().unwrap() = None; // the vendored kit's own words: open
    assert!(factory_api::kit_words().contains(&factory_api::ADAPTER_UPSTREAM));
    let (r, said) = run_tag(&f, &d, kit).await;
    let (code, e) = outcome(r);
    let calls = f.calls();
    assert_eq!(code, 78, "{e}\nsaid: {said:#?}\ncalls: {calls:#?}");
    assert!(
        e.contains("factories/a/factory.toml: adapter_client_cert is not set"),
        "the refusal names the setting and its file, never a byte: {e}"
    );
    assert!(!e.contains("drained"), "the factory was never drained: {e}");
    assert_eq!(calls, Vec::<String>::new(), "nothing asked: {calls:#?}");
    assert!(f.port().pushed().is_empty(), "nothing pushed");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "factory.toml not bumped"
    );
}

/// The same upgrade with the client files present: it proceeds, drains,
/// updates and undrains, and the push after `tehas update` writes the
/// five lines of the kit's own words (the push before it carries none, as
/// the release the factory ran before the move does not take them).
#[tokio::test]
async fn an_upgrade_tagged_onto_the_path_with_the_client_files_writes_the_five_lines_after_the_update()
 {
    let (d, _pin) = tagged_onto_the_path(true);
    // the release on the path is the vendored kit's tag, so the law keeps
    // its meaning when the kit moves.
    let kit = kit_tag();
    let f = upgradable("v2.1.0-beta.1", kit);
    publish(&f, kit);
    *f.words.lock().unwrap() = None; // the vendored kit's own words: open
    // The machine is on the road it stays on: the four lines stand in its
    // instance.env, and the push before the update still carries none, as
    // the release the factory ran does not take them.
    runs_on(&f, &upstream_block());
    let (r, said) = run_tag(&f, &d, kit).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 0, "{e}\nsaid: {said:#?}");
    let calls = f.calls();
    let up = update_cmd(kit);
    in_order(
        &calls,
        &[
            "tehas@a drain",
            up.as_str(),
            "instance/instance.env",
            "port clear note a Drain",
        ],
    );
    let envs = pushed_envs(&f);
    assert_eq!(envs.len(), 2, "{envs:#?}");
    assert!(
        !envs[0].contains("TEHAS_ADAPTER_UPSTREAM"),
        "the release the factory ran does not take the lines: {}",
        envs[0]
    );
    let pins = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/adapter-upstream/current.spki"),
    )
    .unwrap();
    let pins = pins.trim();
    assert!(envs[1].ends_with(&kit_login_block(pins)), "{}", envs[1]);
    assert_eq!(
        envs[1]
            .lines()
            .filter(|l| l.starts_with("TEHAS_ADAPTER_UPSTREAM"))
            .count(),
        4,
        "{}",
        envs[1]
    );
}

/// A rollback to 2.0 with the client pair still named, whole or without its
/// certificate, from a factory that runs the vendored release behind the
/// gateway: the kit's own words refuse it, with the tag in the file or as
/// `--tag`, before the bump, the drain, any push and `tehas update`. That
/// release would refuse the move itself, after the drain
/// (tehas-app/tehas-industry#3274).
#[tokio::test]
async fn a_rollback_to_2_0_with_the_pair_named_stops_before_the_bump_and_the_drain() {
    for with_cert in [true, false] {
        for tag in [None, Some("v2.0.1")] {
            let (d, pin) = match tag {
                None => asking_for_the_path_at("v2.0.1", with_cert),
                Some(_) => tagged_onto_the_path(with_cert),
            };
            let file = d.repo.join("factories/a/factory.toml");
            let before = std::fs::read(&file).unwrap();
            let f = upgradable(kit_tag(), "v2.0.1");
            publish(&f, "v2.0.1");
            *f.words.lock().unwrap() = None; // the vendored kit's own words: open
            runs_on(&f, &kit_block(&pin));
            let (r, said) = run_at(&f, &d, false, tag).await;
            let (code, e) = outcome(r);
            let case = format!("--tag {tag:?}, certificate {with_cert}");
            assert_eq!(code, 78, "{case}: {e}\nsaid: {said:#?}");
            assert!(
                e.contains("v2.0.1 has no way through the gateway"),
                "{case}: {e}"
            );
            for never in ["tehas@a drain", &update_head_to()] {
                assert!(!f.ran_part(never), "{case}: {:#?}", f.calls());
            }
            assert!(f.port().pushed().is_empty(), "{case}: nothing pushed");
            assert_eq!(std::fs::read(&file).unwrap(), before, "{case}");
            assert!(
                !said.iter().any(|l| l.contains("now says")),
                "{case}: {said:?}"
            );
        }
    }
}

/// A `--tag` upgrade whose machine cannot say the release it runs: the read
/// fails before the bump, so the file is left as it was and nothing is
/// drained, updated or pushed; the owner is not left with a bumped
/// `factory.toml` and no machine change.
#[tokio::test]
async fn a_tagged_upgrade_whose_running_release_cannot_be_read_leaves_factory_toml_as_it_was() {
    let (d, _pin) = tagged_onto_the_path(false);
    let file = d.repo.join("factories/a/factory.toml");
    let before = std::fs::read(&file).unwrap();
    let f = upgradable(kit_tag(), "v2.0.1");
    publish(&f, "v2.0.1");
    *f.words.lock().unwrap() = None; // the vendored kit's own words: open
    f.answer("tehas@a api --json", &[out(1, "", "boom")]);
    let (r, said) = run_tag(&f, &d, "v2.0.1").await;
    let (code, e) = outcome(r);
    let calls = f.calls();
    assert_eq!(code, 1, "{e}\nsaid: {said:#?}\ncalls: {calls:#?}");
    assert!(
        !calls.iter().any(|c| c.contains("tehas@a drain")),
        "never drained: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains(&update_head_to())),
        "never updated: {calls:#?}"
    );
    assert!(f.port().pushed().is_empty(), "nothing pushed");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "factory.toml is left as it was"
    );
    assert!(
        !said.iter().any(|l| l.contains("now says")),
        "the read fails before the bump, so no bump is said: {said:?}"
    );
}

/// A plain upgrade, with no `--tag`, that the factory says moves onto the
/// path: the client certificate and key are asked for the release it moves
/// to, before the drain, before any push and before `tehas update`, as
/// with `--tag`; the newest release the factory names is the one the
/// machine will follow.
#[tokio::test]
async fn a_plain_upgrade_onto_the_path_checks_the_client_files_before_the_drain() {
    let (d, _pin) = tagged_onto_the_path(false);
    let file = d.repo.join("factories/a/factory.toml");
    let before = std::fs::read(&file).unwrap();
    // the release it moves onto the path at is the vendored kit's tag, so
    // the law keeps its meaning when the kit moves.
    let kit = kit_tag();
    let f = upgradable("v2.1.0-beta.1", kit);
    f.answer(
        "tehas@a status --json",
        &[versions("v2.1.0-beta.1", kit, Some(true))],
    );
    *f.words.lock().unwrap() = None; // the vendored kit's own words: open
    let (r, said) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 78, "{e}\nsaid: {said:#?}\ncalls: {:#?}", f.calls());
    assert!(
        e.contains("factories/a/factory.toml: adapter_client_cert is not set"),
        "the refusal names the setting and its file, never a byte: {e}"
    );
    assert!(
        !f.calls().iter().any(|c| c.contains("tehas@a drain")),
        "never drained: {:#?}",
        f.calls()
    );
    assert!(f.port().pushed().is_empty(), "nothing pushed");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "factory.toml not bumped"
    );
}

/// A factory on a 2.0 release, which takes no upstream, is asked for no
/// client certificate: with its certificate unnamed it upgrades as it
/// always did, whatever its key says, and neither push carries the
/// upstream's lines. "Whatever the tag" holds of the listener alone, not
/// of the pair.
#[tokio::test]
async fn an_upgrade_within_2_0_needs_no_client_pair() {
    let (d, _pin) = asking_for_the_path_at("v2.0.0", false);
    let f = upgradable("v2.0.0", "v2.0.1");
    publish(&f, "v2.0.1");
    *f.words.lock().unwrap() = None; // the vendored kit's own words: open
    let (r, said) = run_tag(&f, &d, "v2.0.1").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 0, "{e}\nsaid: {said:#?}");
    assert!(
        pushed_envs(&f)
            .iter()
            .all(|e| !e.contains("TEHAS_ADAPTER_UPSTREAM")),
        "no release here takes the lines: {:#?}",
        pushed_envs(&f)
    );
}

/// A client certificate that is a directory and a key that is a link are
/// refused as the missing pair is: with 78 naming the setting and the
/// path, before the drain, before any push and before `tehas update`, and
/// `factory.toml` unbumped. Neither file's bytes are read or told.
#[tokio::test]
async fn an_upgrade_tagged_onto_the_path_refuses_a_directory_cert_and_a_link_key_before_the_drain()
{
    let (mut d, _pin) = tagged_onto_the_path(true);
    let a = d.settings.factories.get_mut("a").unwrap();
    let cp = a.adapter_client_cert.clone().unwrap();
    let kp = a.adapter_client_key.clone().unwrap();
    std::fs::remove_file(&cp).unwrap();
    std::fs::create_dir(&cp).unwrap();
    std::fs::remove_file(&kp).unwrap();
    std::os::unix::fs::symlink("/etc/shadow", &kp).unwrap();
    let file = d.repo.join("factories/a/factory.toml");
    let before = std::fs::read(&file).unwrap();
    // the release on the path is the vendored kit's tag, so the law keeps
    // its meaning when the kit moves.
    let kit = kit_tag();
    let f = upgradable("v2.1.0-beta.1", kit);
    *f.words.lock().unwrap() = None; // the vendored kit's own words: open
    let (r, said) = run_tag(&f, &d, kit).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 78, "{e}\nsaid: {said:#?}\ncalls: {:#?}", f.calls());
    assert!(
        e.contains("adapter_client_cert") && e.contains("is not a regular file"),
        "the refusal names the setting and the path, never a byte: {e}"
    );
    assert!(
        !f.calls().iter().any(|c| c.contains("tehas@a drain")),
        "never drained: {:#?}",
        f.calls()
    );
    assert!(f.port().pushed().is_empty(), "nothing pushed");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "factory.toml not bumped"
    );
}

/// With the word open, an upgrade to a release that takes the upstream
/// pushes the client's certificate and key in the install after `tehas
/// update`, never in the push before it, as root's to root's directory for
/// them (#2634): the push before the update writes the four lines only
/// when the running release takes them, and then the files are there from
/// the install that put the factory on the path.
#[tokio::test]
async fn an_upgrade_pushes_the_client_files_only_after_the_update() {
    for from in ["v2.30.0", "v2.0.0"] {
        let (_, calls) = upgrade_open(from, "v2.31.0").await;
        let up = update_cmd("v2.31.0");
        let update = calls.iter().position(|c| c.contains(&up)).unwrap();
        let pushes: Vec<usize> = calls
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.starts_with("port pu")
                    && (c.contains("/etc/tehas/upstream/a/client.")
                        || c.contains("/etc/tehas/upstream/tehas/client."))
            })
            .map(|(i, _)| i)
            .collect();
        assert_eq!(pushes.len(), 2, "{from}: {calls:#?}");
        assert!(pushes.iter().all(|i| *i > update), "{from}: {calls:#?}");
        assert!(
            calls[pushes[0]].ends_with("client.pem as root:root mode 0644")
                && calls[pushes[1]].ends_with("client.key as root:root mode 0600"),
            "{from}: {calls:#?}"
        );
    }
}

/// With the word open, an upgrade to a release that does not take the
/// upstream (a rollback) removes the client's certificate and key, as
/// root, in the install after `tehas update`, and pushes neither; an
/// upgrade that stays on the path removes nothing.
#[tokio::test]
async fn an_upgrade_off_the_path_removes_the_client_files() {
    let removal = |c: &String| {
        c.contains(": rm -f -- /etc/tehas/upstream/") && c.ends_with("/.client.key.new")
    };
    let block = upstream_block();
    let u =
        upgraded_with_the_pair_taken_out("v2.30.0", "v2.0.0", Some(&block), |_| {}, |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    let calls = u.calls;
    let up = update_cmd("v2.0.0");
    let update = calls.iter().position(|c| c.contains(&up)).unwrap();
    let removed: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter(|(_, c)| removal(c))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(removed.len(), 1, "{calls:#?}");
    assert!(removed[0] > update, "{calls:#?}");
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("/client.") && c.contains(" as root:root mode ")),
        "{calls:#?}"
    );
    let (_, calls) = upgrade_open("v2.30.0", "v2.31.0").await;
    assert!(!calls.iter().any(removal), "{calls:#?}");
}

// --- The upgrade's root step (#2634, decisions 1311 and 1312) ---------------

/// The work directory the machine's `mktemp` gives the root step.
const WORK: &str = "/root/tehas-plugins.k3Jd9QpX2a";

/// The fresh release directory the machine's `mktemp` gives the installer.
const RELEASE_WORK: &str = "/root/tehas-release.t7Hq2Nxv4P";

/// Where the factory's instance.env is on its machine.
const INSTANCE_ENV: &str = "/home/tehas/.config/tehas/instance/instance.env";

/// Put `release`'s three tarball files on the fake code host as the
/// release `tag`. The in-process check of the fetch holds the fixture key
/// under the `fakes` feature beside the vendored one, so no key file is
/// read and no key is asked of the host.
fn give(f: &Fake, tag: &str, files: &[(String, Vec<u8>)]) {
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let _ = f.code.0.clone().release(tag, &files);
}

/// The member list every fixture tarball carries: the installer, as the
/// check of the fetch takes it out of the checked bytes.
fn members() -> Vec<(&'static str, &'static [u8])> {
    vec![(provision::layout::TEHAS_INSTALLER, common::INSTALLER_BYTES)]
}

/// The release `tag` of tehas-app/tehas-factory on the fake code host as
/// the three tarball files only: a real gzip tar signed with the fixture
/// key and holding the installer.
fn publish(f: &Fake, tag: &str) {
    let (files, _key) = common::signed_release(tag);
    give(f, tag, &files);
}

/// [`publish`], its signature made by the seeded key of `seed`: good under
/// that key alone and refused under the vendored one and under the tests'
/// fixture key alike.
fn publish_of_key(f: &Fake, tag: &str, seed: u8) {
    let (files, _other) = provision::layout::signed_tehas_release_of_key(seed, tag, &members());
    give(f, tag, &files);
}

/// [`publish`], its `.sha256` holding `line` where the tarball's hash
/// should be: refused unless it is that line.
fn publish_with_sum(f: &Fake, tag: &str, line: &str) {
    let (files, _key) =
        provision::layout::signed_tehas_release_with_sum(line.as_bytes(), tag, &members());
    give(f, tag, &files);
}

/// The release `tag` with a `.sha256` naming all zeros where the hash of
/// `tarball` should be: refused as the sum that is not the one named.
fn publish_bad(f: &Fake, tag: &str, tarball: &str) {
    publish_with_sum(f, tag, &format!("{}  {tarball}\n", "0".repeat(64)));
}

/// The release `tag` signed by the seeded key of 23: neither the vendored
/// key nor the fixture key holds it. The `tarball` is passed so both
/// publish helpers share one shape.
fn publish_other_key(f: &Fake, tag: &str, _tarball: &str) {
    publish_of_key(f, tag, 23);
}

/// The factory's machine holds an instance.env that ends in `block`.
fn runs_on(f: &Fake, block: &str) {
    f.port().file(
        &a(),
        &GuestPath::new(INSTANCE_ENV).unwrap(),
        format!("TEHAS_REPO=acme/a\n{block}").as_bytes(),
    );
}

/// The block the push writes for these four values, and the size's line.
fn block_of(url: &str, pins: &str, cert: &str, key: &str) -> String {
    format!(
        "# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n\
         TEHAS_ADAPTER_UPSTREAM=\"{url}\"\n\
         TEHAS_ADAPTER_UPSTREAM_SPKI=\"{pins}\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT=\"{cert}\"\n\
         TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"{key}\"\n\
         # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=3\n"
    )
}

const URL: &str = "https://gw.example.org:8481";
const CERT: &str = "/etc/tehas/upstream/tehas/client.pem";
const KEY: &str = "/etc/tehas/upstream/tehas/client.key";

/// The pins of [`beside_a_listener`]'s listener.
fn pins() -> String {
    format!("{} {}", "11".repeat(32), "22".repeat(32))
}

/// What an upgrade with the word open did: its outcome, the instance.env
/// it pushed in order, every call and what it said. The client files of
/// `d` outlive it.
struct Upgraded {
    /// The exit code and what the upgrade said it stopped on ([`outcome`]).
    code: u8,
    e: String,
    envs: Vec<String>,
    /// Every file pushed, by where it went, and what it held.
    pushed: Vec<(String, Vec<u8>)>,
    calls: Vec<String>,
    said: Vec<String>,
    /// The credential calls made, in their order.
    cred_calls: Vec<String>,
    /// What stands at the App key's place on the machine when the run
    /// ends, under its 2.1 name ([`APP_KEY`]).
    key: Option<Vec<u8>>,
    /// Whether the machine carries the upgrade's mark when the run ends.
    marked: bool,
    d: Dirs,
}

/// An upgrade of factory `a` from `from` to `to` with the word open beside
/// a named listener, its machine's instance.env ending in `current` when
/// given, after `set` has prepared the fake.
async fn upgraded(from: &str, to: &str, current: Option<&str>, set: impl Fn(&Fake)) -> Upgraded {
    let f = upgradable(from, to);
    publish(&f, to);
    set(&f);
    upgraded_on(f, to, current).await
}

/// [`upgraded`] on `f`, whose release of `to` is published already.
async fn upgraded_on(f: Fake, to: &str, current: Option<&str>) -> Upgraded {
    let mut d = Dirs::release(to);
    beside_a_listener(&mut d, Some("gw.example.org"));
    *f.words.lock().unwrap() = Some(upstream_open());
    if let Some(block) = current {
        runs_on(&f, block);
    }
    let (r, said) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    Upgraded {
        code,
        e,
        envs: pushed_envs(&f),
        pushed: f
            .port()
            .pushed()
            .into_iter()
            .chain(f.port().bodies())
            .map(|(_, to, bytes)| (to.as_str().to_owned(), bytes))
            .collect(),
        calls: f.calls(),
        said,
        cred_calls: f.cred_calls.lock().unwrap().clone(),
        key: key_at_end(&f),
        marked: upgrade_marked(&f, "a").unwrap(),
        d,
    }
}

/// The calls of the root step, each as the command it ran on the machine
/// (`sh -c` scripts as `sh -c …` and what follows the script), or a push
/// as `push <to> <owner>`.
fn root_step_calls(calls: &[String]) -> Vec<String> {
    calls
        .iter()
        .filter(|c| c.contains("/root/tehas-plugins."))
        .map(|c| {
            if let Some(rest) = c.strip_prefix("port push ") {
                let words: Vec<&str> = rest.split(' ').collect();
                return format!("push {}", words[1..].join(" "));
            }
            let cmd = c.split_once(": ").unwrap().1;
            match cmd.strip_prefix("sh -c ") {
                Some(script) => format!("sh -c … sh {}", script.rsplit_once(" sh ").unwrap().1),
                None => cmd.to_owned(),
            }
        })
        .collect()
}

/// The root step of an upgrade to `tag`, its plugins call given `options`
/// and, where the release takes the option (from its script's `v2.1.0-beta.3`
/// on), the factory's repository from the host settings as `repo`
/// (tehas-app/tehas-industry#2803; the caller names both, so the tie to the
/// tag stands in the open beside the options).
fn root_step_of(tag: &str, options: &str, repo: &str) -> Vec<String> {
    let tarball = provision::layout::tehas_tarball(tag);
    vec![
        "mktemp -d /root/tehas-plugins.XXXXXXXXXX".to_owned(),
        format!("sh -c … sh {WORK} /root /"),
        format!("push a{WORK}/{tarball} as root:root mode 0600"),
        format!("sh -c … sh {WORK} {tarball} tehas-{tag}"),
        format!("{WORK}/tehas-{tag}/bootstrap.sh plugins tehas{options}{repo}"),
        format!("rm -rf -- {WORK}"),
    ]
}

/// The repository words the plugins call of this file's factory carries,
/// from the tag whose script first reads the option on.
const REPO_ON: &str = " --repo acme/a";

/// The four options for these values, each one argument.
fn options_of(url: &str, pins: &str, cert: &str, key: &str) -> String {
    format!(
        " --upstream {url} --upstream-spki {pins} --upstream-cert {cert} --upstream-cert-key {key}"
    )
}

/// Where the first call holding `part` is.
fn at(calls: &[String], part: &str) -> usize {
    calls
        .iter()
        .position(|c| c.contains(part))
        .unwrap_or_else(|| panic!("{part} not in {calls:#?}"))
}

/// On the path, an upgrade to a release that takes the upstream runs in
/// the ruled order (decision 1312): the push before `tehas update` carries
/// the four lines the factory runs on, byte for byte; then the update; the
/// client's files; the root step from the checked release, in a fresh
/// work directory, with the four options; the work directory removed; the
/// new four lines; and the install's check.
#[tokio::test]
async fn on_the_path_an_upgrade_gives_the_root_step_its_place_and_its_calls() {
    let current = block_of(URL, &"33".repeat(32), CERT, KEY);
    let u = upgraded("v2.30.0", "v2.31.0", Some(&current), |f| {
        *f.mark_check.lock().unwrap() = true;
    })
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(u.envs.len(), 2, "{:#?}", u.envs);
    assert!(u.envs[0].ends_with(&current), "{}", u.envs[0]);
    assert!(u.envs[1].ends_with(&upstream_block()), "{}", u.envs[1]);
    let up = update_cmd("v2.31.0");
    in_order(
        &u.calls,
        &[
            "instance/instance.env",
            up.as_str(),
            "sh /etc/tehas /etc/tehas/upstream",
            "install -d -m 700 -o root -g root /etc/tehas/upstream/tehas",
            "cp -a -- /etc/tehas/upstream/tehas /etc/tehas/upstream-kept/",
            "client.pem as root:root mode 0644",
            "client.key as root:root mode 0600",
            "mktemp -d /root/tehas-plugins.",
            &format!("sh {WORK} /root /"),
            &format!("a{WORK}/tehas-v2.31.0-linux-x86_64.tar.gz as root:root mode 0600"),
            &format!("sh {WORK} tehas-v2.31.0-linux-x86_64.tar.gz tehas-v2.31.0"),
            "bootstrap.sh plugins tehas",
            &format!("rm -rf -- {WORK}"),
            "instance/instance.env",
            "/bin/tehas setup ",
        ],
    );
    assert_eq!(
        root_step_calls(&u.calls),
        root_step_of("v2.31.0", &options_of(URL, &pins(), CERT, KEY), REPO_ON)
    );
    // The release is checked here before anything of the step: industry
    // checks the tarball in process, against the vendored key, and takes
    // the installer out of the checked bytes. No minisign of a loose
    // installer runs, and the check is said after the download.
    assert!(
        !u.calls.iter().any(|c| c.starts_with("minisign")),
        "{:#?}",
        u.calls
    );
    let download = u
        .said
        .iter()
        .position(|l| l == "download tehas v2.31.0 from tehas-app/tehas-factory")
        .expect("the download said");
    assert!(
        u.said
            .iter()
            .position(|l| l == "check the tarball of tehas v2.31.0")
            .is_some_and(|c| download < c),
        "{:#?}",
        u.said
    );
    // The check stands before the root step touches the machine: the
    // first call that changes it is the push of the client's certificate,
    // and the check is said while the run is still on its own folder.
    assert!(
        at(&u.calls, "said: check the tarball of tehas v2.31.0")
            < at(&u.calls, "client.pem as root:root mode 0644"),
        "the check holds before the machine is touched: {:#?}",
        u.calls
    );
    // The release's installer is not run on an upgrade, nor anything from
    // the place a factory's user can write.
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains("/root/tehas-release") || c.contains("/install --version")),
        "{:#?}",
        u.calls
    );
}

/// Each change the root step is for gives the plugins call the four new
/// values, while the push before the update carries what the factory runs
/// on: a change of pins, of the address, and of the client's paths. What
/// was the fourth case, a move onto the path from no lines, is no run the
/// root step is for any more: no upgrade carries a factory that ran plain
/// over to the gateway, and that crossing stands refused before the bump
/// by `a_plain_factory_that_names_the_pair_is_refused_before_the_bump_and_keeps_running`
/// (tehas-app/tehas-industry#2907).
#[tokio::test]
async fn the_root_step_gives_each_change_of_the_upstream_to_the_units() {
    let new = options_of(URL, &pins(), CERT, KEY);
    let cases = [
        ("pins", Some(block_of(URL, &"44".repeat(32), CERT, KEY))),
        (
            "address",
            Some(block_of("https://old.example.org:8481", &pins(), CERT, KEY)),
        ),
        (
            "client paths",
            Some(block_of(
                URL,
                &pins(),
                "/etc/tehas/upstream/old/client.pem",
                "/etc/tehas/upstream/old/client.key",
            )),
        ),
    ];
    for (case, current) in cases {
        let u = upgraded("v2.30.0", "v2.31.0", current.as_deref(), |_| {}).await;
        assert_eq!(u.code, 0, "{}", u.e);
        match current.as_deref() {
            Some(block) => assert!(u.envs[0].ends_with(block), "{case}: {}", u.envs[0]),
            None => unreachable!(),
        }
        assert!(
            u.envs[1].ends_with(&upstream_block()),
            "{case}: {}",
            u.envs[1]
        );
        assert_eq!(
            root_step_calls(&u.calls),
            root_step_of("v2.31.0", &new, REPO_ON),
            "{case}"
        );
    }
}

/// Leaving the path for a 2.1 release that does not take the upstream: the
/// root step runs the plain plugins call, which renders no upstream line,
/// and the client's files are removed only after it succeeded, with
/// instance.env's new text, which has no line.
#[tokio::test]
async fn leaving_the_path_for_an_older_release_runs_plain_plugins_then_removes_the_files() {
    let to = "v2.1.0-beta.2";
    let u =
        upgraded_with_the_pair_taken_out("v2.30.0", to, Some(&upstream_block()), |_| {}, |_| {})
            .await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(root_step_calls(&u.calls), root_step_of(to, "", ""));
    let plugins = at(&u.calls, "bootstrap.sh plugins tehas");
    let removed = at(&u.calls, ": rm -f -- /etc/tehas/upstream/tehas/client.pem");
    let update = at(&u.calls, &update_cmd(to));
    assert!(update < plugins && plugins < removed, "{:#?}", u.calls);
    for env in &u.envs {
        assert!(!env.contains("TEHAS_ADAPTER_UPSTREAM"), "{env}");
    }
    assert!(
        !u.calls.iter().any(|c| c.contains("--upstream")),
        "{:#?}",
        u.calls
    );
}

/// With the word open, an upgrade of a factory never on the path, to a
/// release whose plugins part takes no upstream, runs the root step too: the
/// plain plugins call, with no upstream option, and the machine's
/// instance.env is not read. With the word closed nothing is downloaded, no work directory is
/// made and no plugins call runs, as before.
#[tokio::test]
async fn never_on_the_path_an_upgrade_runs_plain_plugins_only_with_the_word_open() {
    let to = "v2.1.0-beta.2";
    let u = upgraded_no_pair("v2.0.0", to, None, |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(root_step_calls(&u.calls), root_step_of(to, "", ""));
    // No cat of the machine's instance.env, and no cat of a key file: the
    // in-process check holds the key the binary carries.
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains("--upstream") || c.contains("cat -- ")),
        "{:#?}",
        u.calls
    );
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    publish(&f, "v2.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    assert!(
        !calls.iter().any(|c| c.contains("mktemp")
            || c.contains("bootstrap.sh")
            || c.starts_with("minisign")
            || c.contains("cat -- ")),
        "{calls:#?}"
    );
}

/// A resumed upgrade (the machine at the tag, the upgrade's drain still
/// on) that leaves the path for a release that takes no upstream, as after a
/// first run whose root step failed, runs the plain plugins call before
/// it removes the client's files: whether root runs is not read from the
/// machine's instance.env.
#[tokio::test]
async fn a_resumed_upgrade_leaving_the_path_runs_plain_plugins_before_the_files_go() {
    let to = "v2.1.0-beta.2";
    let f = upgradable(to, to);
    f.drain_note("upgrade");
    publish(&f, to);
    let u = upgraded_no_pair_on(f, to, Some(&upstream_block())).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(root_step_calls(&u.calls), root_step_of(to, "", ""));
    let plugins = at(&u.calls, "bootstrap.sh plugins tehas");
    let removed = at(&u.calls, ": rm -f -- /etc/tehas/upstream/tehas/client.pem");
    assert!(plugins < removed, "{:#?}", u.calls);
    assert!(
        !u.calls.iter().any(|c| c.contains("--upstream")),
        "{:#?}",
        u.calls
    );
}

/// A resumed upgrade that stays on the path runs the root step with the
/// four options.
#[tokio::test]
async fn a_resumed_upgrade_on_the_path_runs_the_root_step_with_the_four_options() {
    let f = upgradable("v2.31.0", "v2.31.0");
    f.drain_note("upgrade");
    publish(&f, "v2.31.0");
    let u = upgraded_on(f, "v2.31.0", Some(&upstream_block())).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(
        root_step_calls(&u.calls),
        root_step_of("v2.31.0", &options_of(URL, &pins(), CERT, KEY), REPO_ON)
    );
}

use crate::upstream_push::kit_tag;

/// At the kit's tag the plugins call is given the four options.
#[tokio::test]
async fn at_the_kit_s_tag_the_plugins_call_takes_the_four_options() {
    let kit = kit_tag();
    let u = upgraded("v2.0.0", kit, Some(&upstream_block()), |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(
        root_step_calls(&u.calls),
        root_step_of(kit, &options_of(URL, &pins(), CERT, KEY), REPO_ON)
    );
}

/// [`upgraded`] for a factory that did not ask for the adapter upstream:
/// the settings beside a named listener name neither `adapter_client_cert`
/// nor `adapter_client_key`, the opt-out of the path (its machine's
/// `instance.env` ends in `current` when given, after `set` has prepared
/// the fake). Everything else is [`upgraded`]'s own.
async fn upgraded_no_pair(
    from: &str,
    to: &str,
    current: Option<&str>,
    set: impl Fn(&Fake),
) -> Upgraded {
    let f = upgradable(from, to);
    publish(&f, to);
    set(&f);
    upgraded_no_pair_on(f, to, current).await
}

/// [`upgraded_no_pair`] on `f`, whose release of `to` is published already.
async fn upgraded_no_pair_on(f: Fake, to: &str, current: Option<&str>) -> Upgraded {
    let mut d = Dirs::release(to);
    beside_a_listener(&mut d, Some("gw.example.org"));
    let a = d.settings.factories.get_mut("a").unwrap();
    a.adapter_client_cert = None;
    a.adapter_client_key = None;
    *f.words.lock().unwrap() = Some(upstream_open());
    if let Some(block) = current {
        runs_on(&f, block);
    }
    let (r, said) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    Upgraded {
        code,
        e,
        envs: pushed_envs(&f),
        pushed: f
            .port()
            .pushed()
            .into_iter()
            .chain(f.port().bodies())
            .map(|(_, to, bytes)| (to.as_str().to_owned(), bytes))
            .collect(),
        calls: f.calls(),
        said,
        cred_calls: f.cred_calls.lock().unwrap().clone(),
        key: key_at_end(&f),
        marked: upgrade_marked(&f, "a").unwrap(),
        d,
    }
}

/// The push asks the factory's own settings alone: a factory that names
/// neither `adapter_client_cert` nor `adapter_client_key` takes nothing of
/// the upstream, whatever its release or the gateway beside it, and the
/// App key path is its own. With one of the two named it asked, and the
/// refusal is by name: the missing part, never some of the four lines and
/// never a fall back while only half the pair is named.
#[test]
fn a_factory_that_names_neither_pair_part_takes_nothing_of_the_upstream() {
    let mut named = Dirs::release("v2.31.0");
    beside_a_listener(&mut named, Some("gw.example.org"));
    {
        let a = named.settings.factories.get_mut("a").unwrap();
        a.adapter_client_cert = None;
        a.adapter_client_key = None;
    }
    let a = &named.settings.factories["a"];
    for release in [kit_tag(), "v2.31.0"] {
        for words in [upstream_open(), factory_api::kit_words()] {
            let r = provision::create::upstream_push(&named.settings, a, &words, release);
            assert!(r.as_ref().is_ok_and(|u| u.is_none()), "{release}: {r:?}");
        }
    }
    // No upstream to give at all, with no gateway and no listener: the
    // factory that named neither part is asked for nothing either.
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, None);
    {
        let a = d.settings.factories.get_mut("a").unwrap();
        a.adapter_client_cert = None;
        a.adapter_client_key = None;
    }
    d.settings.gateway = None;
    let a = &d.settings.factories["a"];
    let r = provision::create::upstream_push(&d.settings, a, &upstream_open(), "v2.31.0");
    assert!(r.as_ref().is_ok_and(|u| u.is_none()), "{r:?}");
}

/// One part of the pair named is the factory asking for the path: the push
/// is refused BY NAME, the missing part named beside the factory's own
/// name, and no upstream lines are given with it. The mirror case too:
/// the key without the certificate.
#[test]
fn a_factory_that_names_one_part_of_the_pair_is_refused_by_name() {
    for (half, missing) in [
        ("adapter_client_cert", "adapter_client_key"),
        ("adapter_client_key", "adapter_client_cert"),
    ] {
        let mut d = Dirs::release("v2.31.0");
        beside_a_listener(&mut d, Some("gw.example.org"));
        {
            let a = d.settings.factories.get_mut("a").unwrap();
            if half == "adapter_client_cert" {
                a.adapter_client_key = None;
            } else {
                a.adapter_client_cert = None;
            }
        }
        let a = &d.settings.factories["a"];
        let e = provision::create::upstream_push(&d.settings, a, &upstream_open(), "v2.31.0")
            .unwrap_err();
        assert!(e.starts_with("a: "), "{half}: {e}");
        assert!(
            e.contains(missing) && e.contains("is not set"),
            "the refusal names the missing {missing} while only {half} is set: {e}"
        );
    }
}

/// A factory that names both parts of the pair at a release at or past the
/// kit's keeps today's behavior byte for byte: both pushes of the upgrade
/// write the four lines, the client's certificate and key go on the
/// machine as root's, and the root step gives the plugins call the four
/// options and the repository.
#[tokio::test]
async fn a_factory_that_names_both_pair_parts_stays_on_the_path() {
    let kit = kit_tag();
    let u = upgraded("v2.0.0", kit, Some(&upstream_block()), |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert!(
        !u.envs[0].contains("TEHAS_ADAPTER_UPSTREAM"),
        "the release the factory ran does not take the lines: {}",
        u.envs[0]
    );
    assert!(u.envs[1].ends_with(&upstream_block()), "{}", u.envs[1]);
    assert_eq!(
        u.envs[1]
            .lines()
            .filter(|l| l.starts_with("TEHAS_ADAPTER_UPSTREAM"))
            .count(),
        4,
        "{}",
        u.envs[1]
    );
    let certs: Vec<&String> = u
        .pushed
        .iter()
        .map(|(to, _)| to)
        .filter(|to| to.contains("/etc/tehas/upstream/tehas/client."))
        .collect();
    assert_eq!(
        certs,
        vec![&CERT.to_owned(), &KEY.to_owned()],
        "the pair goes on the machine, as root's: {:#?}",
        u.pushed
    );
    assert_eq!(
        root_step_calls(&u.calls),
        root_step_of(kit, &options_of(URL, &pins(), CERT, KEY), REPO_ON)
    );
    assert!(!setup_of(&u.calls).contains("--app-"), "{:#?}", u.calls);
}

/// An upgrade from 2.0, whose `factory.toml` names no pair, to a tag at or
/// past the kit's keeps the App key: nothing of it is taken away. The
/// pushes carry no upstream line, setup is given the key as on 2.0, and no
/// step removes it or the client files from the machine.
#[tokio::test]
async fn an_upgrade_from_two_point_zero_with_no_pair_keeps_the_app_key() {
    let kit = kit_tag();
    let u = upgraded_no_pair("v2.0.0", kit, None, |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    for env in &u.envs {
        assert!(
            !env.contains("TEHAS_ADAPTER_UPSTREAM"),
            "no upstream line is written: {env}"
        );
    }
    names_the_app_as_each_push_is_read(&u.envs, [OLD_APP_ID, ADAPTER_APP_ID]);
    assert!(
        setup_of(&u.calls)
            .ends_with("--app-key-file /home/tehas/.config/tehas/github-app.pem.setup"),
        "setup is given the App key: {}",
        setup_of(&u.calls)
    );
    assert!(
        !u.calls.iter().any(|c| {
            c.contains("rm -f") && (c.contains("github-app.pem ") || c.ends_with("github-app.pem"))
        }),
        "the App key itself is never taken away: {:#?}",
        u.calls
    );
    assert_eq!(
        root_step_calls(&u.calls),
        root_step_of(kit, " --upstream direct", REPO_ON)
    );
}

/// The plugins call of an upgrade to a tag at or past the kit's, for a
/// factory with no upstream: the call is made once, root's own, with
/// `--upstream direct` and the factory's repository, and none of the four
/// options of the path.
#[tokio::test]
async fn a_no_upstream_upgrade_takes_the_plugins_call_direct_and_the_repository() {
    let kit = kit_tag();
    let u = upgraded_no_pair("v2.0.0", kit, None, |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    let calls: Vec<&String> = u
        .calls
        .iter()
        .filter(|c| c.contains("bootstrap.sh plugins tehas"))
        .collect();
    assert_eq!(calls.len(), 1, "the call is made once: {:#?}", u.calls);
    assert_eq!(
        root_step_calls(&u.calls),
        root_step_of(kit, " --upstream direct", REPO_ON)
    );
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains("--upstream-spki") || c.contains("--upstream-cert")),
        "none of the four options: {:#?}",
        u.calls
    );
    assert!(
        !u.pushed
            .iter()
            .any(|(to, _)| to.contains("/etc/tehas/upstream/")),
        "no client file is pushed: {:#?}",
        u.pushed
    );
}

/// A factory a previous release moved onto the path, whose machine still
/// carries the four lines and whose settings no longer name the pair,
/// comes back whole on its next upgrade: the App key is pushed and given
/// to setup, the four lines are gone from both pushes, the client's files
/// are removed from the machine, and the plugins call is made once with
/// `--upstream direct` and the repository, so the factory takes its drop
/// ins and socket file out with the unit that names no upstream.
#[tokio::test]
async fn a_factory_whose_settings_dropped_the_pair_comes_back_whole_on_its_upgrade() {
    let block = upstream_block();
    let u = upgraded_no_pair("v2.30.0", "v2.31.0", Some(&block), |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(u.envs.len(), 2, "{:#?}", u.envs);
    for env in &u.envs {
        assert!(
            !env.contains("TEHAS_ADAPTER_UPSTREAM"),
            "the four lines are gone: {env}"
        );
    }
    assert!(
        setup_of(&u.calls)
            .ends_with("--app-key-file /home/tehas/.config/tehas/github-app.pem.setup"),
        "setup is given the App key: {}",
        setup_of(&u.calls)
    );
    assert!(
        u.pushed
            .iter()
            .any(|(to, _)| to.contains("github-app.pem.setup")),
        "the key is pushed: {:#?}",
        u.pushed
    );
    assert!(
        u.calls.iter().any(|c| {
            c.ends_with(": rm -f -- /etc/tehas/upstream/tehas/client.pem /etc/tehas/upstream/tehas/client.key /etc/tehas/upstream/tehas/.client.key.new")
        }),
        "the client's files are removed: {:#?}",
        u.calls
    );
    let calls: Vec<&String> = u
        .calls
        .iter()
        .filter(|c| c.contains("bootstrap.sh plugins tehas"))
        .collect();
    assert_eq!(calls.len(), 1, "the call is made once: {:#?}", u.calls);
    assert_eq!(
        root_step_calls(&u.calls),
        root_step_of("v2.31.0", " --upstream direct", REPO_ON)
    );
    let plugins_at = u
        .calls
        .iter()
        .position(|c| c.contains("bootstrap.sh plugins tehas"))
        .unwrap();
    let setup_at = u
        .calls
        .iter()
        .position(|c| c.contains("/bin/tehas setup "))
        .unwrap();
    assert!(
        plugins_at < setup_at,
        "the setup runs after the one plugins call, so the unit takes its drop ins and socket file out with it: {:#?}",
        u.calls
    );
}

/// An upgrade from 2.0 meets the same demand as the create: its machine
/// has no adapter-host unit yet to read a repository from, so the
/// plugins call of a release that takes the option is given the one the
/// HOST's settings of the factory name, and a factory whose settings
/// name none is refused with its name, the call unmade
/// (tehas-app/tehas-industry#2803, the refusal on the upgrade's way too).
#[tokio::test]
async fn an_upgrade_refuses_a_factory_that_names_no_repository() {
    let f = upgradable("v2.0.0", "v2.31.0");
    publish(&f, "v2.31.0");
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    d.settings.factories.get_mut("a").unwrap().repo.clear();
    *f.words.lock().unwrap() = Some(upstream_open());
    // The machine is asked its lines before the bump: it holds them, so
    // the refusal that comes is the one this law asks, not the read's.
    runs_on(&f, &upstream_block());
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("a: its settings name no TEHAS_REPO"), "{e}");
    assert!(
        e.contains("cannot be given the instance's repository"),
        "{e}"
    );
    assert!(!f.ran("bootstrap.sh plugins"), "no plugins call was made");
}

/// Before the first release that takes the upstream the plugins call is
/// never given an upstream option, which an older plugins slice refuses
/// with 64: leaving the path for it runs plain plugins.
#[tokio::test]
async fn before_the_kit_s_tag_the_plugins_call_takes_no_upstream_option() {
    let kit = kit_tag();
    let before = "v2.1.0-alpha.1";
    let u = upgraded_no_pair(kit, before, Some(&upstream_block()), |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(root_step_calls(&u.calls), root_step_of(before, "", ""));
    assert!(
        !u.calls.iter().any(|c| c.contains("--upstream")),
        "{:#?}",
        u.calls
    );
}

/// The factory ended its upgrade whole: no root step, the App key given to
/// setup, and the upgrade's drain taken off.
fn moved_with_no_root_step(u: &Upgraded, case: &str) {
    assert_eq!(u.code, 0, "{case}: {}", u.e);
    assert_eq!(
        root_step_calls(&u.calls),
        Vec::<String>::new(),
        "{case}: the release has no plugins part"
    );
    assert!(
        setup_of(&u.calls)
            .ends_with("--app-key-file /home/tehas/.config/tehas/github-app.pem.setup"),
        "{case}: {}",
        setup_of(&u.calls)
    );
    assert!(
        u.calls.iter().any(|c| c.contains("limit clear")),
        "{case}: the factory is undrained: {:#?}",
        u.calls
    );
}

/// A tehas 2.0 release has no `plugins` part, and its `bootstrap.sh` ends a
/// call of it with 64: the way back from 2.1, and a move within 2.0, run no
/// root step.
#[tokio::test]
async fn a_move_to_a_2_0_release_runs_no_root_step() {
    for (from, to) in [
        ("v2.1.0", "v2.0.1"),
        ("v2.1.0-rc.3", "v2.0.1"),
        ("v2.1.0-beta.6", "v2.0.1"),
        ("v2.0.0", "v2.0.1"),
    ] {
        let u = upgraded_no_pair(from, to, None, |_| {}).await;
        moved_with_no_root_step(&u, &format!("{from} to {to}"));
    }
}

/// A factory an earlier run moved to 2.0.1 and left drained at the refused
/// root step: the same upgrade run again finishes it.
#[tokio::test]
async fn the_retry_of_a_move_to_2_0_that_stopped_at_the_root_step_finishes_it() {
    let f = upgradable("v2.0.1", "v2.0.1");
    f.drain_note("upgrade");
    publish(&f, "v2.0.1");
    let u = upgraded_no_pair_on(f, "v2.0.1", None).await;
    moved_with_no_root_step(&u, "the retry");
    assert!(
        u.calls.iter().any(|c| c.contains(&update_cmd("v2.0.1"))),
        "{:#?}",
        u.calls
    );
}

/// The same retry by its whole command: with the tag the first run wrote
/// committed, `--tag v2.0.1` finishes it, also while a newer release is out.
#[tokio::test]
async fn the_retry_with_its_tag_stays_on_2_0_and_finishes_it() {
    let f = upgradable("v2.0.1", "v2.0.1");
    let behind = versions("v2.0.1", "v2.1.0", Some(true));
    f.answer("tehas@a status --json", &[behind]);
    f.drain_note("upgrade");
    publish(&f, "v2.0.1");
    *f.words.lock().unwrap() = Some(upstream_open());
    let d = Dirs::release("v2.0.1");
    let (r, _) = run_tag(&f, &d, "v2.0.1").await;
    assert_eq!(outcome(r), (0, String::new()));
    assert_eq!(root_step_calls(&f.calls()), Vec::<String>::new());
    assert!(f.ran("tehas@a limit clear"), "{:#?}", f.calls());
}

/// Up from 2.0, and from one 2.1 release to a later one, the plugins call
/// is the one the release the factory moves to takes, whatever the kit's
/// own tag is.
#[tokio::test]
async fn a_move_to_any_release_that_takes_the_upstream_gives_the_direct_option() {
    for (from, to) in [
        ("v2.0.1", "v2.1.0"),
        ("v2.0.1", "v2.1.0-rc.2"),
        ("v2.1.0-rc.1", "v2.1.0-rc.2"),
        ("v2.1.0-rc.3", "v2.1.0"),
        ("v2.1.0", "v2.1.1"),
    ] {
        let u = upgraded_no_pair(from, to, None, |_| {}).await;
        assert_eq!(u.code, 0, "{from} to {to}: {}", u.e);
        assert_eq!(
            root_step_calls(&u.calls),
            root_step_of(to, " --upstream direct", REPO_ON),
            "{from} to {to}"
        );
    }
}

/// A factory that lost its App key to the path gets it back before `tehas
/// update` from every release that takes the upstream, and not only from
/// one at or past the vendored kit's tag, which moves with each release
/// (tehas-app/tehas-industry#2841).
#[tokio::test]
async fn the_app_key_goes_up_before_the_update_from_every_release_that_takes_the_upstream() {
    for (from, to) in [
        ("v2.1.0-beta.3", "v2.1.0"),
        ("v2.1.0-beta.6", "v2.1.0"),
        ("v2.1.0-rc.1", "v2.1.0-rc.3"),
        ("v2.1.0-rc.2", "v2.1.0"),
        ("v2.1.0", "v2.1.1"),
        ("v2.1.0-rc.2", "v2.0.1"),
    ] {
        let u = upgraded_with_the_pair_taken_out(
            from,
            to,
            Some(&upstream_block()),
            |f| update_wants_the_app_key(f, to),
            |_| {},
        )
        .await;
        assert_eq!(u.code, 0, "{from} to {to}: {}", u.e);
    }
}

/// What `tehas update --to <to>` of a 2.2 release does on a machine, by the
/// update of the vendored kit: before anything moves it refuses with 78 a
/// target below v2.2 while the instance it reads names an upstream, and it
/// ends 78 for want of a token when that instance names none and the App
/// key is not there. It reads the machine's own files, as the update does.
fn update_of_two_point_two(f: &Fake, to: &str) {
    let up = update_cmd(to);
    let key = GuestPath::new(APP_KEY).unwrap();
    let env = GuestPath::new(INSTANCE_ENV).unwrap();
    let below = !provision::create::at_or_past(to, "v2.2.0-alpha.1");
    f.port().guest(move |_, run, _, files| {
        let update = run.cmd.program() == "bash" && run.cmd.args().join(" ").contains(&up);
        let names = files.get(&env).is_some_and(|text| {
            String::from_utf8_lossy(text)
                .lines()
                .filter_map(|l| l.strip_prefix("TEHAS_ADAPTER_UPSTREAM="))
                .any(|v| v.trim_matches('"') != "direct")
        });
        let refused = (below && names) || (!names && !files.contains_key(&key));
        update.then(|| ran(if refused { 78 } else { 0 }, b""))
    });
}

/// The 2.2 line keeps the way back from the path (tehas-app/tehas-industry#2841).
/// A factory that v2.1.0-rc.1 put on the gateway comes to a 2.2 release, and
/// one that a 2.2 release runs on the path comes off it, within 2.2 or back
/// to 2.1, once its settings name neither half of the pair: the App key goes
/// up before the update, the instance pushed under it names no upstream, and
/// the update of each release passes.
#[tokio::test]
async fn the_two_point_two_line_gives_the_app_key_back_before_the_update() {
    for (from, to) in [
        ("v2.1.0-rc.1", "v2.2.0-beta.3"),
        ("v2.1.8", "v2.2.0-beta.3"),
        ("v2.2.0-beta.3", "v2.2.0-beta.4"),
        ("v2.2.0-beta.3", "v2.1.8"),
    ] {
        let two_two = provision::create::at_or_past(from, "v2.2.0-alpha.1");
        let u = upgraded_with_the_pair_taken_out(
            from,
            to,
            Some(&upstream_block()),
            |f| match two_two {
                true => update_of_two_point_two(f, to),
                false => update_wants_the_app_key(f, to),
            },
            |_| {},
        )
        .await;
        assert_eq!(u.code, 0, "{from} to {to}: {}", u.e);
        let up = update_cmd(to);
        let at = u.calls.iter().position(|c| c.contains(&up)).unwrap();
        let key = format!("{APP_KEY} as tehas:tehas mode 0600");
        assert!(
            u.calls[..at].iter().any(|c| c.ends_with(&key)),
            "{from} to {to}: the App key goes up before tehas update: {:#?}",
            u.calls
        );
        // Again after the update only on the way back below 2.2: the other
        // releases read the key where that update left it.
        let again = u.calls[at..].iter().any(|c| c.ends_with(&key));
        let back = !provision::create::at_or_past(to, "v2.2.0-alpha.1");
        assert_eq!(again, back, "{from} to {to}: {:#?}", &u.calls[at..]);
        assert!(
            !u.envs[0].contains("TEHAS_ADAPTER_UPSTREAM"),
            "{from} to {to}: {}",
            u.envs[0]
        );
    }
}

/// What stands at the App key's 2.1 place on factory `a`'s machine now.
fn key_at_end(f: &Fake) -> Option<Vec<u8>> {
    f.port()
        .files(&a())
        .get(&GuestPath::new(APP_KEY).unwrap())
        .cloned()
}

/// The release a factory of the 2.2 line runs, for the laws of its way
/// back to 2.1.
const ON_TWO_TWO: &str = "v2.2.0-rc.1";
/// The 2.1 tag of that way back.
const BACK_TO_TWO_ONE: &str = "v2.1.8";

/// An update of a 2.2 release back below the 2.2 line that switches the
/// machine and leaves no file under the App key's 2.1 name, as an update
/// that carried the key to a name of its own would. Made up for the law.
fn update_takes_the_key_away(f: &Fake, to: &str) {
    let up = update_cmd(to);
    let key = GuestPath::new(APP_KEY).unwrap();
    f.port().guest(move |_, run, _, files| {
        let update = run.cmd.program() == "bash" && run.cmd.args().join(" ").contains(&up);
        update.then(|| {
            files.remove(&key);
            ran(0, b"")
        })
    });
}

/// The way back of a factory that ran behind the gateway on 2.2 to its 2.1
/// tag (tehas-app/tehas-industry#3191): whatever the update did with the
/// file, the key of the adapter's app stands where 2.1 reads it, under its
/// 2.1 name, pushed again after the update and before the install, and the
/// way back ends at the 2.1 tag.
#[tokio::test]
async fn the_way_back_from_the_gateway_leaves_the_key_where_two_one_reads_it() {
    let u = upgraded_with_the_pair_taken_out(
        ON_TWO_TWO,
        BACK_TO_TWO_ONE,
        Some(&upstream_block()),
        |f| update_takes_the_key_away(f, BACK_TO_TWO_ONE),
        |_| {},
    )
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert!(
        u.key.as_ref().is_some_and(|k| !k.is_empty()),
        "the key stands at {APP_KEY}: {:#?}",
        u.calls
    );
    let up = update_cmd(BACK_TO_TWO_ONE);
    let update = u.calls.iter().position(|c| c.contains(&up)).unwrap();
    let setup = u
        .calls
        .iter()
        .rposition(|c| c.contains("/bin/tehas setup "))
        .unwrap();
    let key = format!("{APP_KEY} as tehas:tehas mode 0600");
    assert!(
        u.calls[update..setup].iter().any(|c| c.ends_with(&key)),
        "the key goes up after the update and before the install: {:#?}",
        u.calls
    );
    let gone = common::key_removal();
    assert!(!u.calls.iter().any(|c| c.contains(&gone)), "{:#?}", u.calls);
}

/// After the update of a way back whose second push of the key did not go
/// up: the factory stays drained under the upgrade's mark, and neither the
/// install nor a unit of the older release starts.
fn stopped_at_the_key(calls: &[String], to: &str) {
    let update = *at_each(calls, &update_cmd(to))
        .last()
        .expect("the update ran");
    for never in [
        "/bin/tehas setup",
        "systemctl",
        "tehas@a limit clear",
        "port clear note a Drain",
    ] {
        assert!(
            !calls[update..].iter().any(|c| c.contains(never)),
            "{never} after the update: {calls:#?}"
        );
    }
}

/// The push of the key after the update fails (tehas-app/tehas-industry#3191):
/// the command stops with its reason, keeps the drain and the mark, and
/// starts no unit of the older release, which would find no key.
#[tokio::test]
async fn a_way_back_whose_key_does_not_go_up_after_the_update_stays_drained() {
    let way_back = async |fails_after: Option<usize>| {
        upgraded_with_the_pair_taken_out(
            ON_TWO_TWO,
            BACK_TO_TWO_ONE,
            Some(&upstream_block()),
            |f| {
                update_takes_the_key_away(f, BACK_TO_TWO_ONE);
                if let Some(n) = fails_after {
                    f.port().fail(
                        Op::Put,
                        Times::Nth(n),
                        Fault::Refused(Refusal::Invalid, Said::new("the disk is full")),
                    );
                }
            },
            |_| {},
        )
        .await
    };
    // The puts before the update, as a run that works makes them: the next
    // one is the key's.
    let works = way_back(None).await;
    assert_eq!(works.code, 0, "{}", works.e);
    let update = at_each(&works.calls, &update_cmd(BACK_TO_TWO_ONE))[0];
    let before = at_each(&works.calls[..update], "port put ").len();

    let u = way_back(Some(before)).await;
    assert_eq!(u.code, 1, "{}", u.e);
    assert!(
        u.e.contains("push the app's key under the name the older release reads"),
        "{}",
        u.e
    );
    assert!(u.e.contains("the disk is full"), "{}", u.e);
    assert!(
        u.e.contains("the factory stays drained until an upgrade succeeds"),
        "{}",
        u.e
    );
    stopped_at_the_key(&u.calls, BACK_TO_TWO_ONE);
    assert!(u.marked);
    assert_eq!(u.key, None);
}

/// The upgrade of a way back gives the key three times, before the update,
/// after it and to the setup, each time whole and byte for byte. In all that
/// time no file of the host's temporary folder holds a part of it, nor does
/// one once the run is over, and no file that holds it is pushed.
#[tokio::test]
async fn an_upgrade_keeps_the_app_key_out_of_every_file_here() {
    if !common::alone("lifecycle::an_upgrade_keeps_the_app_key_out_of_every_file_here") {
        return;
    }
    const PEM: &str = include_str!("../../fixtures/test-app-key.pem");
    let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
    update_takes_the_key_away(&f, BACK_TO_TWO_ONE);
    let own = d.repo.parent().unwrap();
    let looks = common::look_for_key(f.port(), own, PEM);
    // Each step is said before it runs, the pushes before the update too.
    let (mut said, mut staged) = (Vec::new(), Vec::new());
    let how = (false, Some(BACK_TO_TWO_ONE), Some(0));
    let r = run_saying(&f, &d, how, || NOW, &mut |l: &str| {
        let found = common::files_with_key(&std::env::temp_dir(), own, PEM);
        staged.extend(found.into_iter().map(|at| format!("{at}, at {l}")));
        said.push(l.to_owned());
    })
    .await;
    let (code, e) = outcome(r);
    assert_eq!(code, 0, "{e}");
    let said_at = |what: &str| said.iter().position(|l| l == what);
    let first = said_at("push the app's key");
    let after = said_at("push the app's key under the name the older release reads");
    assert!(first.is_some() && first < after, "{said:#?}");
    assert!(staged.is_empty(), "the key is in {staged:#?}");
    let (all, with_key, found) = looks.lock().unwrap().clone();
    assert!(found.is_empty(), "the key is in {found:#?}");
    let left = common::files_with_key(&std::env::temp_dir(), own, PEM);
    assert!(left.is_empty(), "the key is left in {left:#?}");
    for (_, to, body) in f.port().pushed() {
        let to = to.as_str();
        assert!(!common::holds_key(&body, PEM), "pushed from a file: {to}");
    }
    let put: Vec<_> = f
        .port()
        .bodies()
        .into_iter()
        .map(|(_, to, body)| (to.as_str().to_owned(), body))
        .filter(|(to, _)| to.starts_with(APP_KEY))
        .collect();
    let whole = |to: &str| (to.to_owned(), PEM.as_bytes().to_vec());
    let want = [
        whole(APP_KEY),
        whole(APP_KEY),
        whole(&format!("{APP_KEY}.setup")),
    ];
    assert!(put == want, "each put is the whole key and nothing more");
    assert!(all > with_key && with_key > 0, "{all} looks, {with_key}");
    let shown = format!("{said:?} {:?} {:?}", f.calls(), f.port().calls());
    assert!(
        !common::holds_key(shown.as_bytes(), PEM),
        "the key is shown"
    );
}

/// An upgrade on the adapter upstream's path gives the machine the factory's
/// tokens twice, before the update and in the install after it, and the
/// client's key in that install, each whole. In all that time no file of the
/// host's temporary folder holds a part of either, nor does one once the run
/// is over, no file that holds one is pushed, and nothing shows one.
#[tokio::test]
async fn an_upgrade_keeps_the_tokens_and_the_client_key_out_of_every_file_here() {
    if !common::alone(
        "lifecycle::an_upgrade_keeps_the_tokens_and_the_client_key_out_of_every_file_here",
    ) {
        return;
    }
    let f = upgradable("v2.30.0", "v2.31.0");
    publish(&f, "v2.31.0");
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    *f.words.lock().unwrap() = Some(upstream_open());
    runs_on(&f, &upstream_block());
    let layer = d.secrets.join("a.env");
    let token = format!("TEHAS_MODEL_KEY_MAIN={}\n", common::TOKEN);
    let held = std::fs::read_to_string(&layer).unwrap();
    std::fs::write(&layer, format!("{held}{token}")).unwrap();
    let own = d.repo.parent().unwrap();
    let keys = [common::TOKEN, common::CLIENT_KEY_PEM];
    let looks = keys.map(|key| common::look_for_key(f.port(), own, key));
    // Each step is said before it runs, the pushes before the update too.
    let (mut said, mut staged) = (Vec::new(), Vec::new());
    let how = (false, None, Some(0));
    let r = run_saying(&f, &d, how, || NOW, &mut |l: &str| {
        for key in keys {
            let found = common::files_with_key(&std::env::temp_dir(), own, key);
            staged.extend(found.into_iter().map(|at| format!("{at}, at {l}")));
        }
        said.push(l.to_owned());
    })
    .await;
    let (code, e) = outcome(r);
    assert_eq!(code, 0, "{e}");
    assert!(staged.is_empty(), "one is in {staged:#?}");
    let shown = format!("{said:?} {:?} {:?}", f.calls(), f.port().calls());
    for ((key, looks), (to, times)) in keys
        .into_iter()
        .zip(looks)
        .zip([("/home/tehas/.config/tehas/env", 2), (KEY, 1)])
    {
        let (all, with_key, found) = looks.lock().unwrap().clone();
        assert!(found.is_empty(), "{to} is in {found:#?}");
        assert!(all > with_key && with_key > 0, "{to}: {all}, {with_key}");
        let left = common::files_with_key(&std::env::temp_dir(), own, key);
        assert!(left.is_empty(), "{to} is left in {left:#?}");
        for (_, at, body) in f.port().pushed() {
            assert!(!common::holds_key(&body, key), "pushed from a file: {at:?}");
        }
        let put: Vec<_> = f
            .port()
            .bodies()
            .into_iter()
            .filter(|(_, at, _)| at.as_str() == to)
            .map(|(_, _, body)| String::from_utf8(body).unwrap())
            .collect();
        assert_eq!(put.len(), times, "{to}");
        let line = if key == common::TOKEN { &token } else { key };
        assert!(put.iter().all(|b| b.contains(line)), "{to} is not whole");
        assert!(!common::holds_key(shown.as_bytes(), key), "{to} is shown");
    }
}

/// A runner that takes each step of a machine and looks meanwhile, through the
/// whole temporary folder, for the key it is given.
#[derive(Default)]
struct Looks(Mutex<Vec<Look>>);

/// A line asked, what it was given, and the files that held the key then.
type Look = (String, Vec<u8>, Vec<String>);

impl Runner for Looks {
    fn machines(&self) -> impl Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let pem = std::str::from_utf8(stdin).unwrap();
        // The real temporary folder: a file with the key would be made there.
        let found = common::files_with_key(&std::env::temp_dir(), Path::new(""), pem);
        let line = format!("{program} {}", args.join(" "));
        self.0.lock().unwrap().push((line, stdin.to_vec(), found));
        Ok(out(0, "", ""))
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        panic!("only the key is put: {program} {args:?}")
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        panic!("only the key is put: {program} {args:?}")
    }
}

/// While the machine takes a key that is put back, no file here holds it: it
/// is on the standard input of the one line that is asked, and nowhere else in
/// it.
#[test]
fn a_key_put_back_is_in_no_file_here_while_the_machine_takes_it() {
    if !common::alone("lifecycle::a_key_put_back_is_in_no_file_here_while_the_machine_takes_it") {
        return;
    }
    const PEM: &str = include_str!("../../fixtures/test-app-key.pem");
    let m = provision::create::Machine {
        name: "a",
        user: "tehas",
        image: "images:ubuntu/24.04",
        cpus: 4,
        memory_gib: 8,
    };
    let (looks, mut said) = (Looks::default(), Vec::new());
    provision::create::put_app_key_back(&looks, &m, PEM, &mut |l: &str| said.push(l.to_owned()))
        .unwrap();
    let asked = looks.0.lock().unwrap();
    let [(line, stdin, found)] = asked.as_slice() else {
        panic!("one line is asked, not {}", asked.len());
    };
    assert!(found.is_empty(), "the key is in {found:#?}");
    assert!(stdin == PEM.as_bytes(), "it is given whole");
    let shown = format!("{line} {said:?}");
    assert!(
        !common::holds_key(shown.as_bytes(), PEM),
        "the key is shown"
    );
    let end = format!(" put {APP_KEY} 0600 {}", PEM.len());
    assert!(line.ends_with(&end), "{line}");
}

/// A machine that refuses the key keeps the one it had, whole, before the
/// update of a way back and after it, and no word of the run holds the key.
#[tokio::test]
async fn a_machine_that_refuses_the_app_key_keeps_the_one_it_had() {
    const PEM: &str = include_str!("../../fixtures/test-app-key.pem");
    // The tokens are the first put of the run.
    for nth in [0, 1] {
        let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
        let key = GuestPath::new(APP_KEY).unwrap();
        f.port().file(&a(), &key, b"the key it had\n");
        // The machine carries out a removal.
        f.port().guest(|_, run, _, files| {
            if run.cmd.program() == "rm" {
                files.retain(|p, _| !run.cmd.args().iter().any(|a| a == p.as_str()));
            }
            None
        });
        f.port().fail(
            Op::Put,
            Times::Nth(nth + 1),
            Fault::Refused(Refusal::Invalid, Said::new("the disk is full")),
        );
        let (r, said) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{nth}: {e}");
        assert!(e.contains("push the app's key"), "{nth}: {e}");
        assert!(e.contains("the disk is full"), "{nth}: {e}");
        let had: &[u8] = [b"the key it had\n", PEM.as_bytes()][nth];
        assert!(key_at_end(&f).as_deref() == Some(had), "{nth}: {e}");
        let shown = format!("{e} {said:?} {:?}", f.port().calls());
        assert!(!common::holds_key(shown.as_bytes(), PEM), "{nth}: shown");
    }
}

/// A run that holds no key of the adapter's app pushes no empty one after the
/// update of a way back: it stops with its reason. The pair is refused at
/// every target before v2.2 while the factory runs a later one, so an upgrade
/// does not come here without a key.
#[test]
fn an_empty_key_is_never_put_back() {
    let f = Fake::default();
    let m = provision::create::Machine {
        name: "a",
        user: "tehas",
        image: "images:ubuntu/24.04",
        cpus: 4,
        memory_gib: 8,
    };
    let e = provision::create::put_app_key_back(&f, &m, "", &mut quiet()).unwrap_err();
    assert!(
        e.contains("this run holds no key of the adapter's app"),
        "{e}"
    );
    assert!(f.port().calls().is_empty(), "{:#?}", f.port().calls());
}

// --- The reads of a way back come before the drain (#3190) ----

/// The script in which a factory of the 2.2 line says what an update would
/// do: it reads the list of the releases and changes nothing.
const UPDATE_CHECK: &str = "/tehas/current/bin/tehas update --check";

/// The factory's `tehas update --check` exits `code`, having printed `stdout`
/// and said `said`.
fn update_check(f: &Fake, code: i32, stdout: &str, said: &str) {
    let (stdout, said) = (stdout.to_owned(), said.to_owned());
    f.port().guest(move |_, run, _, _| {
        let check = run
            .cmd
            .args()
            .last()
            .is_some_and(|s| s.ends_with(UPDATE_CHECK));
        check.then(|| Ran {
            ended: Ended::Exit(code),
            stdout: stdout.clone().into_bytes(),
            said: said.clone(),
        })
    });
}

/// A factory at [`ON_TWO_TWO`] whose settings name no client pair, its
/// machine's `instance.env` ending in `env`, ready to go back to `to`.
fn before_the_way_back(env: &str, to: &str) -> (Fake, Dirs) {
    let f = upgradable(ON_TWO_TWO, to);
    publish(&f, to);
    let mut d = Dirs::release(ON_TWO_TWO);
    beside_a_listener(&mut d, Some("gw.example.org"));
    let a = d.settings.factories.get_mut("a").unwrap();
    (a.adapter_client_cert, a.adapter_client_key) = (None, None);
    *f.words.lock().unwrap() = Some(upstream_open());
    runs_on(&f, env);
    (f, d)
}

/// What a stopped way back must have left alone.
fn as_it_was(f: &Fake, d: &Dirs, toml: &[u8], env: &str, case: &str) {
    let calls = f.calls();
    for never in [
        "tehas@a drain",
        "limit clear",
        "port push",
        "port put",
        "set note",
        "clear note",
    ] {
        assert!(!f.ran_part(never), "{case}: {never}: {calls:#?}");
    }
    assert!(!f.ran_part(&update_head_to()), "{case}: {calls:#?}");
    let file = d.repo.join("factories/a/factory.toml");
    assert_eq!(std::fs::read(file).unwrap(), toml, "{case}: factory.toml");
    let on = &f.port().files(&a())[&GuestPath::new(INSTANCE_ENV).unwrap()];
    assert_eq!(
        String::from_utf8_lossy(on),
        format!("TEHAS_REPO=acme/a\n{env}"),
        "{case}: the factory's settings"
    );
}

/// A read that fails on the way back stops it while the factory runs as it
/// did: the token of the key it is to be given, and the factory's own read of
/// the releases, behind the gateway or not. Only a token that fails for a cause
/// that passes is waited for: a refused one, and the factory's own read, end the
/// run at once. The command says to run it again, and that run goes the whole way
/// (tehas-app/tehas-industry#3190).
#[tokio::test]
async fn a_way_back_whose_read_fails_leaves_the_factory_running_as_it_was() {
    let down = Outcome::Unavailable {
        why: tehas_ports::Passing::Server,
        sent: tehas_ports::Sent::No,
    };
    let unread = "release: could not list the releases of tehas-app/tehas-factory: upstream error";
    let token = |f: &Fake, o: &Outcome| *f.own_app.says.lock().unwrap() = Err(o.clone());
    type Broken<'a> = (&'a str, usize, &'a dyn Fn(&Fake));
    let broken: [Broken<'_>; 7] = [
        (
            "a token of the adapter's app for acme/a: the site is down",
            3,
            &|f| token(f, &down),
        ),
        (
            "for acme/a: the site will not take the assertion of the adapter's app",
            0,
            &|f| token(f, &Outcome::SignedOut),
        ),
        (
            "for acme/a: the adapter's app may not do what this road needs",
            0,
            &|f| token(f, &Outcome::Forbidden),
        ),
        ("for acme/a: the site does not know it", 0, &|f| {
            token(f, &Outcome::NotFound);
        }),
        ("no child stands", 0, &|f| {
            *f.own_app.shut.lock().unwrap() = Some("no child stands".to_owned());
        }),
        (unread, 0, &|f| update_check(f, 1, "", unread)),
        ("exit 127", 0, &|f| {
            update_check(f, 127, "", "no such file");
        }),
    ];
    let gateway = upstream_block();
    for env in [gateway.as_str(), "TEHAS_MAX_CYCLES=3\n"] {
        for (why, waits, set) in broken {
            for to in [BACK_TO_TWO_ONE, "v2.0.1"] {
                let case = format!("{to}, {why}, {env}");
                let (f, d) = before_the_way_back(env, to);
                let toml = std::fs::read(d.repo.join("factories/a/factory.toml")).unwrap();
                set(&f);
                let (r, _) = run_tag(&f, &d, to).await;
                let (code, e) = outcome(r);
                assert_eq!(code, 1, "{case}: {e}");
                assert_eq!(f.pauses().len(), waits, "the waits of {case}: {e}");
                for part in [
                    why,
                    "stops before its drain: this run changed nothing",
                    "Run the command again once the cause is gone",
                ] {
                    assert!(e.contains(part), "{case}: no {part:?} in {e}");
                }
                as_it_was(&f, &d, &toml, env, &case);
                assert_eq!(upgrade_marked(&f, "a"), Ok(false), "{case}");

                // The code host answers again.
                f.answer("tehas@a api --json", &[api(ON_TWO_TWO), api(to)]);
                f.answer(
                    "tehas@a limit --json",
                    &[no_limit(), no_limit(), no_limit(), a_drain()],
                );
                *f.own_app.says.lock().unwrap() = Ok(OWN_APP_LOGIN.to_owned());
                *f.own_app.shut.lock().unwrap() = None;
                update_check(&f, 3, "", "");
                let (r, _) = run_tag(&f, &d, to).await;
                assert_eq!(outcome(r), (0, String::new()), "{case}: the second run");
                assert!(f.ran("tehas@a limit clear"), "{case}");
            }
        }
    }
}

/// The reads come before the tag is written, the drain and the first push,
/// with the key the factory is about to be given.
#[tokio::test]
async fn a_way_back_reads_before_its_drain_and_its_first_push() {
    let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
    let (r, said) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
    assert_eq!(outcome(r), (0, String::new()));
    assert_eq!(*f.own_app.asks.lock().unwrap(), ["acme/a as the app 1"]);
    let up = update_cmd(BACK_TO_TWO_ONE);
    let steps = [UPDATE_CHECK, "tehas@a drain", "port push", up.as_str()];
    in_order(&f.calls(), &steps);
    let at = |part: &str| said.iter().position(|l| l.contains(part)).unwrap();
    assert!(at("ask the code host") < at("now says"), "{said:#?}");
}

/// A factory with a plugin, ready to go back from 2.2 to 2.1. The code host
/// tells `told` of the plugin's version.
fn plugin_on_the_way_back(told: Output) -> (Fake, Dirs) {
    let commit = "1".repeat(40);
    let entry = format!(
        "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/acme/notes\"\nversion = \"1.2.0\"\ncommit = \"{commit}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n"
    );
    let mut listed = common::loaded_with(&entry).plugins;
    listed[0].factories = vec!["a".to_owned()];
    let (f, mut d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
    d.settings.plugins = listed;
    let file = d.repo.join("industry.toml");
    let was = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, was + &entry.replace("acme-web", "a")).unwrap();
    d.runs_plugins();
    let mut words = upstream_open();
    words.push(factory_api::PLUGIN_FLEET);
    *f.words.lock().unwrap() = Some(words);
    f.answer("sh -c ulimit ", &[told]);
    plugin_stands(&f, vec![(commit, "ready", None)]);
    (f, d)
}

/// What the code host says of that plugin's version while all is well.
fn its_version_is_there() -> Output {
    let commit = "1".repeat(40);
    out(
        0,
        &format!("{commit}\tHEAD\n{commit}\trefs/tags/v1.2.0\n"),
        "",
    )
}

/// A way back with a plugin whose version the code host does not tell stops
/// before the drain, with nothing changed.
#[tokio::test]
async fn a_way_back_whose_plugin_cannot_be_asked_for_stops_before_the_drain() {
    let (f, d) = plugin_on_the_way_back(out(128, "", "could not resolve host"));
    let toml = d.factory();
    let (code, e) = outcome(run_tag(&f, &d, BACK_TO_TWO_ONE).await.0);
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("never confirmed to this host"), "{e}");
    as_it_was(&f, &d, toml.as_bytes(), &upstream_block(), "no code host");
}

/// A run that one failure cut, or that met none: the case, the machine and the
/// settings as it left them, its exit and all its words.
struct Cut {
    case: String,
    f: Fake,
    d: Dirs,
    code: u8,
    all: String,
}

impl Cut {
    /// Whether the factory is drained: by the run, and not let go.
    fn drained(&self) -> bool {
        self.f.ran("tehas@a drain") && !self.f.ran("tehas@a limit clear")
    }

    /// Whether an install of `tag` has begun and not ended, by its record.
    fn begun(&self, tag: &str) -> bool {
        let read = provision::install_read(&self.f, "a");
        read == Ok(Some(provision::Install::Begun(tag.to_owned())))
    }

    /// The machine answers from now on as the cut left it: drained, at
    /// `runs`, and at `then` after another update.
    fn stays(&self, runs: &str, then: &str) {
        self.f.answer("tehas@a limit --json", &[a_drain()]);
        self.f.answer("tehas@a api --json", &[api(runs), api(then)]);
    }

    /// Upgrades it once more: the exit and all that was said.
    async fn again(&self, tag: &str) -> (u8, String) {
        let (r, said) = run_tag(&self.f, &self.d, tag).await;
        let (code, e) = outcome(r);
        (code, format!("{}\n{e}", said.join("\n")))
    }

    /// Undrains it as a person: all that was said.
    async fn undrain(&self) -> String {
        self.f
            .answer("tehas@a limit --json", &[a_drain(), no_limit()]);
        let mut said = Vec::new();
        undrain_asked(&self.f, &self.f, "a", None, &mut |l: &str| {
            said.push(l.to_owned())
        })
        .await
        .unwrap();
        said.join("\n")
    }
}

/// Each call to the machine fails once, in runs of their own. The last run of
/// each kind meets no failure, so none is left out.
async fn cut_everywhere(tag: &str, ready: impl Fn() -> (Fake, Dirs)) -> Vec<Cut> {
    let mut cuts = Vec::new();
    let ops = [
        (Op::Exec, 47),
        (Op::Push, 20),
        (Op::Put, 5),
        (Op::SetNote, 5),
        (Op::ClearNote, 3),
        (Op::Note, 12),
        (Op::Ids, 4),
    ];
    for (op, calls) in ops {
        for n in 0..=calls {
            let (f, d) = ready();
            f.port().fail(
                op,
                Times::Nth(n),
                Fault::Refused(Refusal::Invalid, Said::new("the disk is full")),
            );
            let (r, said) = run_tag(&f, &d, tag).await;
            let (code, e) = outcome(r);
            let case = format!("{op:?} {n}: {e}");
            assert!(n < calls || code == 0, "more calls than cuts: {case}");
            let all = format!("{}\n{e}", said.join("\n"));
            cuts.push(Cut {
                case,
                f,
                d,
                code,
                all,
            });
        }
    }
    cuts
}

/// Wherever a way back is cut, the person is told one way out: while the
/// factory is drained and its install has begun and not ended, to leave it so and
/// run the command again, and no undrain; with the install done, one of the two; and
/// with no drain, never to leave it. So too under a drain of the person's own.
#[tokio::test]
async fn a_cut_way_back_tells_one_way_out() {
    for persons in [false, true] {
        let ready = || {
            let (f, d) = plugin_on_the_way_back(its_version_is_there());
            if persons {
                f.answer("tehas@a limit --json", &[a_drain()]);
            }
            (f, d)
        };
        for cut in cut_everywhere(BACK_TO_TWO_ONE, ready).await {
            if cut.code == 0 {
                continue;
            }
            let (case, all, drained) = (&cut.case, &cut.all, cut.drained());
            // The push that switches the plugins on is the install's end.
            let ended = pushed_envs(&cut.f).len() == 3 || all.contains("a is up, but");
            // The second is said of a drain whose wait has ended.
            let leave = [
                LEAVE_IT,
                "leave the factory drained, and run the same command again",
            ]
            .iter()
            .any(|way| all.contains(way));
            let undrain = all.contains("undrain a");
            if drained {
                assert_ne!(leave, undrain, "one way out, {persons}: {case}");
            }
            // A drain that ended before the install began changed nothing else,
            // and an undrain is its way out.
            let begun = provision::install_read(&cut.f, "a") != Ok(None);
            assert!(leave || !drained || ended || !begun, "{persons}: {case}");
            assert!(drained || !leave, "{persons}: {case}");
        }
    }
}

/// So too on a factory that a way back cut before left drained, with its
/// install begun: a second run that is refused before it changes anything
/// says to leave it and to run the command again, and an undrain names the
/// upgrade that ends the install, and nothing beside it. Before the install
/// has begun an undrain names no command and no plugin.
#[tokio::test]
async fn after_a_cut_way_back_the_refusal_and_the_undrain_tell_one_way_out() {
    let plugins = plugin_on_the_way_back(its_version_is_there())
        .1
        .settings
        .plugins;
    for (to, plugin) in [(BACK_TO_TWO_ONE, true), (BACK_TO_TWO_ZERO, false)] {
        let mut begun = 0;
        let ready = || match plugin {
            true => plugin_on_the_way_back(its_version_is_there()),
            false => before_the_way_back(&upstream_block(), to),
        };
        for mut cut in cut_everywhere(to, ready).await {
            if !cut.drained() || upgrade_marked(&cut.f, "a") != Ok(true) {
                continue;
            }
            let case = format!("{to}: {}", cut.case);
            let was_begun = cut.begun(to);
            begun += usize::from(was_begun);
            // A plugin that the factory does not take is refused before the
            // drain: here its own switch is off, there 2.0 knows none.
            let own = cut.d.repo.join("factories/a/instance.env");
            let env = std::fs::read_to_string(&own).unwrap();
            let words = cut.f.words.lock().unwrap().clone();
            std::fs::write(&own, format!("{env}TEHAS_PLUGIN=off\n")).unwrap();
            let listed = std::mem::replace(&mut cut.d.settings.plugins, plugins.clone());
            let mut fleet = words.clone().unwrap();
            fleet.push(factory_api::PLUGIN_FLEET);
            *cut.f.words.lock().unwrap() = Some(fleet);
            for runs in [ON_TWO_TWO, to] {
                cut.stays(runs, to);
                let (code, all) = cut.again(to).await;
                assert_eq!(code, 78, "{runs}: {case}: {all}");
                let (leave, undrain) = (all.contains(LEAVE_IT), all.contains("undrain a"));
                assert_ne!(leave, undrain, "one way out, {runs}: {case}: {all}");
                assert!(leave || !was_begun, "{runs}: {case}: {all}");
            }
            std::fs::write(&own, &env).unwrap();
            cut.d.settings.plugins = listed;
            *cut.f.words.lock().unwrap() = words;
            let all = cut.undrain().await;
            let upgrade = format!("upgrade a --tag {to} finishes it");
            let off = "the plugins of a may be switched off";
            assert_eq!(all.contains(&upgrade), was_begun, "{case}: {all}");
            assert_eq!(all.contains(off), plugin && was_begun, "{case}: {all}");
            assert!(!all.contains("factory create"), "{case}: {all}");
            assert!(!all.contains("factory drain"), "{case}: {all}");
        }
        assert!(begun > 10, "{to}: {begun}");
    }
}

/// The way back of a factory that ran behind the gateway, whose `tehas update`
/// wants the App key, takes it away when it switches the machine, and fails
/// for as long as `shut` says; and whether it switched.
///
/// Made up for the laws: no released tehas takes the key away in its update.
/// A machine without the key is rare, as when the setup of the older release
/// fails and putting the files back fails as well.
fn update_moves_once(f: &Fake, to: &str) -> [Arc<AtomicBool>; 2] {
    let up = update_cmd(to);
    let key = GuestPath::new(APP_KEY).unwrap();
    let [shut, moved] = [(); 2].map(|()| Arc::new(AtomicBool::new(false)));
    let (is_shut, moves) = (Arc::clone(&shut), Arc::clone(&moved));
    f.port().guest(move |_, run, _, files| {
        let update = run.cmd.program() == "bash" && run.cmd.args().join(" ").contains(&up);
        update.then(|| {
            if is_shut.load(Ordering::Relaxed) {
                return ran(1, b"");
            }
            if !files.contains_key(&key) {
                return ran(78, b"");
            }
            if !moves.swap(true, Ordering::Relaxed) {
                files.remove(&key);
            }
            ran(0, b"")
        })
    });
    [shut, moved]
}

/// Wherever a way back was cut with its install begun, the second run is no
/// way forward: when it fails too, it says to leave the factory drained and to
/// run the command again, and names no undrain, also where the factory runs
/// the older release by then. When it meets no failure it ends the way back:
/// the drain goes, and the key stands where the older release reads it.
#[tokio::test]
async fn the_same_command_ends_a_cut_way_back_and_says_so_until_then() {
    let mut wrong = Vec::new();
    for (to, plugin) in [
        (BACK_TO_TWO_ONE, true),
        (BACK_TO_TWO_ONE, false),
        (BACK_TO_TWO_ZERO, false),
    ] {
        let last = std::cell::RefCell::new(Vec::new());
        let ready = || {
            let (f, d) = match plugin {
                true => plugin_on_the_way_back(its_version_is_there()),
                false => before_the_way_back(&upstream_block(), to),
            };
            last.borrow_mut().push(update_moves_once(&f, to));
            (f, d)
        };
        let cuts = cut_everywhere(to, ready).await;
        let mut after_the_update = 0;
        for (cut, [shut, moved]) in cuts.iter().zip(last.take()) {
            if !cut.drained() || !cut.begun(to) {
                continue;
            }
            let moved = moved.load(Ordering::Relaxed);
            after_the_update += usize::from(moved);
            let runs = if moved { to } else { ON_TWO_TWO };
            let first = cut.case.lines().next().unwrap_or_default();
            let mut law = |holds: bool, what: &str, all: &str| {
                if !holds {
                    let end = all.lines().last().unwrap_or_default();
                    wrong.push(format!(
                        "{to}, a plugin {plugin}, it runs {runs}: {first}\n  {what}: {end}"
                    ));
                }
            };
            cut.stays(runs, to);
            shut.store(true, Ordering::Relaxed);
            let (code, all) = cut.again(to).await;
            law(code != 0, "it does not fail", &all);
            law(all.contains(LEAVE_IT), "it does not say to leave it", &all);
            law(!all.contains("undrain a"), "it names an undrain", &all);
            cut.stays(runs, to);
            shut.store(false, Ordering::Relaxed);
            let (code, all) = cut.again(to).await;
            law(code == 0, "the same command does not end it", &all);
            law(cut.f.ran("tehas@a limit clear"), "it stays drained", &all);
            let key = key_at_end(&cut.f).is_some_and(|k| !k.is_empty());
            law(key, "no key stands where it is read", &all);
        }
        assert!(after_the_update > 3, "{to}: {after_the_update}");
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// Wherever an upgrade that is no way back is cut, the person is told one way
/// out as well: while the factory is drained, the upgrade or an undrain, and
/// never to leave it drained.
#[tokio::test]
async fn a_cut_upgrade_tells_one_way_out() {
    for cut in cut_everywhere("v2.31.0", upgradable_with_a_plugin).await {
        if cut.code == 0 {
            continue;
        }
        let case = &cut.case;
        assert!(!cut.all.contains("leave it drained"), "{case}");
        let way_out = "undrain a";
        let drained = cut.drained();
        assert!(!drained || cut.all.contains(way_out), "{case}");
        // An undrain on what the cut left, and one after a second run that
        // fails.
        if !drained || upgrade_marked(&cut.f, "a") != Ok(true) {
            continue;
        }
        let undrained = async || {
            let begun = cut.begun("v2.31.0");
            let all = cut.undrain().await;
            let upgrade = "upgrade a --tag v2.31.0 finishes it";
            assert_eq!(all.contains(upgrade), begun, "{case}: {all}");
            let off = "the plugins of a may be switched off";
            assert_eq!(all.contains(off), begun, "{case}: {all}");
            assert!(!all.contains("factory create"), "{case}: {all}");
            assert!(!all.contains("factory drain"), "{case}: {all}");
        };
        undrained().await;
        cut.f.drain_note("upgrade");
        user_exits(&cut.f, &["bash", "-c", &update_script("v2.31.0")], &[1]);
        cut.stays("v2.30.0", "v2.31.0");
        let (code, all) = cut.again("v2.31.0").await;
        assert_ne!(code, 0, "{case}");
        assert!(!all.contains("leave it drained"), "{case}: {all}");
        assert!(all.contains(way_out), "{case}: {all}");
        undrained().await;
    }
}

/// A factory with a plugin, ready to go from v2.30.0 to v2.31.0.
fn upgradable_with_a_plugin() -> (Fake, Dirs) {
    let commit = "1".repeat(40);
    let entry = format!(
        "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/acme/notes\"\ncommit = \"{commit}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n"
    );
    let mut listed = common::loaded_with(&entry).plugins;
    listed[0].factories = vec!["a".to_owned()];
    let f = upgradable("v2.30.0", "v2.31.0");
    let mut words = closed_words();
    words.push(factory_api::PLUGIN_FLEET);
    *f.words.lock().unwrap() = Some(words);
    publish(&f, "v2.31.0");
    plugin_rows(&f, move |env| {
        let off = env.contains("TEHAS_PLUGINS_OFF=");
        (commit.clone(), if off { "off" } else { "ready" }, None)
    });
    let mut d = Dirs::release("v2.30.0");
    d.settings.plugins = listed;
    let file = d.repo.join("industry.toml");
    let was = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, was + &entry.replace("acme-web", "a")).unwrap();
    d.runs_plugins();
    (f, d)
}

/// An upgrade moves the factory with its plugins off. Whichever call the
/// interrupt meets: while they are off the factory stays drained under the
/// upgrade's mark, the words say so, and the same command ends the upgrade
/// with the plugins on.
#[tokio::test]
async fn an_upgrade_interrupted_anywhere_never_runs_the_factory_without_its_plugins() {
    let off = |f: &Fake| machine_env(f).contains("TEHAS_PLUGINS_OFF=");
    // The interrupt meets the end of a call, or ends one that runs in the
    // machine.
    for ends in [false, true] {
        let mut while_off = 0;
        for at in 1.. {
            let (f, d) = upgradable_with_a_plugin();
            match ends {
                false => *f.cut_after.lock().unwrap() = Some(at),
                true => {
                    let (cut, ran_so_far) = (Arc::clone(&f.interrupted), AtomicUsize::new(0));
                    f.port().guest(move |_, _, _, _| {
                        let now = ran_so_far.fetch_add(1, Ordering::Relaxed) + 1 == at;
                        now.then(|| {
                            cut.store(true, Ordering::Relaxed);
                            ran(130, b"")
                        })
                    });
                }
            }
            let (r, said) = run_tag(&f, &d, "v2.31.0").await;
            let (code, e) = outcome(r);
            let cut = f.interrupted();
            *f.cut_after.lock().unwrap() = None;
            f.interrupted.store(false, Ordering::Relaxed);
            if !cut {
                assert_eq!((code, off(&f)), (0, false), "{e}");
                break;
            }
            let all = format!("{}\n{e}", said.join("\n"));
            let case = format!("cut at {at}, ended {ends}: {:?}: {all}", f.calls().last());
            let cut = Cut {
                case,
                f,
                d,
                code,
                all,
            };
            let (case, drained) = (&cut.case, cut.drained());
            if off(&cut.f) {
                while_off += 1;
                assert!(drained, "it runs: {case}");
                assert_eq!(upgrade_marked(&cut.f, "a"), Ok(true), "{case}");
                assert!(
                    code != 0 && cut.all.contains("the plugins of a may be"),
                    "{case}"
                );
            }
            if drained {
                cut.stays("v2.30.0", "v2.31.0");
            }
            if code != 0 {
                let (code, again) = cut.again("v2.31.0").await;
                assert_eq!((code, off(&cut.f)), (0, false), "{case}\nthen: {again}");
            }
        }
        assert!(while_off > 10, "{while_off}");
    }
}

/// An upgrade that a person stops while it waits for its drain has begun no
/// install and switched no plugin off. The undrain after it takes the mark and
/// the drain away and says nothing of plugins, of an install or of a create:
/// on a way back and on a way up, with a plugin and with none, whatever the
/// record says of the installs before.
#[tokio::test(start_paused = true)]
async fn an_undrain_of_an_upgrade_stopped_in_its_drain_names_no_other_command() {
    let mut wrong = Vec::new();
    for (from, to, plugin) in [
        (ON_TWO_TWO, BACK_TO_TWO_ONE, true),
        (ON_TWO_TWO, BACK_TO_TWO_ONE, false),
        // 2.0 takes no plugin.
        (ON_TWO_TWO, BACK_TO_TWO_ZERO, false),
        (BACK_TO_TWO_ONE, ON_TWO_TWO, true),
        (BACK_TO_TWO_ONE, ON_TWO_TWO, false),
        (ON_TWO_TWO, "v2.2.1", true),
    ] {
        for record in [None, Some(from)] {
            let (f, mut d) = match plugin {
                true => plugin_on_the_way_back(its_version_is_there()),
                false => before_the_way_back(&upstream_block(), to),
            };
            // The kit of this industry takes them, with one on or with none.
            let mut words = upstream_open();
            words.push(factory_api::PLUGIN_FLEET);
            *f.words.lock().unwrap() = Some(words);
            publish(&f, to);
            f.answer("tehas@a api --json", &[api(from), api(to)]);
            f.answer(
                "tehas@a status --json",
                &[versions(from, from, Some(false))],
            );
            d.settings.factories.get_mut("a").unwrap().tag = from.to_owned();
            let file = d.repo.join("factories/a/factory.toml");
            std::fs::write(&file, d.factory().replace(ON_TWO_TWO, from)).unwrap();
            f.answer("tehas@a drain", &[drain_answer(&[12])]);
            if let Some(tag) = record {
                f.install_note(&format!("done {tag}"));
            }
            let case = format!("{from} to {to}, a plugin {plugin}, record {record:?}");
            let mut said = Vec::new();
            let run = async {
                upgrade(
                    &f,
                    &Slow(&f),
                    &d.settings,
                    Upgrade {
                        host: &provision::layout::Layout::under(&d.root),
                        repo: &d.repo,
                        secrets: &d.secrets,
                        name: "a",
                        no_drain: false,
                        tag: Some(to),
                        industry_version: INDUSTRY_VERSION,
                        me: Some(0),
                    },
                    || NOW,
                    &mut |l: &str| said.push(l.to_owned()),
                )
                .await
            };
            let stopped = tokio::time::timeout(Duration::from_secs(60), run).await;
            assert!(stopped.is_err(), "{case}: {:?}", stopped.map(outcome));
            assert!(d.factory().contains(to), "{case}: {}", d.factory());
            assert_eq!(upgrade_marked(&f, "a"), Ok(true), "{case}: {said:#?}");
            assert!(f.ran("tehas@a drain"), "{case}");
            assert!(pushed_envs(&f).is_empty(), "{case}");
            f.answer("tehas@a limit --json", &[a_drain(), no_limit()]);
            let mut told = Vec::new();
            undrain_asked(&f, &f, "a", None, &mut |l: &str| told.push(l.to_owned()))
                .await
                .unwrap();
            assert_eq!(upgrade_marked(&f, "a"), Ok(false), "{case}");
            if told
                .iter()
                .any(|l| l.contains("plugin") || l.contains("install") || l.contains("sudo "))
            {
                wrong.push(format!("{case}: {told:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A way back whose update fails after the push that switched its plugins off
/// says that they are, and that the same command switches them on.
#[tokio::test]
async fn a_way_back_cut_with_its_plugins_off_names_no_undrain() {
    let (f, d) = plugin_on_the_way_back(its_version_is_there());
    user_exits(&f, &["bash", "-c", &update_script(BACK_TO_TWO_ONE)], &[1]);
    let (code, e) = outcome(run_tag(&f, &d, BACK_TO_TWO_ONE).await.0);
    assert_eq!(code, 1, "{e}");
    assert!(pushed_envs(&f)[0].contains("TEHAS_PLUGINS_OFF=\"notes\""));
    let says = "leave it drained, and run the same command again once the cause is gone; the \
                plugins of a may be switched off until that has gone through";
    assert!(e.ends_with(says), "{e}");
    assert!(!e.contains("undrain"), "{e}");
}

/// A factory with an app of its own is asked for with that app's key, the one
/// it is about to be given.
#[tokio::test]
async fn a_way_back_asks_with_the_key_of_the_factory_s_own_app() {
    for shut in [false, true] {
        let (f, mut d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
        own_app(&mut d, &other_key_b64());
        if shut {
            update_check(&f, 1, "", "release: could not list the releases");
        }
        let (r, _) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
        let (code, e) = outcome(r);
        assert_eq!(code, u8::from(shut), "{e}");
        let ask = format!("acme/a as the app {OWN_APP_ID}");
        let asks = f.own_app.asks.lock().unwrap().clone();
        assert_eq!(asks, [ask.clone(), ask], "whose key it is, then a token");
        assert_eq!(f.ran("tehas@a drain"), !shut, "{:#?}", f.calls());
    }
}

/// A factory's check holds no way back up when it ends 1 for something an
/// update does not fix, once it has read the releases, nor when it did not
/// ask for them: the settings on its machine say that it updates from a
/// checkout, which may not even be there. The upgrade is about to replace
/// those.
#[tokio::test]
async fn a_check_that_did_not_fail_to_read_the_releases_lets_the_way_back_go_on() {
    let read = "release: installed v2.2.0-rc.1, a prerelease ahead of the newest release v2.1.8\n";
    for (code, stdout, why) in [
        (1, read, "Slice: DIFFERS"),
        (0, "", ""),
        (3, "", ""),
        (
            78,
            "",
            "tehas update: no platform checkout at /home/tehas/tehas/platform",
        ),
    ] {
        let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
        update_check(&f, code, stdout, why);
        let (r, said) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
        assert_eq!(outcome(r), (0, String::new()), "{code}");
        let told = said
            .iter()
            .any(|l| l.contains("the settings on the machine are replaced") && l.contains(why));
        assert_eq!(told, code == 78, "{code}: {said:#?}");
    }
}

/// Both files that a factory's tehas reads its settings from, `~/.config/tehas/env`
/// first.
fn all_settings(files: &BTreeMap<GuestPath, Vec<u8>>) -> String {
    let text = |path: &str| {
        let text = files.get(&GuestPath::new(path).unwrap());
        String::from_utf8_lossy(text.map_or(&[], Vec::as_slice)).into_owned()
    };
    format!(
        "{}\n{}",
        text("/home/tehas/.config/tehas/env"),
        text(INSTANCE_ENV)
    )
}

/// The `instance.env` on the machine of factory `a` now.
fn machine_env(f: &Fake) -> String {
    let files = f.port().files(&a());
    let env = files.get(&GuestPath::new(INSTANCE_ENV).unwrap());
    String::from_utf8_lossy(env.map_or(&[], Vec::as_slice)).into_owned()
}

/// What a factory's machine does with a wrong value in its `instance.env`:
/// `tehas update --check` and `--to` both end `code` on it, and the check
/// lists the releases without it. A value that tehas refuses, `code` 78,
/// ends every other question of its program so too.
fn update_stops_on(f: &Fake, value: &'static str, code: i32) {
    if code == 78 {
        *f.refuses.lock().unwrap() = Some(value);
    }
    let env = GuestPath::new(INSTANCE_ENV).unwrap();
    f.port().guest(move |_, run, _, files| {
        let script = run.cmd.args().last()?;
        let check = script.ends_with(UPDATE_CHECK);
        if !check && !script.contains(&update_head_to()) {
            return None;
        }
        let wrong = String::from_utf8_lossy(files.get(&env)?).contains(value);
        Some(match (wrong, check) {
            (true, _) => ran(code, b""),
            (false, true) => ran(3, b"release: installed v2.2.0, newest v2.2.1\n"),
            (false, false) => ran(0, b""),
        })
    });
}

/// `value` as a line of the settings of factory `a`, or none.
fn factory_sets(d: &Dirs, value: Option<&str>) {
    let file = d.repo.join("factories/a/instance.env");
    let text = std::fs::read_to_string(&file).unwrap();
    let kept = text.lines().filter(|l| !l.starts_with("TEHAS_ANALYTICS="));
    let kept = kept.filter(|l| !l.starts_with("TEHAS_RELEASE_REPO="));
    let lines: Vec<&str> = kept.chain(value).collect();
    std::fs::write(&file, lines.join("\n") + "\n").unwrap();
}

/// A wrong setting stops a way back after its push, and stands on the machine
/// from then on. One that tehas accepts is put right in the settings, and
/// the same command ends the way back: the factory's own check, which reads
/// the machine's copy, does not stand in the way of the push that brings the
/// right one. One that tehas refuses stops the second run at its first
/// question of the factory, with nothing pushed and the drain kept: once the
/// machine's own line is put right too, the same command ends the way back.
/// So with a drain of the upgrade's and a person's, and with no record of
/// the install, as an industry before v2.2.2 leaves it, or one that does not
/// read.
#[tokio::test]
async fn a_way_back_that_a_wrong_setting_stopped_is_ended_by_the_second_run() {
    for (value, code) in [
        ("TEHAS_ANALYTICS=maybe", 78),
        ("TEHAS_RELEASE_REPO=acme/none", 1),
    ] {
        for persons in [false, true] {
            for record in ["kept", "none", "unread"] {
                let case = format!("{value}, a person's drain {persons}, record {record}");
                let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
                f.answer("tehas@a api --json", &[api(ON_TWO_TWO)]);
                if persons {
                    f.answer("tehas@a limit --json", &[a_drain()]);
                }
                update_stops_on(&f, value, code);
                factory_sets(&d, Some(value));
                let (r, _) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
                let (stopped, e) = outcome(r);
                assert_eq!(stopped, 1, "{case}: {e}");
                assert!(
                    e.contains("leave it drained, and run the same"),
                    "{case}: {e}"
                );
                assert!(!f.ran("tehas@a limit clear"), "{case}: the drain stays");
                let pushed = pushed_envs(&f).len();
                assert!(
                    machine_env(&f).contains(value),
                    "{case}: the first run pushed"
                );
                assert_eq!(upgrade_marked(&f, "a"), Ok(!persons), "{case}");

                factory_sets(&d, None);
                match record {
                    "none" => f.port().clear_note(&name(), Note::Install).unwrap(),
                    "unread" => _ = f.install_note("no record"),
                    _ => {}
                }
                f.answer(
                    "tehas@a api --json",
                    &[api(ON_TWO_TWO), api(BACK_TO_TWO_ONE)],
                );
                f.answer("tehas@a limit --json", &[a_drain()]);
                if code == 78 {
                    let (r, _) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
                    let (stopped, e) = outcome(r);
                    assert_eq!(stopped, 1, "{case}: {e}");
                    assert!(e.contains("tehas api: exit 78"), "{case}: {e}");
                    assert_eq!(pushed_envs(&f).len(), pushed, "{case}: nothing pushed");
                    assert!(!f.ran("tehas@a limit clear"), "{case}: still drained");
                    assert_eq!(upgrade_marked(&f, "a"), Ok(!persons), "{case}");
                    // A person puts the machine's own line right.
                    let right = machine_env(&f).replace(value, "TEHAS_ANALYTICS=on");
                    let env = GuestPath::new(INSTANCE_ENV).unwrap();
                    f.port().file(&a(), &env, right.as_bytes());
                }
                let (r, said) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
                assert_eq!(outcome(r), (0, String::new()), "{case}: the last run");
                assert!(
                    said.iter()
                        .any(|l| l.contains("check of the releases is left out")
                            && l.contains("leave a drained")),
                    "{case}: {said:#?}"
                );
                assert_eq!(f.ran("tehas@a limit clear"), !persons, "{case}");
                assert_eq!(upgrade_marked(&f, "a"), Ok(false), "{case}");
            }
        }
    }
}

/// A factory at its work is asked for the list whatever its record says, and
/// one that a person drained too, while the record says that its last install
/// ended: nothing was pushed to it since.
#[tokio::test]
async fn a_drain_with_nothing_pushed_since_does_not_spare_the_check() {
    for (limit, record) in [
        (no_limit(), format!("begun {BACK_TO_TWO_ONE}")),
        (a_drain(), format!("done {ON_TWO_TWO}")),
    ] {
        let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
        f.answer("tehas@a limit --json", &[limit]);
        f.install_note(&record);
        update_check(&f, 1, "", "release: could not list the releases");
        let (r, _) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{record}: {e}");
        for never in ["tehas@a drain", "limit clear", "port push"] {
            assert!(!f.ran_part(never), "{record}: {never}: {:#?}", f.calls());
        }
        assert_eq!(d.factory(), factory_toml(ON_TWO_TWO), "{record}");
        // An undrained factory may run on what a stopped upgrade pushed.
        let way_out = "drain the factory (sudo industry factory drain a) and go on";
        assert_eq!(e.contains(way_out), record.starts_with("begun"), "{e}");
    }
}

/// A factory whose settings say that it updates from its checkout takes no
/// release: its way back stops with 78 before anything is touched.
#[tokio::test]
async fn a_way_back_of_a_factory_that_updates_from_its_checkout_is_refused() {
    let env = "TEHAS_MAX_CYCLES=3\n";
    let (f, d) = before_the_way_back(env, BACK_TO_TWO_ONE);
    factory_sets(&d, Some("TEHAS_UPDATE_FROM=git"));
    let toml = std::fs::read(d.repo.join("factories/a/factory.toml")).unwrap();
    let (r, _) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 78, "{e}");
    for part in [
        "factories/a/instance.env: TEHAS_UPDATE_FROM=git",
        "Take the line out",
    ] {
        assert!(e.contains(part), "no {part:?} in {e}");
    }
    as_it_was(&f, &d, &toml, env, "git");
}

/// The factory's answer to the check is read to a bound, and what it said is
/// told without its control characters.
#[tokio::test]
async fn the_answer_of_the_check_is_read_to_a_bound() {
    let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
    update_check(&f, 1, "", "release: \u{1b}[31mno\u{7}\u{9b} list\r");
    let (r, _) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
    let (_, e) = outcome(r);
    assert!(
        e.contains("exit 1: the machine said \"release: \\u{1b}[31mno\\u{7}\\u{9b} list\\r\""),
        "{e}"
    );
    assert!(!e.chars().any(char::is_control), "{e:?}");
    let kept: Vec<Keep> = f
        .port()
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::Exec(_, run, _) => Some(run),
            _ => None,
        })
        .filter(|run| {
            run.cmd
                .args()
                .last()
                .is_some_and(|s| s.ends_with(UPDATE_CHECK))
        })
        .map(|run| run.keep)
        .collect();
    assert_eq!(kept, [Keep::UpTo(provision::create::ANSWER_MAX)]);
}

/// An undrain is named as the way out of a drain that did not end only while
/// nothing was pushed: on a second run the factory may have no way to the
/// code host left.
#[tokio::test(start_paused = true)]
async fn a_second_way_back_whose_drain_does_not_end_names_no_undrain() {
    let cases = [
        out(78, "", "tehas: the limit cannot be written"),
        drain_answer(&[12]),
    ];
    for drain in cases {
        for second in [false, true] {
            let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
            f.answer("tehas@a drain", std::slice::from_ref(&drain));
            if second {
                f.answer("tehas@a limit --json", &[a_drain()]);
                f.install_note(&format!("begun {BACK_TO_TWO_ONE}"));
                f.drain_note("upgrade");
            }
            let to = Upgrade {
                host: &provision::layout::Layout::under(&d.root),
                repo: &d.repo,
                secrets: &d.secrets,
                name: "a",
                no_drain: false,
                tag: Some(BACK_TO_TWO_ONE),
                industry_version: INDUSTRY_VERSION,
                me: Some(0),
            };
            let r = upgrade(&f, &Slow(&f), &d.settings, to, || 0, &mut quiet()).await;
            let (code, e) = outcome(r);
            assert_eq!(code, 1, "{e}");
            assert_eq!(e.contains("undrain"), !second, "{e}");
            let leave = "leave the factory drained, and run the same command again";
            assert_eq!(e.contains(leave), second, "{e}");
        }
    }
}

/// Has the `tehas update` to `to` move the machine, and fail or its setup fail
/// as `fails` says from then on. Whether it was moved.
fn moves_to(f: &Fake, to: &str) -> (Arc<Mutex<bool>>, Arc<Mutex<&'static str>>) {
    let moved = Arc::new(Mutex::new(false));
    let fails = Arc::new(Mutex::new(""));
    let (is_moved, failing) = (Arc::clone(&moved), Arc::clone(&fails));
    let up = update_cmd(to);
    f.port().guest(move |_, run, _, _| {
        let line = run.cmd.args().join(" ");
        let part = if line.contains(&up) {
            "update"
        } else if run.cmd.program().ends_with("/bin/tehas") && line.starts_with("setup ") {
            "setup"
        } else {
            return None;
        };
        if *failing.lock().unwrap() == part {
            return Some(ran(1, b""));
        }
        *is_moved.lock().unwrap() |= part == "update";
        Some(ran(0, b""))
    });
    (moved, fails)
}

/// The factory answers with what the first run left: the release it runs by
/// then, and its drain.
fn left_by_the_first(f: &Fake, moved: bool, from: &str, to: &str) {
    let runs = [api(from), api(to)];
    f.answer("tehas@a api --json", &runs[usize::from(moved)..]);
    let drained = f.ran("tehas@a drain") && !f.ran("tehas@a limit clear");
    let limit = if drained { a_drain() } else { no_limit() };
    f.answer("tehas@a limit --json", &[limit]);
}

const LEAVE_IT: &str = "leave it drained, and run the same command again once the cause is gone";

/// A way back that failed at any one call to the machine, and fails again: the
/// second run names itself as the way out and no undrain, also where the
/// factory runs the older release by then. An undrain in its place says which
/// command ends the way back.
#[tokio::test]
async fn the_second_run_of_a_cut_way_back_names_no_undrain() {
    // More calls of each kind than there are.
    let cuts = [
        (Op::Exec, 47),
        (Op::Push, 20),
        (Op::Put, 5),
        (Op::SetNote, 5),
        (Op::ClearNote, 3),
        (Op::Note, 12),
        (Op::Ids, 4),
    ];
    let mut from_the_older = 0;
    for (op, calls) in cuts {
        for (n, undrain) in (0..=calls).flat_map(|n| [(n, false), (n, true)]) {
            let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
            let (moved, fails) = moves_to(&f, BACK_TO_TWO_ONE);
            f.port().fail(
                op,
                Times::Nth(n),
                Fault::Refused(Refusal::Invalid, Said::new("the disk is full")),
            );
            let (code, e) = outcome(run_tag(&f, &d, BACK_TO_TWO_ONE).await.0);
            let case = format!("{op:?} {n}: {e}");
            assert!(n < calls || code == 0, "more calls than cuts: {case}");
            if code == 0 {
                continue;
            }
            let moved = *moved.lock().unwrap();
            left_by_the_first(&f, moved, ON_TWO_TWO, BACK_TO_TWO_ONE);
            if undrain {
                let begun = Ok(Some(provision::Install::Begun(BACK_TO_TWO_ONE.to_owned())));
                let begun = provision::install_read(&f, "a") == begun;
                assert!(begun || !moved, "{case}");
                let mut said = Vec::new();
                let mut say = |l: &str| said.push(l.to_owned());
                undrain_asked(&f, &f, "a", None, &mut say).await.unwrap();
                let ends = "sudo industry factory upgrade a --tag v2.1.8 finishes it";
                let told = said.iter().any(|l| l.contains(ends));
                assert_eq!(told, begun, "{case}: {said:?}");
                continue;
            }
            *fails.lock().unwrap() = "update";
            let (code, e) = outcome(run_tag(&f, &d, BACK_TO_TWO_ONE).await.0);
            assert_eq!(code, 1, "{case}, then {e}");
            assert!(e.contains(LEAVE_IT), "{case}, then {e}");
            assert!(!e.contains("undrain"), "{case}, then {e}");
            from_the_older += usize::from(moved);
        }
    }
    assert!(from_the_older > 20, "{from_the_older}");
}

/// A second run on a factory that runs its target before 2.2 already, whose
/// install did not finish, names no undrain wherever it stops, whoever set the
/// drain. The same holds where the first was an upgrade within 2.1.
#[tokio::test]
async fn an_unfinished_install_before_two_two_is_ended_by_the_same_command() {
    for from in [ON_TWO_TWO, "v2.1.0"] {
        for (stops, persons) in [
            ("update", false),
            ("update", true),
            ("setup", false),
            ("drain", false),
        ] {
            let (f, d) = before_the_way_back("TEHAS_MAX_CYCLES=3\n", BACK_TO_TWO_ONE);
            f.answer("tehas@a api --json", &[api(from), api(BACK_TO_TWO_ONE)]);
            if persons {
                f.answer("tehas@a limit --json", &[a_drain()]);
            }
            let (_, fails) = moves_to(&f, BACK_TO_TWO_ONE);
            *fails.lock().unwrap() = "setup";
            let case = format!("from {from}, {stops}, a person's drain {persons}");
            let (code, e) = outcome(run_tag(&f, &d, BACK_TO_TWO_ONE).await.0);
            assert_eq!(code, 1, "{case}: {e}");
            left_by_the_first(&f, true, from, BACK_TO_TWO_ONE);
            *fails.lock().unwrap() = stops;
            let leave = if stops == "drain" {
                f.answer("tehas@a drain", &[out(78, "", "tehas: not written")]);
                "leave the factory drained, and run the same command again"
            } else {
                LEAVE_IT
            };
            let (code, e) = outcome(run_tag(&f, &d, BACK_TO_TWO_ONE).await.0);
            assert_eq!(code, 1, "{case}: {e}");
            assert!(e.contains(leave), "{case}: {e}");
            assert!(!e.contains("undrain"), "{case}: {e}");
        }
    }
}

/// An upgrade within 2.1 that did not move the factory yet, and one to 2.2
/// that did, name the undrain as before.
#[tokio::test]
async fn an_upgrade_that_is_no_way_back_names_the_undrain() {
    let undrain = "until an upgrade succeeds or `industry factory undrain a`";
    for (from, to, twice) in [
        ("v2.1.0", BACK_TO_TWO_ONE, false),
        (BACK_TO_TWO_ONE, ON_TWO_TWO, true),
    ] {
        let f = upgradable(from, to);
        publish(&f, to);
        let mut d = Dirs::release(to);
        beside_a_listener(&mut d, Some("gw.example.org"));
        let a = d.settings.factories.get_mut("a").unwrap();
        (a.adapter_client_cert, a.adapter_client_key) = (None, None);
        *f.words.lock().unwrap() = Some(upstream_open());
        let (_, fails) = moves_to(&f, to);
        *fails.lock().unwrap() = "update";
        let mut e = outcome(run_tag(&f, &d, to).await.0).1;
        if twice {
            left_by_the_first(&f, true, from, to);
            e = outcome(run_tag(&f, &d, to).await.0).1;
        }
        assert!(e.contains(undrain), "{from} to {to}: {e}");
    }
}

/// The 2.0 tag of a way back, a release that knows no gateway.
const BACK_TO_TWO_ZERO: &str = "v2.0.1";

/// Has the files under `~/.config/tehas` move as the install's steps say, and
/// the update to `to` end 78 where the key is not there. The first setup fails
/// and so does putting the previous files back after it.
fn putting_back_fails(f: &Fake, to: &str) {
    const CONFIG: &str = "/home/tehas/.config/tehas";
    let up = update_cmd(to);
    let failed = Mutex::new((false, false));
    f.port().guest(move |_, run, _, files| {
        let args = run.cmd.args();
        let line = format!("{} {}", run.cmd.program(), args.join(" "));
        let mut failed = failed.lock().unwrap();
        let of = |p: &GuestPath, dir: &str| {
            p.as_str() == dir || p.as_str().starts_with(&format!("{dir}/"))
        };
        if line.contains(&up) {
            let key = files.contains_key(&GuestPath::new(APP_KEY).unwrap());
            return Some(ran(if key { 0 } else { 78 }, b""));
        }
        if line.contains("/bin/tehas setup ") {
            return Some(ran(i32::from(!std::mem::replace(&mut failed.0, true)), b""));
        }
        if line.starts_with(&format!("find {CONFIG} ")) {
            let there: String = files
                .keys()
                .filter_map(|p| p.as_str().strip_prefix(CONFIG)?.strip_prefix('/'))
                .map(|p| format!("{p}\n"))
                .collect();
            return Some(ran(0, there.as_bytes()));
        }
        if line.starts_with("rm -rf -- /home/") {
            files.retain(|p, _| !args[2..].iter().any(|a| of(p, a)));
            return Some(ran(0, b""));
        }
        if line.contains(&format!(" back {CONFIG}/industry-kept ")) {
            assert!(!failed.1, "the previous files are put back once");
            failed.1 = true;
            return Some(ran(1, b""));
        }
        if line.starts_with(&format!("cp -a -- {CONFIG}/")) {
            let (from, to) = (&args[2..args.len() - 1], args.last().unwrap());
            let copies: Vec<_> = files
                .iter()
                .filter(|(p, _)| from.iter().any(|a| of(p, a)))
                .map(|(p, b)| {
                    (
                        format!("{to}{}", &p.as_str()[CONFIG.len() + 1..]),
                        b.clone(),
                    )
                })
                .collect();
            for (p, b) in copies {
                files.insert(GuestPath::new(&p).unwrap(), b);
            }
            return Some(ran(0, b""));
        }
        None
    });
}

/// The pushes of the key to where a release before 2.2 reads it, before the
/// first `tehas update` to `to` among `calls`.
fn keys_before_the_update(calls: &[String], to: &str) -> usize {
    let update = at(calls, &update_cmd(to));
    at_each(&calls[..update], &format!("{APP_KEY} as tehas:tehas")).len()
}

/// A way back to 2.0 whose setup failed and whose previous files could not be
/// put back leaves no key where 2.0 reads it. The second run brings the key
/// before 2.0's own update asks for it, and stops at the files kept aside with
/// what to do about them. With those out of the way the same command ends the
/// way back.
#[tokio::test]
async fn the_second_run_of_a_way_back_to_two_zero_brings_the_key() {
    for persons in [false, true] {
        let to = BACK_TO_TWO_ZERO;
        let (f, d) = before_the_way_back(&upstream_block(), to);
        if persons {
            f.answer("tehas@a limit --json", &[a_drain()]);
        }
        putting_back_fails(&f, to);
        let (code, e) = outcome(run_tag(&f, &d, to).await.0);
        assert_eq!(code, 1, "{e}");
        assert!(
            e.contains("putting the previous files back failed too"),
            "{e}"
        );
        assert_eq!(key_at_end(&f), None, "{e}");
        left_by_the_first(&f, true, ON_TWO_TWO, to);
        f.answer("tehas@a limit --json", &[a_drain()]);

        let before = f.calls().len();
        let (code, e) = outcome(run_tag(&f, &d, to).await.0);
        assert_eq!(keys_before_the_update(&f.calls()[before..], to), 1, "{e}");
        assert_eq!(code, 1, "{e}");
        let kept = "/home/tehas/.config/tehas/industry-kept";
        let next = format!("Then remove {kept}, and run the same command again; ");
        assert!(e.contains(&next), "{e}");
        assert!(!e.contains("create again"), "{e}");
        assert!(e.contains(LEAVE_IT), "{e}");
        assert!(key_at_end(&f).is_some_and(|k| !k.is_empty()));

        let rm = GuestCommand::new("rm", &["-rf", "--", kept]).unwrap();
        let rm = provision::Run::new(Who::Root, rm, Duration::from_secs(9));
        f.port().exec(&a(), &rm).unwrap();
        let before = f.calls().len();
        let (code, e) = outcome(run_tag(&f, &d, to).await.0);
        assert_eq!(code, 0, "{e}");
        assert_eq!(
            provision::install_read(&f, "a"),
            Ok(Some(provision::Install::Done(to.to_owned())))
        );
        assert_eq!(upgrade_marked(&f, "a"), Ok(false));
        let cleared = f.calls()[before..]
            .iter()
            .any(|c| c.contains("limit clear"));
        assert_eq!(cleared, !persons, "a person's drain stays");
    }
}

/// The same where the update itself left no key and the push after it failed:
/// the second run goes to its end.
#[tokio::test]
async fn the_second_run_brings_a_key_that_the_first_could_not_put_back() {
    for to in [BACK_TO_TWO_ZERO, "v2.1.0-beta.2", BACK_TO_TWO_ONE] {
        let (f, d) = before_the_way_back(&upstream_block(), to);
        update_takes_the_key_away(&f, to);
        let (code, e) = outcome(run_tag(&f, &d, to).await.0);
        assert_eq!(code, 0, "{to}: {e}");
        let update = at(&f.calls(), &update_cmd(to));
        let puts = at_each(&f.calls()[..update], "port put ").len();

        let (f, d) = before_the_way_back(&upstream_block(), to);
        let taken = Mutex::new(false);
        let (up, key) = (update_cmd(to), GuestPath::new(APP_KEY).unwrap());
        f.port().guest(move |_, run, _, files| {
            let update = run.cmd.args().join(" ").contains(&up);
            update.then(|| {
                let there = files.contains_key(&key);
                if !std::mem::replace(&mut *taken.lock().unwrap(), true) {
                    files.remove(&key);
                }
                ran(if there { 0 } else { 78 }, b"")
            })
        });
        f.port().fail(
            Op::Put,
            Times::Nth(puts),
            Fault::Refused(Refusal::Invalid, Said::new("the disk is full")),
        );
        let (code, e) = outcome(run_tag(&f, &d, to).await.0);
        assert_eq!(code, 1, "{to}: {e}");
        assert!(
            e.contains("under the name the older release reads"),
            "{to}: {e}"
        );
        left_by_the_first(&f, true, ON_TWO_TWO, to);
        let (code, e) = outcome(run_tag(&f, &d, to).await.0);
        assert_eq!(code, 0, "{to}: {e}");
    }
}

/// A factory that has its key gets the same one again, which changes nothing.
/// One whose settings name a client pair is given none before the update, and
/// neither is one whose install did not begin.
#[tokio::test]
async fn the_key_of_a_second_run_is_the_one_there_and_none_beside_a_pair() {
    let to = BACK_TO_TWO_ZERO;
    let (f, d) = before_the_way_back(&upstream_block(), to);
    let (_, fails) = moves_to(&f, to);
    *fails.lock().unwrap() = "setup";
    assert_eq!(outcome(run_tag(&f, &d, to).await.0).0, 1);
    let first = key_at_end(&f);
    assert!(first.as_ref().is_some_and(|k| !k.is_empty()));
    left_by_the_first(&f, true, ON_TWO_TWO, to);
    *fails.lock().unwrap() = "";
    let before = f.calls().len();
    let (code, e) = outcome(run_tag(&f, &d, to).await.0);
    assert_eq!(code, 0, "{e}");
    assert_eq!(keys_before_the_update(&f.calls()[before..], to), 1);
    assert_eq!(key_at_end(&f), first);

    for (from, begun, pair) in [(to, true, true), ("v2.0.0", false, false)] {
        let (d, _) = asking_for_the_path_at(to, true);
        let (f, plain) = before_the_way_back("TEHAS_MAX_CYCLES=3\n", to);
        f.answer("tehas@a api --json", &[api(from), api(to)]);
        if begun {
            f.answer("tehas@a limit --json", &[a_drain()]);
            f.install_note(&format!("begun {to}"));
        }
        let d = if pair { &d } else { &plain };
        let (_, e) = outcome(run_tag(&f, d, to).await.0);
        assert_eq!(keys_before_the_update(&f.calls(), to), 0, "{from}: {e}");
    }
}

/// A factory that is not drained is not to be left drained: its limit does not
/// read before `tehas drain` runs, whatever an earlier run pushed.
#[tokio::test]
async fn a_second_way_back_that_never_drained_does_not_say_to_leave_it_drained() {
    let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
    f.install_note(&format!("begun {BACK_TO_TWO_ONE}"));
    let unread = out(1, "", "tehas: limit file unreadable");
    f.answer("tehas@a limit --json", &[no_limit(), no_limit(), unread]);
    let (r, _) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("limit file unreadable"), "{e}");
    assert!(
        f.ran_part("set note"),
        "it came to its drain: {:#?}",
        f.calls()
    );
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
    assert!(!e.contains("leave the factory drained"), "{e}");
    assert_eq!(upgrade_marked(&f, "a"), Ok(false));
}

/// A factory drained already, by a person or by a way back that stopped after
/// its drain, stays so when a read fails: nothing starts work on it.
#[tokio::test]
async fn a_way_back_whose_read_fails_leaves_a_drain_that_stood() {
    for mark in [None, Some("upgrade")] {
        let (f, d) = before_the_way_back("TEHAS_MAX_CYCLES=3\n", BACK_TO_TWO_ONE);
        f.answer("tehas@a limit --json", &[a_drain()]);
        if let Some(mark) = mark {
            f.drain_note(mark);
        }
        *f.own_app.says.lock().unwrap() = Err(Outcome::SignedOut);
        let (r, _) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
        assert_eq!(outcome(r).0, 1);
        assert!(!f.ran("tehas@a limit clear"), "{mark:?}: {:#?}", f.calls());
        assert!(pushed_envs(&f).is_empty(), "{mark:?}: nothing is pushed");
        assert_eq!(upgrade_marked(&f, "a"), Ok(mark.is_some()));
    }
}

/// Every other move asks none of it: the way up from 2.1, a move within 2.2
/// and one from 2.1 to 2.0.
#[tokio::test]
async fn only_a_way_back_from_2_2_makes_its_reads_first() {
    for (from, to) in [
        ("v2.1.8", "v2.2.0-beta.3"),
        ("v2.2.0-beta.3", "v2.2.0-beta.4"),
        ("v2.1.0", "v2.0.1"),
    ] {
        let f = upgradable(from, to);
        publish(&f, to);
        *f.own_app.shut.lock().unwrap() = Some("asked".to_owned());
        let u = upgraded_no_pair_on(f, to, None).await;
        assert_eq!(u.code, 0, "{from} to {to}: {}", u.e);
        let asked = u.calls.iter().any(|c| c.contains("update --check"));
        assert!(!asked, "{from} to {to}: {:#?}", u.calls);
    }
}

/// A code host that stops answering after those reads still leaves the
/// factory drained: the command says to leave it so and to run it again, and
/// names no undrain, since the pushed settings name the gateway no more.
#[tokio::test]
async fn an_update_that_fails_after_the_reads_says_to_leave_the_factory_drained() {
    let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
    let update = update_script(BACK_TO_TWO_ONE);
    user_exits(&f, &["bash", "-c", &update], &[78]);
    let (r, said) = run_tag(&f, &d, BACK_TO_TWO_ONE).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("leave it drained, and run the same command again"),
        "{e}"
    );
    assert!(!e.contains("undrain"), "{e}");
    let again = format!(
        "to go on with {BACK_TO_TWO_ONE}, run sudo industry factory upgrade a --tag {BACK_TO_TWO_ONE}"
    );
    assert!(said.iter().any(|l| l.contains(&again)), "{said:#?}");
    assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    assert_eq!(upgrade_marked(&f, "a"), Ok(true));
}

/// A tarball whose sha256 is not the one its `.sha256` names, or whose
/// signature does not hold against the vendored key, stops the upgrade
/// before the drain and every push: the release is fetched and checked
/// before the bump, so a bad one leaves the factory running, undrained and
/// with `factory.toml` as it was.
#[tokio::test]
async fn a_release_that_fails_its_check_stops_before_any_change() {
    for (why, want, given) in [
        ("the sum is not the one the .sha256 names", "SHA-256", 0u8),
        ("the signature does not hold", "signature", 1),
    ] {
        let f = upgradable("v2.30.0", "v2.31.0");
        if given == 0 {
            let wrong = format!(
                "{}  {}\n",
                "0".repeat(64),
                provision::layout::tehas_tarball("v2.31.0")
            );
            publish_with_sum(&f, "v2.31.0", &wrong);
        } else {
            // The fake keeps the first release it is given for a tag, so
            // each of these is published alone.
            publish_of_key(&f, "v2.31.0", 23);
        }
        let u = upgraded_on(f, "v2.31.0", Some(&upstream_block())).await;
        assert_eq!(u.code, 1, "{why}: {}", u.e);
        assert!(
            u.e.contains(want),
            "the refusal names {want} ({why}): {}",
            u.e
        );
        assert!(
            !u.calls.iter().any(|c| c.contains("tehas@a drain")),
            "the factory is never drained ({why}): {:#?}",
            u.calls
        );
        assert!(
            !u.calls.iter().any(|c| c.contains(&update_cmd("v2.31.0"))),
            "`tehas update` never runs ({why}): {:#?}",
            u.calls
        );
        assert!(u.pushed.is_empty(), "nothing is pushed ({why})");
        assert!(
            !u.calls.iter().any(|c| c.contains("/root/tehas-plugins.")),
            "root runs no step of the release ({why}): {:#?}",
            u.calls
        );
    }
}

/// The refused tarball of an upgrade never reaches the machine at all: the
/// release is fetched and checked before the bump and the drain, so a bad
/// one says no bump, leaves `factory.toml` byte for byte as it was, and
/// runs no drain, no `tehas update`, no installer and no root step. The
/// refusal names the file it came from.
#[tokio::test]
async fn a_refused_tarball_of_an_upgrade_runs_no_installer() {
    let tarball = provision::layout::tehas_tarball("v2.31.0");
    for (why, publish, want) in [
        (
            "the sum is not the one the .sha256 names",
            publish_bad as fn(&Fake, &str, &str),
            tarball.as_str(),
        ),
        (
            "the signature does not hold",
            publish_other_key as fn(&Fake, &str, &str),
            "the signature does not hold",
        ),
    ] {
        let f = upgradable("v2.30.0", "v2.31.0");
        publish(&f, "v2.31.0", &tarball);
        let mut d = Dirs::release("v2.30.0");
        beside_a_listener(&mut d, Some("gw.example.org"));
        on_disk_upstream(&mut d);
        *f.words.lock().unwrap() = Some(upstream_open());
        runs_on(&f, &upstream_block());
        let file = d.repo.join("factories/a/factory.toml");
        let before = std::fs::read(&file).unwrap();
        let (r, said) = run_tag(&f, &d, "v2.31.0").await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{why}: {e}");
        assert!(
            e.contains(want),
            "the refusal names what was refused ({why}): {e}"
        );
        let calls = f.calls();
        assert!(
            !calls.iter().any(|c| c.contains("tehas@a drain")),
            "the factory is never drained ({why}): {calls:#?}"
        );
        assert!(
            !calls.iter().any(|c| c.contains(&update_cmd("v2.31.0"))),
            "`tehas update` never runs ({why}): {calls:#?}"
        );
        assert!(
            !calls.iter().any(|c| c.contains("/install --version")),
            "root runs no installer of the refused release: {calls:#?}"
        );
        assert!(
            !calls.iter().any(|c| c.contains("/root/tehas-plugins.")),
            "no work directory of the refused release: {calls:#?}"
        );
        assert_eq!(
            std::fs::read(&file).unwrap(),
            before,
            "factory.toml is left byte for byte as it was ({why})"
        );
        assert!(
            !said.iter().any(|l| l.contains("now says")),
            "the refusal comes before the bump, so no bump is said: {said:?}"
        );
    }
}

/// What `~/tehas/current` points at is a link under the factory's own
/// home: on an upgrade nothing a login user can write decides what root
/// runs (tehas-app/tehas-industry#2667). Whether the link claims the tag
/// or not, the install after `tehas update` runs no installer and fetches
/// no release of its own: the root step from the release this run checked
/// runs, byte for byte the same either way.
#[tokio::test]
async fn an_upgrade_runs_the_root_step_whichever_way_the_current_link_points() {
    for claims in [true, false] {
        let f = upgradable("v2.30.0", "v2.31.0");
        publish(&f, "v2.31.0");
        // The link answers for itself: it claims the tag, or it does not.
        f.port().guest(move |_, run, _, _| {
            let read = run.who == Who::Root
                && run.cmd.program() == "sh"
                && run
                    .cmd
                    .args()
                    .last()
                    .is_some_and(|a| a.starts_with("test \"$(readlink"));
            read.then(|| ran(if claims { 0 } else { 1 }, b""))
        });
        let u = upgraded_on(f, "v2.31.0", Some(&upstream_block())).await;
        assert_eq!(u.code, 0, "{claims}: {}", u.e);
        assert_eq!(
            root_step_calls(&u.calls),
            root_step_of("v2.31.0", &options_of(URL, &pins(), CERT, KEY), REPO_ON),
            "the root step runs whichever way the link points: {claims}"
        );
        assert!(
            !u.calls.iter().any(|c| c.contains("/install --version")),
            "no installer of the release runs on an upgrade: {:#?}",
            u.calls
        );
        assert!(
            !u.calls
                .iter()
                .any(|c| c.starts_with("port push --recursive ") && c.contains("/tehas-release ")),
            "the install fetches and pushes no release of its own: {:#?}",
            u.calls
        );
    }
}

/// An upgrade whose own `tehas update` fails runs neither the release's
/// installer nor the root step, and says so by the failed command's own
/// words: whether root runs the checked step is told by the exit of
/// this run's update, never what it runs, and a run that did not see it
/// succeed runs neither.
#[tokio::test]
async fn an_upgrade_whose_update_fails_runs_neither_installer_nor_root_step() {
    let f = upgradable("v2.30.0", "v2.31.0");
    publish(&f, "v2.31.0");
    user_exits(&f, &["bash", "-c", &update_script("v2.31.0")], &[1]);
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    *f.words.lock().unwrap() = Some(upstream_open());
    runs_on(&f, &upstream_block());
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains(&update_cmd("v2.31.0")), "{e}");
    let calls = f.calls();
    assert!(
        !calls.iter().any(|c| c.contains("bootstrap.sh plugins")),
        "no root step after a failed update: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("/install --version")),
        "no installer after a failed update: {calls:#?}"
    );
}

/// Run 1 of an upgrade ends at its `tehas update`, which exits 1: the
/// factory is left drained and marked as the upgrade's, and the machine
/// then answers the tag (its own tehas says it, the login user's own
/// program). Run 2 sees that answer with the mark on: the mark says only
/// that an install was left owed, and proves no update of the tag, so
/// run 2 runs `tehas update` again before any root step, and when that
/// step exits 0 the root step runs after it and the upgrade ends
/// undrained (tehas-app/tehas-industry#2667).
#[tokio::test]
async fn a_resumed_upgrade_runs_the_update_again_before_the_root_step() {
    let f = upgradable("v2.30.0", "v2.31.0");
    publish(&f, "v2.31.0");
    user_exits(&f, &["bash", "-c", &update_script("v2.31.0")], &[1, 0]);
    f.answer("tehas@a limit --json", &[no_limit(), a_drain()]);
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    *f.words.lock().unwrap() = Some(upstream_open());
    runs_on(&f, &upstream_block());
    let (r, _) = run_upgrade(&f, &d).await;
    assert_eq!(outcome(r).0, 1, "run 1's update exits 1");
    let (r, said) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 0, "run 2 ends undrained: {e}\nsaid: {said:?}");
    assert!(
        said.iter().any(|l| l.contains("did not finish")),
        "run 2 says it set up again: {said:?}"
    );
    let calls = f.calls();
    let up = update_cmd("v2.31.0");
    assert_eq!(
        calls.iter().filter(|c| c.contains(&up)).count(),
        2,
        "run 1 and run 2 each ran the update once: {calls:#?}"
    );
    let first = at(&calls, &up);
    let second = first
        + 1
        + calls[first + 1..]
            .iter()
            .position(|c| c.contains(&up))
            .expect("the resumed run ran the update again");
    let plugins = at(&calls, "bootstrap.sh plugins");
    assert!(
        second < plugins,
        "the resumed run's own update went before the root step: {calls:#?}"
    );
    assert_eq!(
        root_step_calls(&calls),
        root_step_of("v2.31.0", &options_of(URL, &pins(), CERT, KEY), REPO_ON),
        "the root step ran on the resumed run's own update"
    );
    assert_eq!(f.held("a"), None, "nothing is left drained");
}

/// The other arm of the same question: run 2's own update exits 1 too.
/// No update of this tag exited 0 in either run, so no root step runs in
/// either: the upgrade stops named by the failed step, drained, with the
/// undrain words, and nothing is undrained.
#[tokio::test]
async fn a_resumed_upgrade_whose_update_fails_again_runs_no_root_step() {
    let f = upgradable("v2.30.0", "v2.31.0");
    publish(&f, "v2.31.0");
    user_exits(&f, &["bash", "-c", &update_script("v2.31.0")], &[1]);
    f.answer("tehas@a limit --json", &[no_limit(), a_drain()]);
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    *f.words.lock().unwrap() = Some(upstream_open());
    runs_on(&f, &upstream_block());
    let (r, _) = run_upgrade(&f, &d).await;
    assert_eq!(outcome(r).0, 1, "run 1's update exits 1");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains(&update_cmd("v2.31.0")),
        "named by the update: {e}"
    );
    assert!(
        e.contains("until an upgrade succeeds or `industry factory undrain a`"),
        "said with the undrain words: {e}"
    );
    let calls = f.calls();
    let up = update_cmd("v2.31.0");
    assert_eq!(
        calls.iter().filter(|c| c.contains(&up)).count(),
        2,
        "run 2 ran the update again: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("/root/tehas-plugins.")),
        "no root step of the release ran, in either run: {calls:#?}"
    );
    assert!(!f.ran("tehas@a limit clear"), "never undrained");
    assert!(
        f.did(&Call::SetNote(name(), Note::Drain, "upgrade".to_owned())),
        "the drain stays marked as the upgrade's"
    );
}

// The whole `go` function of the vendored update source, read at the
// pinned tag: its header line to the line that closes it, a `}` at
// column 0. The law below holds the vendored function to these bytes, so
// a later tag pull cannot nest the same-tag answer under another
// condition, or bring or switch ahead of it, without a new reading that
// changes these bytes too.

/// `go` as read at the tag.
const UPDATE_GO: &str = r##"pub(crate) fn go(site: Releases, host: &Host, to: Option<&str>, plan: &mut Plan) -> u8 {
    let check = plan.mode == Mode::Check;
    let installed = installed(host);
    if let Some(moved) = release::repo().and_then(|r| release::moved(&r, release::Holder::Setting))
    {
        say(&format!("release: {moved}"));
    }
    let list = match list(site) {
        Ok(list) => list,
        Err(rc) => return rc,
    };
    if let Some(to) = to {
        if !list.iter().any(|r| r.tag == to) {
            tell(&format!(
                "release: there is no published release {to}; nothing was changed"
            ));
            return 1;
        }
    }
    // A prerelease is never the newest: a host runs one only when it is named
    // with --to.
    let newest = newest(&list).unwrap_or_default().to_string();
    let mut target = match target(&list, to) {
        Some(target) => target.to_string(),
        None => {
            let named = repo().unwrap_or_default();
            tell(&format!(
                "release: {named} has no published release; nothing was changed"
            ));
            return 1;
        }
    };
    let newest_said = if newest.is_empty() { "none" } else { &newest };
    // Named here, before the download directory is made: nothing is written on a
    // machine that has no release to download.
    let arch = match arch() {
        Ok(arch) => arch,
        Err(words) => {
            fault(&words);
            return 1;
        }
    };
    // The notes start at the version the host came from: what is installed, or,
    // for a host that ran from its platform checkout, the tag of that checkout.
    // It has no installed version, so it still switches when the tag is the
    // newest. Without a tag the notes are every release.
    let mut from_note = installed.clone();
    let tag = if installed.is_empty() {
        checkout_tag(&host.checkout())
    } else {
        String::new()
    };
    if tag.is_empty() {
        let was = if installed.is_empty() {
            "none, this host ran from its platform checkout"
        } else {
            &installed
        };
        match ahead(&installed, &newest, &list) {
            Some(lines) if to.is_none() => lines.iter().for_each(|l| say(l)),
            _ => say(&format!("release: installed {was}, newest {newest_said}")),
        }
    } else {
        say(&format!(
            "release: installed none, this host ran from its platform checkout at {tag}, newest {newest_said}"
        ));
        from_note = tag;
    }
    // A checkout ahead of the newest release, on a prerelease, moves to the
    // release of its own tag: the newest would take it back.
    if to.is_none() && installed.is_empty() && !from_note.is_empty() && older(&newest, &from_note) {
        if !list.iter().any(|r| r.tag == from_note) {
            tell(&format!(
                "release: the checkout's {from_note} is newer than the newest release {newest} and is not published; tehas update --to names the release to move to; nothing was changed"
            ));
            return 1;
        }
        say(&format!(
            "release: the checkout's {from_note} is newer than the newest release; it moves to the release of its own tag"
        ));
        target = from_note.clone();
    }
    // A host ahead of the newest release stays where it is.
    if to.is_none() && !installed.is_empty() && older(&newest, &installed) {
        target = installed.clone();
    }
    // --to was held to this before; a host that runs from a checkout can be
    // sent below 2.2 by the newest release too.
    if target != installed && crate::github::names_upstream() {
        if let Some(words) = super::way::back(&target, super::way::running(host)) {
            tell(&words);
            return 78;
        }
    }
    // The prereleases of a version are read as that version's notes, so only
    // the one moved to or from is shown.
    let list: Vec<Published> = list
        .into_iter()
        .filter(|r| !prerelease(&r.tag) || r.tag == target || r.tag == from_note)
        .collect();
    notes(&target, &installed, &from_note, &list);

    let current = host.current();
    let tree = host.home.join("versions").join(&target);
    plan.tree = host.checkout().display().to_string();
    if check {
        if target != installed {
            say(&format!("release: would switch to {target}"));
            if let Some(words) = super::ahead::warning(&from_note, &target, &tree) {
                say(&words);
            }
            plan.found = true;
        }
        // What is installed is checked by the install.sh it came from.
        if fs::symlink_metadata(&current).is_ok_and(|m| m.file_type().is_symlink()) {
            plan.tree = current.display().to_string();
        } else if !host.checkout().join("install.sh").is_file() {
            // No install.sh to ask.
            plan.over = !plan.found;
            return if plan.found {
                tehas_core::exit::NO
            } else {
                tehas_core::exit::OK
            };
        }
        return 0;
    }
    if target == installed {
        say(&format!("release: {installed} is the version installed"));
        plan.tree = current.display().to_string();
        return 0;
    }
    // An instance that follows a pi-rukas line of its own outranks the pin
    // the release carries: when that line's newest release is older or newer
    // than the target's sandbox image can run, the host would take the target's
    // programs with no image that can run them, and every issue started
    // would be parked. Refused before the target is fetched: nothing of this
    // host has been touched. A console before 2.1 has no such check, so the
    // target's settings check below refuses the same line again: that is the
    // one an older console asks before it switches.
    if let Some(words) = instance_follow().and_then(|f| follow_refusal(&f, &target)) {
        tell(&words);
        return 78;
    }
    if first_line(&tree.join("VERSION")) == target {
        say(&format!(
            "release: {target} is on this host from before; it is not downloaded again"
        ));
    } else {
        let rc = bring(site, host, &target, &tree, arch);
        if rc != 0 {
            return rc;
        }
    }
    if let Some(words) = super::ahead::refusal(&from_note, &target, &tree) {
        tell(&words);
        return 78;
    }
    match settings_hold(&tree, SETTINGS_LIMIT) {
        Held::Yes => {}
        Held::Missing => {
            tell(&format!(
                "settings: {target} asks for settings this instance does not have; nothing was switched"
            ));
            return 78;
        }
        Held::Unanswered => {
            tell(&format!(
                "settings: {target} did not say whether this instance has its settings; nothing was switched"
            ));
            return 1;
        }
    }
    let (unknown, unread) = unknown_keys(
        &tree,
        &kept::INSTANCE_ENV.within(Path::new(&instance_dir())),
    );
    for key in unknown {
        tell(&format!(
            "WARN: {}/instance.env sets {key}, which {target} does not know",
            instance_dir()
        ));
    }
    if !unread.is_empty() {
        tell(&format!(
            "WARN: {} could not be searched for {}; whether {target} knows them is not checked",
            tree.display(),
            unread.join(", ")
        ));
    }
    match super::way::whole(&tree, &target).and_then(|()| super::judge::judge(host, &tree, &target))
    {
        Ok(moves) => moves.iter().for_each(|line| say(line)),
        Err((rc, words)) => {
            tell(&words);
            return rc;
        }
    }
    if !switch(host, &target) {
        tell(&format!(
            "release: current could not be pointed at {target}; nothing was installed"
        ));
        return 1;
    }
    let was = if installed.is_empty() {
        "the platform checkout"
    } else {
        &installed
    };
    say(&format!("release: current is {target}, was {was}"));
    plan.tree = current.display().to_string();
    let mut undo = Undo {
        to: target.clone(),
        was: installed.clone(),
        image: None,
    };
    let before = image_id(&host.image);
    match reuse_image(host, &target) {
        Reuse::Done => {
            say(&format!(
                "sandbox: the image {target} ran with is in use again"
            ));
            plan.reused = true;
            undo.image = before;
        }
        Reuse::OtherLayer => say(&format!(
            "sandbox: the image {target} ran with was built from another sandbox.Dockerfile, so it is not put back"
        )),
        Reuse::No => {}
    }
    plan.undo = Some(undo);
    0
}"##;

/// The text of the function in `source` whose header line begins with
/// `header`: that line to the first line that closes it, a `}` at column
/// 0. The bytes of the function, found by its header and never by a line
/// number, so the pin reads wherever the function stands in the file.
/// `name` is the function's name, and the source must define it exactly
/// once: a second header would be pinned in place of the function the law
/// reads, so the law fails by name instead.
fn rust_fn<'t>(source: &'t str, header: &str, name: &str) -> &'t str {
    let definition = format!("fn {name}(");
    let definitions = source
        .lines()
        .filter(|line| line.contains(definition.as_str()))
        .count();
    if definitions != 1 {
        panic!(
            "the vendored update source defines {name} {definitions} times: the law pins one \
             function, so a helper or a second definition of it fails the reading by name"
        );
    }
    let mut start: Option<usize> = None;
    let mut end: Option<usize> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        match start {
            None => {
                if line.starts_with(header) {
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
        panic!(
            "the vendored update source holds no function with header {header:?} closed by a }} at column 0"
        );
    };
    // The closing line's own newline is not part of the span.
    source[start..end]
        .strip_suffix('\n')
        .unwrap_or(&source[start..end])
}

/// Every file of the vendored update module, by name under
/// vendor/tehas/console/ops/src/update/ and SHA-256 read from the bytes
/// vendored at the kit's tag, the one `kit_tag()` reads from the PIN, the
/// whole folder in one table. The same-tag
/// answer is `go` in release.rs, and `installed`, `target`, the early
/// return of the unpack, the `switch` and the `last_three` beside it live
/// in that file too; the update enters the module through mod.rs, whose
/// `prepare` runs `leftover`, which reads through steps.rs, before it
/// calls `go`, and whose `pass` refuses a named `--to` below v2.2 while
/// instance.env names an upstream, which way.rs answers and a tag at or
/// past v2.2 never meets, asks through ahead.rs whether the industry before the
/// host serves the version, which a same-tag update never does, and goes on
/// after the answer through run.rs, which runs
/// the release's install.sh over the tree `go` names, and finish.rs,
/// whose finisher prunes the history the answer leaves. One changed byte
/// in any file of the folder, most of them outside the pinned `go`, can
/// send a same-tag update on to the switch, so the whole folder is
/// pinned and the law keeps the table and the folder equal: a folder that
/// holds a file the table does not name, or lacks one it names, fails.
const UPDATE_PINS: &[(&str, &str)] = &[
    (
        "adapter.rs",
        "a73f3f4165abe3bf764ecd2e83bcebe534fbb8e1275696102f1f1853a01d9c7a",
    ),
    (
        "ahead.rs",
        "20433f98f03067b60230a48b5f10975fc5992c4ab047bf306a8d5df640515afe",
    ),
    (
        "assets.rs",
        "f57736cc0df70f16708c43163febe30afaca1b4d38595b91894a4cbebd3b51e9",
    ),
    (
        "back.rs",
        "cd8315032a1f04e52e285c29feba26eb7568987971b408d4b0236d005de6b87b",
    ),
    (
        "carry.rs",
        "8309a6472fa394e09f27c7fabb9f42fa5ef6c59426db18b6042cb48e908c9020",
    ),
    (
        "checkout.rs",
        "c98fb898a294cc500b068e05f36f35e63256d3585d52c11bc9ed7c0cf712445f",
    ),
    (
        "entry.rs",
        "836f5408f3727635fb4b7b8f2fc986a2b3d7982c75105f186aca32ebc6a9c2d2",
    ),
    (
        "files.rs",
        "fe57c7c2003453a70b35cdec720aacfd319222c1facac79845b01e448dd5ea46",
    ),
    (
        "findings.rs",
        "29f987986162bc22efc281b7ce9876045ca56f5f52c7a86bde44871e5d073c18",
    ),
    (
        "finish.rs",
        "aba0593c7e7130089373413307d2f440d386c581cb52d0e4a55185d4b74fd142",
    ),
    (
        "host.rs",
        "becf0bcd7c74c8156f6602d39ead25e6e767793208e6a3aa61975532f6dcd87a",
    ),
    (
        "judge.rs",
        "39c68038a6c9b475d79d68e0c36ac6b53ffbbb9ba33ab9b80e6cca551ba085fb",
    ),
    (
        "kit.rs",
        "23df44792158d9c27d77c2238e5be7589e6abba95a76ff494f29b70981304f83",
    ),
    (
        "leftovers.rs",
        "e3f219919de51ef80017b89928f29ef076e6a02f07bef343010ee2371737493f",
    ),
    (
        "lock.rs",
        "ef4ab31e5de7d54fcb91e4d05fd9072d4f822b589fd8f169697052010e8fe6a7",
    ),
    (
        "mod.rs",
        "13256b9f15ac488a8e36cd01a4910f43c35ea6f91249b9af6b52b849641c0ae8",
    ),
    (
        "pages.rs",
        "c99c1f3a868510ac3a6464e1e74d533632e54b4cb142afc58b100713f2f5d67d",
    ),
    (
        "pi.rs",
        "4d8e7e46a2a85984f6fb6e42a58819c2ee492e757af89887fb244d974579e72d",
    ),
    (
        "programs.rs",
        "7b0634de20d8bbc9db2c9c655761df2658fb2a24e8034b2e28426f6e522ebbc4",
    ),
    (
        "push.rs",
        "234d1b8b801ffd404b6611d39389fffa2be157e6ecb987c640fedbdf8ef9ba0a",
    ),
    (
        "rehearsal.rs",
        "e72d0b1450cff9cc23d88788899d2a2a380e435cf1afc378e7511f53680e6068",
    ),
    (
        "release.rs",
        "448830c8999828f8dc4d6cc31a65c9c313f527268e1721628367004f0b4e729a",
    ),
    (
        "report.rs",
        "2de36cef7ddcfde1992fefa0d14982a35fc5fe2a43a7e71c2509eb0c19f7af7f",
    ),
    (
        "retired.list",
        "40194d2ffba6bf5465afa62da86ca2428c880bab6f422e254d39cb6e0d8356ea",
    ),
    (
        "root.rs",
        "9598e9fde7b99ff5b187c369ff333ef0f207c88cf12362b154dfafad70ebc443",
    ),
    (
        "run.rs",
        "33f3430e06d3ebbb0a7e4913ab08db2518fb024e5dc342f3e14da3295df55b51",
    ),
    (
        "sandbox.rs",
        "466b883a5fa7ffdeefaa27471a5a0333ba6eaf205fdad4aabba8a455e7085712",
    ),
    (
        "sources.rs",
        "8e3e80f49f6422dd75693688afc0ed98c57566f0997b342aa204c1aeaee72a83",
    ),
    (
        "steps.rs",
        "59d02d9123994ff1ed8ed169266e36c0cb95af774ad657e78a03ea3639aa6dfe",
    ),
    (
        "tree.rs",
        "bf19617047bd67ab5c6656ec3249a46179d503ccfe787b591ba8e705d6f8ae31",
    ),
    (
        "types.rs",
        "dcb3abef2bc44e9dc6da3e88593884784e75d270c4d1f78f50016b2bdb03465b",
    ),
    (
        "wait.rs",
        "32c586248207816d2cbbfc748668f1e7f69d40a26284df38215228f11d8a1eae",
    ),
    (
        "way.rs",
        "0e1fffa106fe23a44bc470876ea649e61185c11439d9ff90e4da6175200b8ff0",
    ),
];

/// A resumed upgrade updates to the tag the machine already runs, so a
/// same-tag update must keep the running release. The proof is the
/// factory's own update module at the pinned tag, which the pull step
/// vendored beside the kit. The whole folder is pinned below, one table
/// of name and SHA-256, because the answer is `go` in release.rs, the
/// module runs through mod.rs to reach it, and the update goes on
/// through the other files of the folder after the answer: a changed
/// byte in any of them fails here and asks for a new reading, and so
/// does a tag that adds a file to the folder or drops one. What stays
/// outside the folder is not pinned here, and is left to the rc chain
/// run on a real host (tehas-app/tehas-industry#2505): the release
/// tree's `install.sh`, which run.rs runs over the tree the answer names
/// and which the pull does not vendor; the `tehas_core` functions `go`
/// calls, `release::repo` and `release::moved` beside the version
/// functions the list reading uses, which are not vendored either; the
/// `TEHAS_UPDATE_FROM` value, set outside the vendored files, which makes
/// the update take `checkout::pull` in place of `go` when it says `git`;
/// and the `update finish` child as built, from these bytes, by the
/// release. The whole of `go` is still read, header to closing brace, so
/// the law says what the answer is and where it stands: the same-tag
/// answer, one block of bytes, stands before the calls to the download
/// and unpack and to the switch, so a rerun at the tag answers where it
/// is before it could move anything, and a second `fn go(` header fails
/// the law by name. The unpack returns at once when `versions/<tag>/VERSION`
/// already names the tag, so nothing is fetched or unpacked again; the
/// switch links `current` at `versions/<tag>` of that same tag; and the
/// prune's `last_three` reads the history from the back and skips a
/// repeated line, so the line a rerun appends keeps the same three
/// versions kept.
#[test]
fn a_same_tag_update_at_the_vendored_tag_keeps_the_running_release() {
    let tag = kit_tag();
    let manifest = include_str!("../../../../vendor/tehas/MANIFEST");
    // The MANIFEST must carry the PIN's own line: a tag pull writes it as
    // its `tag` line, a commit pull of this line as its `commit` line, so
    // the folder, the PIN and this law's machine name one world in every
    // form the pull step takes.
    let pin = include_str!("../../../../vendor/tehas/PIN").trim();
    let tag_line = format!("tag {pin}");
    assert!(
        manifest.lines().any(|l| l == pin || l == tag_line),
        "the vendored update source is the pinned world's: the PIN says \
         {pin:?} and the MANIFEST carries neither that line nor its tag line"
    );
    let update = include_str!("../../../../vendor/tehas/console/ops/src/update/release.rs");
    // The whole function, header to closing brace, pinned byte for byte:
    // a rerun of the pull at another tag that nests the answer under
    // another condition, or calls the switch ahead of it, changes these
    // bytes and fails here first, asking for a new reading of `go`. A
    // second header for it fails by name, so a helper of the same name
    // cannot be pinned in the real function's place.
    let go = rust_fn(update, "pub(crate) fn go(", "go");
    assert!(
        go == UPDATE_GO,
        "the vendored update module changed at {tag}: go differs from the \
         bytes read at the tag and must be read again for a same-tag \
         update to keep the running release"
    );
    // The whole folder, hashed as the pull hashed it: `installed` and
    // `target` stand beside `go` in release.rs, the module enters through
    // mod.rs, and the update goes on through the other files after the
    // answer, so pinning `go` alone would leave them free. The table and
    // the folder must name each other: a file the folder holds that the
    // table lacks fails by name, and so does a table entry the folder no
    // longer holds, which is how a later tag that adds a file to the
    // module, or drops one from it, fails until it is read again.
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/tehas/console/ops/src/update");
    let mut on_disk: Vec<String> = std::fs::read_dir(&folder)
        .unwrap_or_else(|e| panic!("the vendored update folder cannot be listed: {e}"))
        .map(|entry| {
            entry
                .unwrap_or_else(|e| panic!("the vendored update folder cannot be listed: {e}"))
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    on_disk.sort();
    for name in &on_disk {
        assert!(
            UPDATE_PINS.iter().any(|(path, _)| name.as_str() == *path),
            "the vendored update folder holds {name}, which the table does not name: a \
             tag that adds a file to the update module must be read again for a same-tag \
             update to keep the running release"
        );
    }
    for (path, sha) in UPDATE_PINS {
        assert!(
            on_disk.iter().any(|name| name.as_str() == *path),
            "the vendored update folder lacks {path}, which the table names: a tag that \
             drops a file from the update module must be read again for a same-tag update \
             to keep the running release"
        );
        let bytes = std::fs::read(folder.join(path)).unwrap_or_else(|e| {
            panic!("the vendored console/ops/src/update/{path} cannot be read: {e}")
        });
        let digest = common::sha256_hex(&bytes);
        assert!(
            manifest
                .lines()
                .any(|l| l == format!("file {digest} console/ops/src/update/{path}")),
            "the vendored {path} differs from its MANIFEST line, which \
             hashed it {digest}: the folder was edited by hand or the pull went wrong"
        );
        assert!(
            digest == *sha,
            "vendor/tehas/console/ops/src/update/{path} changed at {tag}: the whole \
             file differs from the bytes read at the tag and must be read again for a \
             same-tag update to keep the running release"
        );
    }
    // The whole same-tag answer of `go`, one contiguous block: its test,
    // its say, its plan tree, its return, none of them separable.
    let answer = "if target == installed {\n        \
                  say(&format!(\"release: {installed} is the version installed\"));\n        \
                  plan.tree = current.display().to_string();\n        \
                  return 0;\n    }";
    assert!(
        go.contains(answer),
        "the same-tag answer is no whole block before its return: {tag}"
    );
    // And it stands before the refusals of a pi-rukas the target cannot run
    // and of a store it cannot read, and before the calls that would move
    // the host, so no rerun at its own tag is refused there or reaches the
    // unpack or the switch.
    let answered = go.find(answer).unwrap();
    for owed in [
        "instance_follow().and_then(|f| follow_refusal(&f, &target))",
        "bring(site, host, &target, &tree, arch)",
        "super::way::whole(&tree, &target)",
        "super::judge::judge(host, &tree, &target)",
        "switch(host, &target)",
    ] {
        let called = go
            .find(owed)
            .unwrap_or_else(|| panic!("go never calls {owed}"));
        assert!(
            answered < called,
            "the same-tag answer comes after {owed}, so a rerun can reach it: {tag}"
        );
    }
    // The one refusal that stands before the answer, of a target below
    // v2.2 while instance.env names an upstream, is asked only of a target
    // that is not the version installed, so a rerun at its own tag never
    // reaches it.
    let back = "if target != installed && crate::github::names_upstream() {\n        \
                if let Some(words) = super::way::back(&target, super::way::running(host)) {";
    assert!(
        go.contains(back),
        "go asks the way back of a target that is the version installed: {tag}"
    );
    // mod.rs asks the same of a named --to before `go`, whatever is
    // installed, but `back` answers None for every version at or past
    // v2.2, so a same-tag update at the vendored tag is never refused there.
    let way = include_str!("../../../../vendor/tehas/console/ops/src/update/way.rs");
    assert!(
        way.contains("const WHOLE_SINCE: &str = \"v2.2.0\";")
            && way.contains("if !below(to) {\n        return None;\n    }"),
        "the way back refuses a version at or past v2.2: {tag}"
    );
    let line = tag.strip_prefix('v').and_then(|t| {
        let mut n = t.split(['.', '-']).map(str::parse::<u32>);
        Some((n.next()?.ok()?, n.next()?.ok()?))
    });
    assert!(
        line.is_some_and(|line| line >= (2, 2)),
        "the vendored tag {tag} is below v2.2, where the way back refuses an update that names an upstream"
    );
    // The unpack's early return: a version whose VERSION names the tag is
    // whole already, and is never fetched or unpacked again.
    assert!(
        update.contains(
            "if first_line(&tree.join(\"VERSION\")) == tag {\n        return true;\n    }"
        ),
        "the unpack does not keep a version that is already on the host: {tag}"
    );
    // The switch moves no version bytes: it links current at the versions
    // folder of the very tag, renamed over the old link.
    assert!(
        update.contains(
            "unix_fs::symlink(format!(\"versions/{tag}\"), &new).is_ok()\n        \
             && fs::rename(&new, host.current()).is_ok()"
        ),
        "the switch no longer points current at versions/<tag>: {tag}"
    );
    // The prune's last reads skip a repeat: the history line a rerun
    // appends names a version the last three already hold.
    assert!(
        update.contains("for line in history.lines().rev()")
            && update.contains("if !keep.contains(&line) {"),
        "the prune reads no repeated history line as a fourth version: {tag}"
    );
}

/// The root runs on the machine whose program is `program` and whose last
/// argument is `last` exit 1.
fn root_fails(f: &Fake, program: &'static str, last: &'static str) {
    f.port().guest(move |_, run, _, _| {
        (run.who == Who::Root
            && run.cmd.program() == program
            && run.cmd.args().last().is_some_and(|a| a == last))
        .then(|| ran(1, b""))
    });
}

/// After the root step failed at `step`: the work directory is removed,
/// the client's previous files are put back after it, the push after the
/// update never ran, so instance.env keeps the four lines it had, and
/// setup never ran.
fn put_back_after(u: &Upgraded, step: &str) {
    assert_eq!(u.code, 1, "{}", u.e);
    assert!(
        u.e.contains("the client's files are as they were before the run"),
        "{}",
        u.e
    );
    let failed = at(&u.calls, step);
    let removed = at(&u.calls, &format!("rm -rf -- {WORK}"));
    let back = at(
        &u.calls,
        " back /etc/tehas/upstream-kept /etc/tehas/upstream tehas",
    );
    assert!(failed < removed && removed < back, "{:#?}", u.calls);
    assert_eq!(u.envs.len(), 1, "{:#?}", u.envs);
    assert!(u.envs[0].ends_with(&upstream_block()), "{}", u.envs[0]);
    assert!(!u.calls.iter().any(|c| c.contains("/bin/tehas setup ")));
}

/// A work directory, or a parent of it, that is not root's alone stops the
/// step before anything is pushed into it or unpacked, and it is removed.
#[tokio::test]
async fn a_work_directory_not_root_s_alone_stops_before_the_unpack() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        root_fails(f, "sh", "/");
    })
    .await;
    put_back_after(&u, &format!("sh {WORK} /root /"));
    assert!(!u.calls.iter().any(|c| c.contains(".tar.gz tehas-v2.31.0")));
    assert!(!u.calls.iter().any(|c| c.contains("bootstrap.sh")));
}

/// An archive that holds an entry outside `tehas-<tag>/`, or one with
/// `..`, stops the unpack, and so the step, before plugins runs.
#[tokio::test]
async fn an_archive_entry_outside_the_release_stops_before_plugins() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        root_fails(f, "sh", "tehas-v2.31.0");
    })
    .await;
    put_back_after(&u, ".tar.gz tehas-v2.31.0");
    assert!(!u.calls.iter().any(|c| c.contains("bootstrap.sh")));
}

/// A plugins call that fails puts the previous client files back and
/// leaves instance.env's previous four lines; the work directory is
/// removed before.
#[tokio::test]
async fn a_failed_plugins_call_puts_the_client_files_back_and_keeps_the_lines() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        f.port().guest(|_, run, _, _| {
            (run.who == Who::Root && run.cmd.program().ends_with("/bootstrap.sh"))
                .then(|| ran(78, b""))
        });
    })
    .await;
    put_back_after(&u, "bootstrap.sh plugins tehas");
}

/// The work directory is removed once the step succeeded too, and nothing
/// after the step runs in it.
#[tokio::test]
async fn the_work_directory_is_removed_after_the_step() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    let removed = at(&u.calls, &format!("rm -rf -- {WORK}"));
    assert!(
        !u.calls[removed + 1..].iter().any(|c| c.contains(WORK)),
        "{:#?}",
        u.calls
    );
}

/// The client key's bytes, its base64 and its label are in no call, no
/// line said and no file pushed of the upgrade, the root step among them,
/// but the key's own push.
#[tokio::test]
async fn the_client_key_is_in_no_call_of_the_upgrade() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    let key = std::fs::read_to_string(u.d.root.join("client/client.key")).unwrap();
    let lines: Vec<&str> = key
        .lines()
        .filter(|l| !l.starts_with("-----") && !l.is_empty())
        .collect();
    let label = ["PRIVATE", "KEY"].join(" ");
    let body: String = lines.concat();
    let b64 = {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(&key)
    };
    let leaks = |text: &str| {
        text.contains(key.trim())
            || text.contains(&label)
            || text.contains(&b64)
            || text.contains(&body)
            || lines.iter().any(|l| text.contains(l))
    };
    for c in u.calls.iter().chain(&u.said) {
        assert!(!leaks(c), "{c}");
    }
    for env in &u.envs {
        assert!(!leaks(env), "{env}");
    }
    for (to, bytes) in &u.pushed {
        if to != KEY {
            assert!(
                !leaks(&String::from_utf8_lossy(bytes)),
                "{to} holds the key"
            );
        }
    }
    assert!(
        u.calls
            .iter()
            .any(|c| c.contains("bootstrap.sh plugins tehas"))
    );
}

/// Root's `mktemp` answers `said`.
fn mktemp_says(f: &Fake, said: &'static str) {
    f.port().guest(move |_, run, _, _| {
        (run.who == Who::Root && run.cmd.program() == "mktemp").then(|| ran(0, said.as_bytes()))
    });
}

/// An answer of `mktemp` that is not the directory the template makes
/// stops the step before anything is pushed or unpacked, and a directory
/// of the template's shape it names is removed: here the answer with no
/// newline after it, and one with other words before it.
#[tokio::test]
async fn a_work_directory_named_otherwise_than_the_template_is_removed() {
    for said in [WORK, "made /root/tehas-plugins.k3Jd9QpX2a\n"] {
        let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
            mktemp_says(f, said);
        })
        .await;
        assert_eq!(u.code, 1, "{}", u.e);
        assert!(u.e.contains("mktemp did not answer"), "{}", u.e);
        assert_eq!(
            root_step_calls(&u.calls),
            [
                "mktemp -d /root/tehas-plugins.XXXXXXXXXX".to_owned(),
                format!("rm -rf -- {WORK}"),
            ],
            "{said:?}"
        );
    }
}

/// An answer of `mktemp` that names no directory of the template's shape
/// stops the step and removes nothing: no path it gives can be named safely.
#[tokio::test]
async fn a_mktemp_answer_naming_no_work_directory_removes_nothing() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        mktemp_says(f, "/tmp/elsewhere\n");
    })
    .await;
    assert_eq!(u.code, 1, "{}", u.e);
    assert!(u.e.contains("mktemp did not answer"), "{}", u.e);
    assert!(
        !u.calls.iter().any(|c| c.contains("rm -rf -- /root")
            || c.contains("bootstrap.sh")
            || c.contains("/tmp/elsewhere")),
        "{:#?}",
        u.calls
    );
}

/// A step that fails after the upgrade's root step rendered the unit says
/// the unit carries the new release's lines until the command is run
/// again, which is the way back: here `tehas setup` of the install refuses
/// after the plugins call succeeded.
#[tokio::test]
async fn a_failure_after_the_root_step_says_a_run_again_puts_the_unit_right() {
    let f = upgradable("v2.30.0", "v2.31.0");
    publish(&f, "v2.31.0");
    f.port().guest(|_, run, _, _| {
        (run.who == the_user()
            && run.cmd.program().ends_with("/bin/tehas")
            && run.cmd.args().first().is_some_and(|a| a == "setup"))
        .then(|| ran(78, b""))
    });
    let u = upgraded_on(f, "v2.31.0", Some(&upstream_block())).await;
    assert_eq!(u.code, 1, "{}", u.e);
    assert!(
        u.e.contains("the root's unit carries what the plugins slice of tehas v2.31.0 rendered until the create or upgrade is run again"),
        "{}",
        u.e
    );
    assert!(
        u.calls
            .iter()
            .any(|c| c.contains("/bootstrap.sh plugins tehas")),
        "the plugins call ran: {:#?}",
        u.calls
    );
}

/// A plugins call that succeeded rendered the unit even when removing the
/// work directory after it fails: the error says the unit carries the new
/// release's lines until the command is run again, and the client's files
/// are put back as for any failure before the new lines.
#[tokio::test]
async fn a_failed_removal_after_the_plugins_call_says_a_run_again_puts_the_unit_right() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        root_fails(f, "rm", WORK);
    })
    .await;
    assert_eq!(u.code, 1, "{}", u.e);
    assert!(u.e.contains("remove the work directory"), "{}", u.e);
    assert!(
        u.e.contains("the root's unit carries what the plugins slice of tehas v2.31.0 rendered until the create or upgrade is run again"),
        "{}",
        u.e
    );
    assert!(
        u.calls
            .iter()
            .any(|c| c.contains("/bootstrap.sh plugins tehas")),
        "{:#?}",
        u.calls
    );
}

// --- The manager restart after the root step (#2682) -------------------------

/// The unit of the factory user's own systemd manager, as the machine's
/// user of these tests names it.
const MANAGER: &str = "user@1001.service";

/// Answer a root question of the machine by its whole command line,
/// exiting 0 with `stdout`.
fn manager_says(f: &Fake, words: &str, stdout: &str) {
    let words: Vec<&str> = words.split(' ').collect();
    let cmd = GuestCommand::new(words[0], &words[1..]).unwrap();
    f.port()
        .answer(&a(), &Who::Root, &cmd, &[ran(0, stdout.as_bytes())]);
}

/// Answer a root question of the machine by its whole command line,
/// exiting `code` and saying `said`.
fn manager_exits(f: &Fake, words: &str, code: i32, said: &str) {
    let words: Vec<&str> = words.split(' ').collect();
    let cmd = GuestCommand::new(words[0], &words[1..]).unwrap();
    f.port().answer(
        &a(),
        &Who::Root,
        &cmd,
        &[Ran {
            ended: Ended::Exit(code),
            stdout: Vec::new(),
            said: said.to_owned(),
        }],
    );
}

/// Where the machine records its instances, one file per instance under
/// an id of eight hex digits.
const RECORDS: &str = "/etc/tehas/instances";
/// The id of the factory's own record: the one whose line is the
/// factory's instance path.
const OWN: &str = "1a2b3c4d";
/// The id of another instance the machine may record.
const OTHER: &str = "5e6f7a8b";

/// The instance path of factory `a` on the machine: what industry writes
/// to its pointer, and what tehas's bootstrap records in its file.
fn own_path() -> String {
    provision::create::instance_on_machine("tehas")
}

/// The instance path of another user on the machine.
fn other_path() -> String {
    provision::create::instance_on_machine("other")
}

/// Say what the machine answers for its factory user's manager: the main
/// pid, the record of the factory's own instance and its group's gid, and
/// the groups line of the manager process.
fn manager_at(f: &Fake, groups: &str) {
    manager_says(
        f,
        &format!("systemctl show -p MainPID --value {MANAGER}"),
        "4242\n",
    );
    manager_says(f, &format!("ls -1 -- {RECORDS}"), &format!("{OWN}\n"));
    manager_says(
        f,
        &format!("cat -- {RECORDS}/{OWN}"),
        &format!("{}\n", own_path()),
    );
    manager_says(
        f,
        &format!("getent group tehas-{OWN}"),
        &format!("tehas-{OWN}:x:2002:tehas\n"),
    );
    manager_says(f, "cat -- /proc/4242/status", groups);
}

/// Say what the machine answers when it records two instances: `first`
/// and `second` in the order its `ls` shows them, each record holding the
/// path it is given, each group with a gid of its own (2002 for the
/// factory's own, 3003 for the other), and the groups line `groups` of
/// the manager process.
fn manager_two_records(f: &Fake, first: (&str, &str), second: (&str, &str), groups: &str) {
    manager_says(
        f,
        &format!("systemctl show -p MainPID --value {MANAGER}"),
        "4242\n",
    );
    manager_says(
        f,
        &format!("ls -1 -- {RECORDS}"),
        &format!("{}\n{}\n", first.0, second.0),
    );
    for (id, path) in [first, second] {
        manager_says(f, &format!("cat -- {RECORDS}/{id}"), &format!("{path}\n"));
        let gid = if id == OWN { "2002" } else { "3003" };
        manager_says(
            f,
            &format!("getent group tehas-{id}"),
            &format!("tehas-{id}:x:{gid}:tehas\n"),
        );
    }
    manager_says(f, "cat -- /proc/4242/status", groups);
}

/// On the path, an upgrade whose manager runs and does not hold the
/// group of the instance the machine records restarts it once, after the
/// root step and before the next step run as the user: the root step has
/// just added the factory's user to the group, and the drained factory's
/// units take their groups when the manager starts them.
#[tokio::test]
async fn on_the_path_an_upgrade_restarts_a_manager_that_lacks_the_instance_group() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_at(f, "Name: systemd\nGroups:\t1001\n");
    })
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    in_order(
        &u.calls,
        &[
            "bootstrap.sh plugins tehas",
            &format!("systemctl restart {MANAGER}"),
            "libexec/console settings rules",
            "/bin/tehas setup ",
        ],
    );
    assert_eq!(
        u.calls
            .iter()
            .filter(|c| c.contains(&format!("systemctl restart {MANAGER}")))
            .count(),
        1,
        "exactly one restart: {:#?}",
        u.calls
    );
}

/// On the path, an upgrade whose manager already holds the group the
/// machine records asks the questions and restarts nothing: the manager
/// holds what the root step did not change.
#[tokio::test]
async fn on_the_path_an_upgrade_leaves_a_manager_that_holds_the_group_alone() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_at(f, "Name: systemd\nGroups:\t1001 2002\n");
    })
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert!(
        u.calls
            .iter()
            .any(|c| c.contains(&format!("systemctl show -p MainPID --value {MANAGER}"))),
        "the question was asked: {:#?}",
        u.calls
    );
    assert!(
        u.calls
            .iter()
            .any(|c| c.contains("getent group tehas-1a2b3c4d")),
        "the group was read: {:#?}",
        u.calls
    );
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
        "a manager that holds the group is left alone: {:#?}",
        u.calls
    );
}

/// Off the path an upgrade into the 2.2 line restarts a manager that lacks
/// the group the root step has just made: its units reach the adapter host
/// by that group alone, with an upstream or without. One that holds the
/// group is left alone.
#[tokio::test]
async fn off_the_path_an_upgrade_into_2_2_restarts_a_manager_that_lacks_the_group() {
    for (to, groups, restarts) in [
        ("v2.2.0-beta.1", "1001", 1),
        ("v2.2.0", "1001", 1),
        ("v2.2.0-beta.1", "1001 2002", 0),
    ] {
        let u = upgraded_no_pair("v2.1.3", to, None, |f| {
            manager_at(f, &format!("Name: systemd\nGroups:\t{groups}\n"));
        })
        .await;
        assert_eq!(u.code, 0, "{to}: {}", u.e);
        assert_eq!(
            root_step_calls(&u.calls),
            root_step_of(to, " --upstream direct", REPO_ON),
            "{to}"
        );
        let restart = format!("systemctl restart {MANAGER}");
        assert_eq!(
            u.calls.iter().filter(|c| c.contains(&restart)).count(),
            restarts,
            "{to} with the groups {groups}: {:#?}",
            u.calls
        );
        if restarts == 1 {
            in_order(
                &u.calls,
                &["bootstrap.sh plugins tehas", &restart, "/bin/tehas setup "],
            );
        }
    }
}

/// Off the path an upgrade to a release of before the 2.2 line asks
/// nothing of the manager, as before.
#[tokio::test]
async fn off_the_path_an_upgrade_below_2_2_asks_nothing_of_the_manager() {
    let u = upgraded_no_pair("v2.1.0", "v2.1.3", None, |f| {
        manager_at(f, "Name: systemd\nGroups:\t1001\n");
    })
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert!(
        !u.calls.iter().any(|c| c.contains(MANAGER)),
        "{:#?}",
        u.calls
    );
}

/// With the word open but no upstream named, an upgrade asks nothing of
/// the manager: no question of its state, no question of its main pid,
/// and no restart. The root step of the path it does not take runs as
/// before. The on-path arm shows what the off-path one is held from: on
/// the path, with the manager lacking the group, the restart runs.
#[tokio::test]
async fn with_no_upstream_named_an_upgrade_asks_nothing_of_the_manager() {
    let to = "v2.1.0-beta.2";
    let u = upgraded_no_pair("v2.0.0", to, None, |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert_eq!(root_step_calls(&u.calls), root_step_of(to, "", ""));
    for part in [
        "systemctl is-active",
        "systemctl show -p MainPID",
        &format!("systemctl restart {MANAGER}"),
    ] {
        assert!(
            !u.calls.iter().any(|c| c.contains(part)),
            "{part} in {:#?}",
            u.calls
        );
    }
    // On the path, with the manager answering that it lacks the group,
    // the restart runs: the step is the path's, not the machine's.
    let on_path = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_at(f, "Name: systemd\nGroups:\t1001\n");
    })
    .await;
    assert_eq!(on_path.code, 0, "{}", on_path.e);
    assert!(
        on_path
            .calls
            .iter()
            .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
        "the path gets the restart: {:#?}",
        on_path.calls
    );
}

/// A restart that fails stops the upgrade with the machine's own words,
/// naming the unit, and leaves the factory drained as its other failures
/// after the drain do, naming the way back.
#[tokio::test]
async fn a_failed_manager_restart_stops_the_upgrade_naming_the_unit() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_at(f, "Name: systemd\nGroups:\t1001\n");
        manager_exits(f, &format!("systemctl restart {MANAGER}"), 1, "refused");
    })
    .await;
    assert_eq!(u.code, 1, "the failed restart stops it: {}", u.e);
    assert!(u.e.contains(MANAGER), "{}", u.e);
    assert!(u.e.contains("refused"), "{}", u.e);
    assert!(
        u.e.contains("industry factory undrain a"),
        "the drained factory says how to put it back: {}",
        u.e
    );
    let setup = u.calls.iter().any(|c| c.contains("/bin/tehas setup "));
    assert!(!setup, "setup never ran: {:#?}", u.calls);
}

/// On the path, an upgrade whose machine has no group for the factory's
/// own instance stops with words naming the group: the root step has
/// just made it, and a machine without it is none a restart can fix. The
/// factory is left drained and its other failures after the drain are
/// named, with the way back.
#[tokio::test]
async fn an_upgrade_stops_when_the_machine_has_no_group_for_its_own_instance() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_at(f, "Name: systemd\nGroups:\t1001\n");
        manager_exits(f, "getent group tehas-1a2b3c4d", 2, "");
    })
    .await;
    assert_eq!(u.code, 1, "the missing group stops the command: {}", u.e);
    assert!(
        u.e.contains("the machine has no group tehas-1a2b3c4d"),
        "the words name the group: {}",
        u.e
    );
    assert!(
        u.e.contains("industry factory undrain a"),
        "the drained factory says how to put it back: {}",
        u.e
    );
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
        "nothing restarts: {:#?}",
        u.calls
    );
}

/// On the path, a `getent` that exits 1 has no database to read or no
/// argument: no answer at all, and the upgrade stops with the machine's
/// words, drained as its other failures after the drain do.
#[tokio::test]
async fn an_upgrade_stops_when_getent_cannot_answer_for_the_group() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_at(f, "Name: systemd\nGroups:\t1001\n");
        manager_exits(
            f,
            "getent group tehas-1a2b3c4d",
            1,
            "Unknown database: groupss",
        );
    })
    .await;
    assert_eq!(u.code, 1, "no answer stops the command: {}", u.e);
    assert!(
        u.e.contains("Unknown database: groupss"),
        "the machine's own words: {}",
        u.e
    );
    assert!(
        u.e.contains("industry factory undrain a"),
        "the drained factory says how to put it back: {}",
        u.e
    );
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
        "nothing restarts: {:#?}",
        u.calls
    );
}

/// On the path, an upgrade whose manager holds the group of the factory's
/// own instance restarts nothing when another instance's group is missing
/// from it, and does not even ask that group: the root step made the
/// factory's own group, and no other record asks for a restart.
#[tokio::test]
async fn on_the_path_an_upgrade_ignores_another_instance_group() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_two_records(
            f,
            (OTHER, &other_path()),
            (OWN, &own_path()),
            "Name: systemd\nGroups:\t1001 2002\n",
        );
    })
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    assert!(
        u.calls
            .iter()
            .any(|c| c.contains(&format!("getent group tehas-{OWN}"))),
        "the own group was read: {:#?}",
        u.calls
    );
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains(&format!("getent group tehas-{OTHER}"))),
        "the other group was never asked: {:#?}",
        u.calls
    );
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
        "a manager that holds its own group is left alone: {:#?}",
        u.calls
    );
}

/// On the path, an upgrade whose manager lacks the group of the factory's
/// own instance restarts it once when every other record's group is held,
/// whichever order the records come in: its own record is the one whose
/// line names the factory's instance path, not the first.
#[tokio::test]
async fn on_the_path_an_upgrade_restarts_for_its_own_record_alone() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_two_records(
            f,
            (OTHER, &other_path()),
            (OWN, &own_path()),
            "Name: systemd\nGroups:\t1001 3003\n",
        );
    })
    .await;
    assert_eq!(u.code, 0, "{}", u.e);
    in_order(
        &u.calls,
        &[
            "bootstrap.sh plugins tehas",
            &format!("systemctl restart {MANAGER}"),
            "libexec/console settings rules",
            "/bin/tehas setup ",
        ],
    );
    assert_eq!(
        u.calls
            .iter()
            .filter(|c| c.contains(&format!("systemctl restart {MANAGER}")))
            .count(),
        1,
        "exactly one restart: {:#?}",
        u.calls
    );
}

/// On the path, an upgrade whose records name no factory's instance path
/// stops naming the record directory and the path: on the path the root
/// step has just recorded it there, so its absence is not a machine
/// industry knows. Nothing restarts, no group is asked, and the drained
/// factory says how to put it back.
#[tokio::test]
async fn an_upgrade_stops_when_no_record_names_the_instance_path() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_says(
            f,
            &format!("systemctl show -p MainPID --value {MANAGER}"),
            "4242\n",
        );
        manager_says(
            f,
            "cat -- /proc/4242/status",
            "Name: systemd\nGroups:\t1001\n",
        );
        manager_says(f, &format!("ls -1 -- {RECORDS}"), &format!("{OTHER}\n"));
        manager_says(
            f,
            &format!("cat -- {RECORDS}/{OTHER}"),
            &format!("{}\n", other_path()),
        );
    })
    .await;
    assert_eq!(u.code, 1, "the missing record stops the command: {}", u.e);
    assert!(u.e.contains(RECORDS), "the words name the records: {}", u.e);
    assert!(
        u.e.contains(&own_path()),
        "the words name the path: {}",
        u.e
    );
    assert!(
        u.e.contains("industry factory undrain a"),
        "the drained factory says how to put it back: {}",
        u.e
    );
    assert!(
        !u.calls.iter().any(|c| c.contains("getent group")),
        "no group was asked: {:#?}",
        u.calls
    );
    assert!(
        !u.calls
            .iter()
            .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
        "nothing restarts: {:#?}",
        u.calls
    );
}

/// On the path, an upgrade whose record directory is empty stops with the
/// same words: the root step records there too, and an empty one knows no
/// instance of the factory.
#[tokio::test]
async fn an_upgrade_stops_when_the_record_directory_holds_nothing() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
        manager_says(
            f,
            &format!("systemctl show -p MainPID --value {MANAGER}"),
            "4242\n",
        );
        manager_says(
            f,
            "cat -- /proc/4242/status",
            "Name: systemd\nGroups:\t1001\n",
        );
        manager_says(f, &format!("ls -1 -- {RECORDS}"), "");
    })
    .await;
    assert_eq!(u.code, 1, "the empty directory stops the command: {}", u.e);
    assert!(u.e.contains(RECORDS), "the words name the records: {}", u.e);
    assert!(
        u.e.contains(&own_path()),
        "the words name the path: {}",
        u.e
    );
    assert!(
        u.e.contains("industry factory undrain a"),
        "the drained factory says how to put it back: {}",
        u.e
    );
}

/// On the path, an upgrade whose manager answers MainPID `0`, or nothing
/// at all, does not run it: no manager runs, and nothing here starts one.
/// Not even the records are read.
#[tokio::test]
async fn an_upgrade_leaves_a_manager_without_a_main_pid_alone() {
    for answer in ["0\n", ""] {
        let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |f| {
            manager_says(
                f,
                &format!("systemctl show -p MainPID --value {MANAGER}"),
                answer,
            );
            // The answers of a questioner that reads on: none of them
            // is taken while the machine says no manager runs, and the
            // status is named by the pid the machine itself answered.
            let pid = answer.trim_end();
            manager_says(f, &format!("ls -1 -- {RECORDS}"), &format!("{OWN}\n"));
            manager_says(
                f,
                &format!("cat -- {RECORDS}/{OWN}"),
                &format!("{}\n", own_path()),
            );
            manager_says(
                f,
                &format!("getent group tehas-{OWN}"),
                &format!("tehas-{OWN}:x:2002:tehas\n"),
            );
            manager_says(
                f,
                &format!("cat -- /proc/{pid}/status"),
                "Name: systemd\nGroups:\t1001\n",
            );
        })
        .await;
        assert_eq!(u.code, 0, "the answer {answer:?}: {}", u.e);
        assert!(
            !u.calls
                .iter()
                .any(|c| c.contains(&format!("systemctl restart {MANAGER}"))),
            "the answer {answer:?} is no manager to restart: {:#?}",
            u.calls
        );
        assert!(
            !u.calls
                .iter()
                .any(|c| c.contains(&format!("ls -1 -- {RECORDS}"))),
            "the answer {answer:?} asks no record: {:#?}",
            u.calls
        );
    }
}

/// `industry factory upgrade --no-drain` follows the create's rule for
/// the manager's restart (tehas-app/tehas-industry#3147): it never
/// restarts the manager of a factory it has not drained. With the word
/// closed it runs `tehas update` alone, so not even a manager that lacks
/// the group of the instance it runs beside a cycle is asked about or
/// restarted; with the vendored kit's words, which open it, it is refused
/// with 64 before anything is asked.
#[tokio::test]
async fn a_no_drain_upgrade_never_restarts_the_manager() {
    for words in [closed_words(), factory_api::kit_words()] {
        let mut d = Dirs::release("v2.31.0");
        beside_a_listener(&mut d, Some("gw.example.org"));
        let f = upgradable("v2.30.0", "v2.31.0");
        *f.words.lock().unwrap() = Some(words.clone());
        manager_at(&f, "Name: systemd\nGroups:\t1001\n");
        let (r, _) = run_upgrade_with(&f, &d, true).await;
        let (code, e) = outcome(r);
        let open = words.contains(&factory_api::ADAPTER_UPSTREAM);
        assert_eq!(code, if open { 64 } else { 0 }, "{e}");
        let calls = f.calls();
        for part in [
            "systemctl show -p MainPID",
            "systemctl --user list-units",
            "systemctl restart user@",
            "bootstrap.sh plugins",
        ] {
            assert!(
                !calls.iter().any(|c| c.contains(part)),
                "{part} in {calls:#?}"
            );
        }
        assert!(!f.ran("tehas@a drain"), "no drain is placed");
    }
}

// --- The road's gate before the bump: the three calls (I-P18b) -----------

/// The kit words with the login's word open beside the upstream's.
fn login_open() -> Vec<&'static str> {
    let mut words = upstream_open();
    words.push(ADAPTER_UPSTREAM_LOGIN);
    words
}

/// The upgrade of a factory on the gateway road asks the road's three
/// calls with its other pre-bump checks: a refusal at any of them ends
/// the command as its own failure, exit 1, with `factory.toml` as it
/// was, nothing pushed, no drain asked and the factory running.
async fn gate_stops_the_upgrade(e_want: &str, o: Option<Outcome>, world: Option<World>) {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let file = d.repo.join("factories/a/factory.toml");
    let before = std::fs::read(&file).unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(login_open());
    if let Some(w) = world {
        *f.cred.lock().unwrap() = Some(w);
    }
    if let Some(o) = o {
        *f.cred_refusal.lock().unwrap() = Some(o);
    }
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(r);
    let calls = f.calls();
    assert_eq!(
        code, 1,
        "the road's refusal is the command's, never 78: {e}"
    );
    assert!(e.contains(e_want), "{e}");
    assert!(
        !calls.iter().any(|c| c.contains("tehas@a drain")),
        "never drained: {calls:#?}"
    );
    assert!(f.port().pushed().is_empty(), "nothing pushed");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "factory.toml is left byte for byte as it was"
    );
    assert!(
        !said.iter().any(|l| l.contains("now says")),
        "the refusal comes before the bump, so no bump is said: {said:?}"
    );
    assert_eq!(
        machine(&f, "a"),
        Ok(Machine::Running),
        "the factory is left running and undrained"
    );
}

/// The other call refused: an App the site does not have installed on
/// the project ends the command with its line, and the factory is
/// running, undrained and unbumped as much as for the site that is down.
#[tokio::test]
async fn an_uninstalled_app_stops_the_upgrade_before_the_bump_and_the_drain() {
    gate_stops_the_upgrade(
        "is not installed on",
        None,
        Some(
            World::new()
                .named(ROAD_REPO)
                .with_app(ROAD_LOGIN, &provision::releases::ROAD_GRANTS),
        ),
    )
    .await;
}

/// A login of a shape the fifth line refuses stops the upgrade with the
/// gate's other answers, before the bump and the drain, as in 2.1: met in
/// the push after them it leaves the factory drained.
#[tokio::test]
async fn a_login_of_a_refused_shape_stops_the_upgrade_before_the_bump_and_the_drain() {
    for (login, why) in [
        ("acme_industry[bot]", "its slug is not one the queue takes"),
        ("acme.industry[bot]", "its slug is not one the queue takes"),
        ("acme-industry", "is not a bot login"),
    ] {
        gate_stops_the_upgrade(
            why,
            None,
            Some(
                World::new()
                    .named(ROAD_REPO)
                    .with_app(login, &provision::releases::ROAD_GRANTS)
                    .install(ROAD_REPO, "9876543210"),
            ),
        )
        .await;
    }
}

/// The login's line goes only to a release that reads it: v2.1.0-beta.3
/// takes the four lines and refuses to load a file with the fifth, so the
/// push before its `tehas update` leaves the line out, and the push of the
/// release it moves to writes it.
#[tokio::test]
async fn on_the_path_the_push_before_the_update_carries_what_the_running_release_takes() {
    for (from, login) in [
        ("v2.1.0-beta.3", false),
        ("v2.1.0-beta.6", true),
        ("v2.1.0-rc.2", true),
    ] {
        let f = upgradable(from, "v2.2.0");
        publish(&f, "v2.2.0");
        *f.words.lock().unwrap() = Some(login_open());
        runs_on(&f, &upstream_block());
        let mut d = Dirs::release("v2.2.0");
        beside_a_listener(&mut d, Some("gw.example.org"));
        let (r, _) = run_upgrade(&f, &d).await;
        assert_eq!(outcome(r), (0, String::new()), "{from}");
        let envs = pushed_envs(&f);
        let block = if login {
            login_block()
        } else {
            upstream_block()
        };
        assert!(envs[0].ends_with(&block), "{from}: {}", envs[0]);
        assert!(envs[1].ends_with(&login_block()), "{from}: {}", envs[1]);
    }
}

/// A site that is down takes the command's failure, exit 1, and never
/// the settings' 78.
#[tokio::test]
async fn a_site_that_is_down_stops_the_upgrade_with_the_failure_not_the_settings() {
    gate_stops_the_upgrade(
        "site is down or does not answer in time",
        Some(Outcome::Unavailable {
            why: tehas_ports::Passing::Unreachable,
            sent: tehas_ports::Sent::No,
        }),
        None,
    )
    .await;
}

/// What a host answers for a call its upstream did not serve.
fn unreachable_site() -> Outcome {
    Outcome::Unavailable {
        why: tehas_ports::Passing::Unreachable,
        sent: tehas_ports::Sent::Maybe,
    }
}

/// A factory on the gateway road, to be upgraded to v2.2.0.
fn on_the_road() -> (Fake, Dirs) {
    let f = upgradable("v2.1.0-rc.2", "v2.2.0");
    publish(&f, "v2.2.0");
    *f.words.lock().unwrap() = Some(login_open());
    runs_on(&f, &upstream_block());
    let mut d = Dirs::release("v2.2.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    (f, d)
}

/// Whose key the factory holds, the gate of the road, the release and the token
/// of a way back are asked again before the drain while their failure is one that
/// passes, as a create asks again: every wait is over before the tag is written
/// and before the factory is drained, and the upgrade goes on to its end. Two
/// other reads before the drain are asked once: the factory's own `tehas update
/// --check` on a way back, and the tags of the plugins by git.
#[tokio::test]
async fn an_upgrade_asks_a_passing_failure_again_before_its_bump_and_its_drain() {
    let own = |mut d: Dirs| {
        own_app(&mut d, &other_key_b64());
        let f = upgradable("v2.30.0", "v2.31.0");
        *f.own_app.says.lock().unwrap() = Err(unreachable_site());
        (f, d, Some("v2.31.0"))
    };
    let road = |set: &dyn Fn(&Fake)| {
        let (f, d) = on_the_road();
        set(&f);
        (f, d, None)
    };
    let back = || {
        let (f, d) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
        *f.own_app.says.lock().unwrap() = Err(unreachable_site());
        (f, d, Some(BACK_TO_TWO_ONE))
    };
    let busy = |f: &Fake| {
        *f.cred_refusal.lock().unwrap() = Some(unreachable_site());
        *f.cred_cause.lock().unwrap() = Some("upstream busy");
    };
    let site = "the site could not be reached";
    for (case, (f, d, tag), cause) in [
        ("the gate of the road", road(&busy), "upstream busy"),
        (
            "the release",
            road(&|f| *f.code_down.lock().unwrap() = 2),
            site,
        ),
        ("whose key it is", own(Dirs::release("v2.30.0")), site),
        ("the same from a checkout", own(Dirs::new("v2.30.0")), site),
        ("the token of a way back", back(), site),
    ] {
        *f.mended_after.lock().unwrap() = Some(2);
        let (r, said) = run_at(&f, &d, false, tag).await;
        assert_eq!(outcome(r), (0, String::new()), "{case}");
        assert_eq!(f.pauses(), ["pause 30", "pause 60"], "{case}");
        let calls = f.calls();
        let waited = calls.iter().rposition(|c| c.starts_with("pause "));
        let drained = calls.iter().position(|c| c.starts_with("tehas@a drain"));
        assert!(drained.is_some() && waited < drained, "{case}: {calls:#?}");
        let again: Vec<usize> = (0..said.len())
            .filter(|i| said[*i].contains("trying again in"))
            .collect();
        assert_eq!(again.len(), 2, "{case}: {said:#?}");
        let first = &said[again[0]];
        let words = format!("{cause}; trying again in 30s (2 of 4)");
        assert!(first.ends_with(&words), "{case}: {first}");
        let bump = said.iter().position(|l| l.contains("now says"));
        assert_eq!(bump.is_some(), tag.is_some(), "{case}: {said:#?}");
        assert!(bump.is_none_or(|b| again[1] < b), "{case}: {said:#?}");
    }
}

/// A gateway that stays busy ends the upgrade after its last try, by that
/// word: the site is not called down. An interrupt ends the waits at once.
/// Nothing is changed by either.
#[tokio::test]
async fn an_upgrade_beside_a_busy_gateway_says_busy_and_changes_nothing() {
    let last = format!(
        "the adapter's app of the gateway road on {ROAD_REPO}: the gateway is busy; nothing was \
         touched (the last of 4 tries ended in: upstream busy); the command can be run again"
    );
    let cut = format!(
        "interrupted before: another try of the adapter's app of the gateway road on \
         {ROAD_REPO}: upstream busy"
    );
    for (stop, waits, says) in [
        (None, vec!["pause 30", "pause 60", "pause 90"], last),
        (Some("pause 30"), vec!["pause 30"], cut),
    ] {
        let (f, d) = on_the_road();
        *f.cred_refusal.lock().unwrap() = Some(unreachable_site());
        *f.cred_cause.lock().unwrap() = Some("upstream busy");
        *f.cut.lock().unwrap() = stop;
        assert_eq!(own_app_stops(&f, &d, Some("v2.2.0")).await, says);
        assert_eq!(f.pauses(), waits);
    }
}

/// A budget that runs out between two files of the release's download ends the
/// upgrade at once, before the tag is written and before the drain. The code
/// host refuses a file with a 403 then, and the words are those of any refused
/// call; an answer that names the budget is said with its end.
#[tokio::test]
async fn an_upgrade_whose_budget_ends_in_the_download_says_these_words() {
    let release = "download tehas v2.2.0 from tehas-app/tehas-factory: the release v2.2.0 of \
                   tehas-app/tehas-factory";
    let spent = fake::Fault::Spent {
        pool: tehas_ports::Pool::Calls,
        until: tehas_ports::At::new(1_797_948_540),
    };
    for (fault, words) in [
        (fake::Fault::Forbidden, "this actor may not do this"),
        (
            spent,
            "the code host's budget for reads without a token from this host's address, which \
             every program on the address shares, is spent until 2026-12-22T14:09:00Z: the read \
             changed nothing, and the command can be run again then",
        ),
    ] {
        let (f, d) = on_the_road();
        *f.second_file.lock().unwrap() = Some(fault);
        let e = own_app_stops(&f, &d, Some("v2.2.0")).await;
        assert_eq!(e, format!("{release}: {words}"));
        assert!(f.pauses().is_empty(), "asked once: {:?}", f.pauses());
    }
}

/// All reads of one upgrade share the three waits: what one read has used is
/// gone for the next, and the upgrade ends after 30, 60 and 90 s in all.
#[tokio::test]
async fn the_reads_of_one_upgrade_share_one_set_of_waits() {
    let release = |f: &Fake| *f.code_down.lock().unwrap() = 9;
    let (gate, d) = on_the_road();
    *gate.cred_refusal.lock().unwrap() = Some(unreachable_site());
    *gate.cred_cause.lock().unwrap() = Some("upstream busy");
    *gate.mended_after.lock().unwrap() = Some(2);
    release(&gate);
    let (key, mut own) = on_the_road();
    own_app(&mut own, &other_key_b64());
    *key.own_app.says.lock().unwrap() = Err(unreachable_site());
    *key.mended_after.lock().unwrap() = Some(1);
    release(&key);
    let (back, to) = before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE);
    *back.code_down.lock().unwrap() = 1;
    *back.own_app.says.lock().unwrap() = Err(unreachable_site());
    let fetch = "download tehas v2.2.0";
    for (case, f, d, tag, last) in [
        ("the gate, then the release", gate, d, "v2.2.0", fetch),
        ("whose key, then the release", key, own, "v2.2.0", fetch),
        (
            "the release, then the token of a way back",
            back,
            to,
            BACK_TO_TWO_ONE,
            "a token of the adapter's app for acme/a",
        ),
    ] {
        let e = own_app_stops(&f, &d, Some(tag)).await;
        assert_eq!(f.pauses(), ["pause 30", "pause 60", "pause 90"], "{case}");
        assert!(e.starts_with(last), "{case}: {e}");
        assert!(e.contains("the last of 4 tries"), "{case}: {e}");
    }
}

/// The two calls are asked before the bump, in their order: the App's
/// facts first, the mint of the proof last. A gate that passes hands the
/// run to the served release read: the fetch follows the gate and holds
/// before the bump, and the upgrade goes on past it.
#[tokio::test]
async fn the_gate_is_asked_before_the_bump_and_in_its_order() {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(login_open());
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    let download = said
        .iter()
        .position(|l| l == "download tehas v2.31.0 from tehas-app/tehas-factory")
        .expect("the served reader fetched the release the install works from");
    let bump = said
        .iter()
        .position(|l| l.ends_with("now says v2.31.0"))
        .expect("the run reached its bump");
    assert!(download < bump, "the fetch holds before the bump: {said:?}");
    assert_eq!(
        *f.cred_calls.lock().unwrap(),
        ["app", "mint"],
        "the two calls, in their order, once each"
    );
    let _ = outcome(r);
}

// --- The crossing refused: no upgrade carries a plain factory over (#2907) ----

/// What the tagged upgrade of a factory whose settings name the pair did,
/// beside a named listener and with the word open, from a release that
/// takes the upstream: the machine's `instance.env` holds `file` when it
/// is given, and is nowhere when it is not.
struct Crossing {
    /// The exit code and what the upgrade said it stopped on ([`outcome`]).
    code: u8,
    e: String,
    calls: Vec<String>,
    said: Vec<String>,
    pushed: Vec<(String, Vec<u8>)>,
    /// The credential calls made, in their order.
    cred_calls: Vec<String>,
    /// `factory.toml` as it stood before the run, and as it stands after.
    toml_before: Vec<u8>,
    toml_after: Vec<u8>,
    /// What the machine is, once the run has ended.
    state: Result<Machine, String>,
}

/// [`Crossing`] of a run with `--tag v2.31.0`: the factory runs v2.30.0,
/// its `instance.env` holding `file` when given.
async fn crossing(file: Option<&str>) -> Crossing {
    let mut d = Dirs::release("v2.30.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    on_disk_upstream(&mut d);
    let toml = d.repo.join("factories/a/factory.toml");
    let toml_before = std::fs::read(&toml).unwrap();
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    if let Some(file) = file {
        runs_on(&f, file);
    }
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(r);
    Crossing {
        code,
        e,
        calls: f.calls(),
        said,
        pushed: f
            .port()
            .pushed()
            .into_iter()
            .chain(f.port().bodies())
            .map(|(_, to, bytes)| (to.as_str().to_owned(), bytes))
            .collect(),
        cred_calls: f.cred_calls.lock().unwrap().clone(),
        toml_before,
        toml_after: std::fs::read(&toml).unwrap(),
        state: machine(&f, "a"),
    }
}

/// [`Crossing`] of a run at the tag the file already names: the factory
/// holds `v2.31.0` in `factory.toml` and its machine runs `v2.31.0`, and the
/// run is given `--tag v2.31.0` again; the machine's `instance.env` holds
/// `file` when it is given.
async fn crossing_at(file: Option<&str>) -> Crossing {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    on_disk_upstream(&mut d);
    let toml = d.repo.join("factories/a/factory.toml");
    let toml_before = std::fs::read(&toml).unwrap();
    let f = upgradable("v2.31.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    if let Some(file) = file {
        runs_on(&f, file);
    }
    let (r, said) = run_tag(&f, &d, "v2.31.0").await;
    let (code, e) = outcome(r);
    Crossing {
        code,
        e,
        calls: f.calls(),
        said,
        pushed: f
            .port()
            .pushed()
            .into_iter()
            .chain(f.port().bodies())
            .map(|(_, to, bytes)| (to.as_str().to_owned(), bytes))
            .collect(),
        cred_calls: f.cred_calls.lock().unwrap().clone(),
        toml_before,
        toml_after: std::fs::read(&toml).unwrap(),
        state: machine(&f, "a"),
    }
}

/// What every refusal of the crossing holds to, each before the bump:
/// the factory undrained and running, nothing pushed, `factory.toml`
/// byte for byte as it was, no bump and no fetch said, and the road's
/// gate standing behind the read of the machine.
fn nothing_was_touched(u: &Crossing) {
    assert!(
        !u.calls.iter().any(|c| c.contains("tehas@a drain")),
        "never drained: {:#?}",
        u.calls
    );
    assert!(u.pushed.is_empty(), "nothing pushed: {:#?}", u.pushed);
    assert_eq!(
        u.toml_after, u.toml_before,
        "factory.toml is left byte for byte as it was"
    );
    assert!(
        !u.said.iter().any(|l| l.contains("now says")),
        "the refusal comes before the bump, so no bump is said: {:?}",
        u.said
    );
    assert!(
        !u.said.iter().any(|l| l.starts_with("download tehas")),
        "the refusal comes before the release fetch: {:?}",
        u.said
    );
    assert!(
        u.cred_calls.is_empty(),
        "the read of the machine stands before the road's gate: {:?}",
        u.cred_calls
    );
    assert_eq!(u.state, Ok(Machine::Running), "the factory keeps running");
}

/// The refusal of a plain factory whose settings name the pair: a settings
/// refusal that says what to do, and nothing touched.
fn the_crossing_was_refused(u: &Crossing) {
    assert_eq!(
        u.code, 78,
        "a settings refusal, having written nothing: {}",
        u.e
    );
    assert!(
        u.e.starts_with("a: "),
        "the factory's name opens it: {}",
        u.e
    );
    assert!(
        u.e.contains("does not move a running factory to the gateway"),
        "(i) the release does not carry it over: {}",
        u.e
    );
    assert!(
        u.e.contains(
            "take adapter_client_cert, adapter_client_key and adapter_spki out of \
             factories/a/factory.toml"
        ) && u.e.contains("key of the adapter's app"),
        "(ii) what to do, and what the upgrade then keeps: {}",
        u.e
    );
    assert!(
        u.e.contains("no bump, no drain, no archive, no push"),
        "(iii) nothing was changed: {}",
        u.e
    );
    nothing_was_touched(u);
}

/// The crossing this release does not take: a factory that ran plain, its
/// settings naming the pair, is refused before the bump as a settings
/// refusal, exit 78, the factory's name opening the sentence that says
/// the release does not move a running factory to the gateway, what to do
/// instead, and that nothing was changed. The factory keeps running.
#[tokio::test]
async fn a_plain_factory_that_names_the_pair_is_refused_before_the_bump_and_keeps_running() {
    let u = crossing(Some("TEHAS_MAX_CYCLES=3\n")).await;
    the_crossing_was_refused(&u);
}

/// The factory already on the road is asked its lines with the other
/// pre-bump checks: one cat of its `instance.env` for the whole run,
/// before the drain, and the push before `tehas update` writes those
/// lines back byte for byte from that one read.
#[tokio::test]
async fn an_on_the_road_upgrade_is_asked_its_lines_before_the_bump() {
    let u = upgraded("v2.30.0", "v2.31.0", Some(&upstream_block()), |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    let cat = format!("cat -- {INSTANCE_ENV}");
    let asked: Vec<&String> = u.calls.iter().filter(|c| c.contains(&cat)).collect();
    assert_eq!(
        asked.len(),
        1,
        "the machine is asked its lines once: {:#?}",
        u.calls
    );
    in_order(&u.calls, &[&cat, "tehas@a drain --wait"]);
    assert!(
        u.envs[0].ends_with(&upstream_block()),
        "the push before the update writes the lines of that one read back: {}",
        u.envs[0]
    );
}

/// A file that sets some of the four and not the others is the read's own
/// refusal, in its own words, and it stops the upgrade before the bump:
/// industry would not give the factory back what it does not run on.
#[tokio::test]
async fn an_upstream_file_that_sets_some_of_the_four_lines_stops_the_upgrade_before_the_bump() {
    let part = format!(
        "TEHAS_ADAPTER_UPSTREAM=\"{URL}\"\nTEHAS_ADAPTER_UPSTREAM_SPKI=\"{} {}\"\n",
        "11".repeat(32),
        "22".repeat(32)
    );
    let u = crossing(Some(&part)).await;
    assert_eq!(
        u.code, 1,
        "the machine's own refusal, never the settings' 78: {}",
        u.e
    );
    assert!(
        u.e.starts_with("read the adapter upstream the factory runs on: "),
        "the read's own words, no new ones: {}",
        u.e
    );
    assert!(
        u.e.contains("sets some of the adapter upstream's four lines and not the others"),
        "{}",
        u.e
    );
    assert!(
        u.e.contains(INSTANCE_ENV),
        "the refusal names the file: {}",
        u.e
    );
    nothing_was_touched(&u);
}

/// A line written otherwise than industry writes it is the read's other
/// own refusal, in its own words, and it too stops the upgrade before
/// the bump.
#[tokio::test]
async fn an_upstream_line_written_otherwise_than_industry_writes_it_stops_the_upgrade_before_the_bump()
 {
    let written = upstream_block().replace(
        &format!("TEHAS_ADAPTER_UPSTREAM_CERT=\"{CERT}\""),
        "TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/${HOME}.pem\"",
    );
    let u = crossing(Some(&written)).await;
    assert_eq!(
        u.code, 1,
        "the machine's own refusal, never the settings' 78: {}",
        u.e
    );
    assert!(
        u.e.starts_with("read the adapter upstream the factory runs on: "),
        "the read's own words, no new ones: {}",
        u.e
    );
    assert!(
        u.e.contains("sets TEHAS_ADAPTER_UPSTREAM_CERT otherwise than industry writes it"),
        "{}",
        u.e
    );
    nothing_was_touched(&u);
}

/// The machine, or its file, that cannot be read: the refusal says the
/// read failed, in the read's own words, and stops before the bump. It
/// never calls such a factory one that holds no lines.
#[tokio::test]
async fn an_instance_env_that_cannot_be_read_stops_the_upgrade_and_says_the_read() {
    let u = crossing(None).await;
    assert_eq!(
        u.code, 1,
        "the machine's own refusal, never the settings' 78: {}",
        u.e
    );
    assert!(
        u.e.starts_with("read the adapter upstream the factory runs on: "),
        "the refusal says the read failed: {}",
        u.e
    );
    assert!(
        !u.e.contains("does not move a running factory"),
        "a file that does not read is never called a factory that holds no lines: {}",
        u.e
    );
    assert!(
        !u.e.contains("none of the four"),
        "the refusal never says the factory holds no lines: {}",
        u.e
    );
    nothing_was_touched(&u);
}

/// The same-tag run: where the machine already runs the tag the file names,
/// the skip once passed the question by and left the install's push free to
/// carry a plain factory over. The machine is asked whenever the target is
/// on the path: a plain factory that runs the target tag and names the pair
/// is refused before the bump as a settings refusal, exit 78, the factory's
/// name opening the sentence that says the release does not move a running
/// factory to the gateway, what to do instead, and that nothing was changed.
/// The factory keeps running.
#[tokio::test]
async fn a_plain_factory_that_runs_the_target_tag_and_names_the_pair_is_refused_before_the_bump_and_keeps_running()
 {
    let u = crossing_at(Some("TEHAS_MAX_CYCLES=3\n")).await;
    the_crossing_was_refused(&u);
}

/// The exception of the resumed upgrade is its machine's four lines, never
/// the skip: an upgrade of a factory already on the road whose machine holds
/// the four lines is asked its lines at the tag it runs, passes the same-tag
/// question, and goes through: the run ends as a run already at the tag
/// does, with nothing pushed and the factory undrained.
#[tokio::test]
async fn an_on_the_road_upgrade_at_the_tag_it_runs_is_asked_its_lines_and_goes_through() {
    let u = upgraded("v2.31.0", "v2.31.0", Some(&upstream_block()), |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    let cat = format!("cat -- {INSTANCE_ENV}");
    let asked: Vec<&String> = u.calls.iter().filter(|c| c.contains(&cat)).collect();
    assert_eq!(
        asked.len(),
        1,
        "the machine is asked its lines even at its own tag: {:#?}",
        u.calls
    );
    assert!(
        u.said.iter().any(|l| l.starts_with("already at v2.31.0")),
        "the run goes through, ending as a run already at the tag does: {:?}",
        u.said
    );
    assert!(u.pushed.is_empty(), "nothing is pushed: {:#?}", u.pushed);
    assert!(
        !u.calls.iter().any(|c| c.contains("tehas@a drain")),
        "the factory is not drained: {:#?}",
        u.calls
    );
}

// --- A 2.1 release does not run behind the gateway here (#3264) ----

/// What the `factory.toml` of the laws below names of the client pair.
const PAIRS: [&[&str]; 3] = [
    &["adapter_client_cert", "adapter_client_key"],
    &["adapter_client_cert"],
    &["adapter_client_key"],
];

/// What an upgrade of `d`'s factory `a`, given `tag` as its `--tag`, did: the
/// factory runs `runs`, knows `newest` as the newest release and holds
/// `env` as its `instance.env`.
async fn asked_for(
    d: &Dirs,
    (runs, newest, env): (&str, &str, &str),
    tag: Option<&str>,
) -> Crossing {
    let toml = d.repo.join("factories/a/factory.toml");
    let toml_before = std::fs::read(&toml).unwrap();
    let to = tag.unwrap_or(newest);
    let f = upgradable(runs, to);
    f.answer(
        "tehas@a status --json",
        &[versions(runs, newest, Some(runs != newest))],
    );
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, to);
    runs_on(&f, env);
    let (r, said) = run_at(&f, d, false, tag).await;
    let (code, e) = outcome(r);
    Crossing {
        code,
        e,
        calls: f.calls(),
        said,
        pushed: f
            .port()
            .pushed()
            .into_iter()
            .chain(f.port().bodies())
            .map(|(_, to, bytes)| (to.as_str().to_owned(), bytes))
            .collect(),
        cred_calls: f.cred_calls.lock().unwrap().clone(),
        toml_before,
        toml_after: std::fs::read(&toml).unwrap(),
        state: machine(&f, "a"),
    }
}

/// The settings of a factory at `tag` that names the settings `pair` and no
/// other of the two.
fn naming(tag: &str, pair: &[&str]) -> Dirs {
    let (mut d, _) = asking_for_the_path_at(tag, true);
    let a = d.settings.factories.get_mut("a").unwrap();
    if !pair.contains(&"adapter_client_cert") {
        a.adapter_client_cert = None;
    }
    if !pair.contains(&"adapter_client_key") {
        a.adapter_client_key = None;
    }
    d
}

/// What a refusal says first of a factory with pins: behind the gateway it
/// keeps them until it has left.
const IN_ORDER: &str = "If the factory runs behind the gateway: take adapter_client_cert and adapter_client_key out of factories/a/factory.toml, commit that, run the upgrade, and only then take adapter_spki out and commit that. If it does not: take all three out in one commit. The guide says how to see which, under \"Taking a factory off the gateway\".";

/// The refusal of the pair at the 2.1 release `to`: a setting's 78 that says
/// what cannot run, the three settings to take out, in order, and the first
/// release that can, with nothing touched.
fn refuses_the_pair(u: &Crossing, to: &str, case: &str) {
    assert_eq!(u.code, 78, "{case}: {}", u.e);
    for part in [
        "a: ",
        &format!("tehas {to} cannot run behind the gateway"),
        IN_ORDER,
        "v2.2.0 or later",
    ] {
        assert!(u.e.contains(part), "{case}: no {part:?} in {}", u.e);
    }
    nothing_was_touched(u);
}

/// The way back to 2.1 with the pair left in the settings, one half of it
/// too, and a move within 2.1 or up from 2.0 to it: refused before the bump
/// and the drain, whether the tag comes from the command, from the file or
/// from the factory's own newest release.
#[tokio::test]
async fn an_upgrade_to_a_2_1_release_refuses_the_client_pair_before_anything_is_touched() {
    let (on, off) = (upstream_block(), "TEHAS_MAX_CYCLES=3\n");
    for (runs, file, tag, newest, env) in [
        ("v2.2.0", "v2.2.0", Some("v2.1.7"), "v2.2.0", on.as_str()),
        ("v2.2.0", "v2.1.7", None, "v2.2.0", &on),
        ("v2.1.6", "v2.1.6", Some("v2.1.7"), "v2.1.6", off),
        ("v2.1.6", "v2.1.6", Some("v2.1.7"), "v2.1.6", &on),
        ("v2.1.6", "v2.1.6", None, "v2.1.7", off),
        ("v2.1.7", "v2.1.7", Some("v2.1.7"), "v2.1.7", off),
        ("v2.0.1", "v2.0.1", Some("v2.1.7"), "v2.0.1", off),
    ] {
        for pair in PAIRS {
            let case = format!("runs {runs}, file {file}, --tag {tag:?}, {pair:?}");
            let u = asked_for(&naming(file, pair), (runs, newest, env), tag).await;
            refuses_the_pair(&u, "v2.1.7", &case);
        }
    }
}

/// The client files are gone from the host and the settings still name
/// them: the way back says to take the settings out, not to bring the files
/// back.
#[tokio::test]
async fn a_way_back_whose_client_files_are_gone_says_to_take_the_settings_out() {
    for (file, tag) in [("v2.2.0", Some("v2.1.7")), ("v2.1.7", None)] {
        let d = naming(file, PAIRS[0]);
        let a = &d.settings.factories["a"];
        std::fs::remove_file(a.adapter_client_cert.as_ref().unwrap()).unwrap();
        std::fs::remove_file(a.adapter_client_key.as_ref().unwrap()).unwrap();
        let on = upstream_block();
        let u = asked_for(&d, ("v2.2.0", "v2.2.0", &on), tag).await;
        refuses_the_pair(
            &u,
            "v2.1.7",
            &format!("no files, file {file}, --tag {tag:?}"),
        );
    }
}

/// A move down to a 2.0 release with the pair named, one half of it too, is
/// refused the same way, from 2.2 and from 2.1, whether the tag comes from
/// the command or from the file, and also when the client files are gone: 2.0
/// has no way through the gateway (tehas-app/tehas-industry#3274).
#[tokio::test]
async fn a_move_down_to_a_2_0_release_refuses_the_client_pair_before_anything_is_touched() {
    let (on, off) = (upstream_block(), "TEHAS_MAX_CYCLES=3\n");
    for (runs, file, tag, env) in [
        ("v2.2.0", "v2.2.0", Some("v2.0.1"), on.as_str()),
        ("v2.2.0", "v2.0.1", None, &on),
        ("v2.1.7", "v2.1.7", Some("v2.0.1"), &on),
        ("v2.1.7", "v2.1.7", Some("v2.0.1"), off),
        ("v2.1.7", "v2.0.1", None, off),
    ] {
        for pair in PAIRS {
            let case = format!("runs {runs}, file {file}, --tag {tag:?}, {pair:?}");
            let mut d = naming(file, pair);
            let u = asked_for(&d, (runs, runs, env), tag).await;
            let a = d.settings.factories.get_mut("a").unwrap();
            for gone in [&a.adapter_client_cert, &a.adapter_client_key] {
                gone.iter().for_each(|f| std::fs::remove_file(f).unwrap());
            }
            a.adapter_spki.clear();
            let gone = asked_for(&d, (runs, runs, env), tag).await;
            // The order comes first where it has pins, and one with none is
            // not told of them.
            for (u, steps) in [
                (u, IN_ORDER),
                (
                    gone,
                    "Take adapter_client_cert and adapter_client_key out of \
                     factories/a/factory.toml and commit that. The factory then",
                ),
            ] {
                assert_eq!(u.code, 78, "{case}: {}", u.e);
                for part in [
                    "a: tehas v2.0.1 has no way through the gateway",
                    &format!("the factory runs {runs}. {steps}"),
                    "v2.2.0 or later, but not v2.3.0-alpha.1 or v2.3.0-alpha.2",
                    "Nothing was changed",
                ] {
                    assert!(u.e.contains(part), "{case}: no {part:?} in {}", u.e);
                }
                nothing_was_touched(&u);
            }
        }
    }
}

/// A tag below the lowest release industry manages is refused as such with
/// the pair named too, and its machine is asked nothing.
#[tokio::test]
async fn a_tag_below_the_lowest_release_is_refused_before_the_machine_is_asked() {
    let d = naming("v2.2.0", PAIRS[0]);
    let f = upgradable("v2.2.0", "v1.99.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    let (r, _) = run_tag(&f, &d, "v1.99.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("tehas v1.99.0 is older than"), "{e}");
    assert_eq!(f.calls(), Vec::<String>::new(), "nothing is asked");
}

/// A factory that runs a 2.0 release has the App key and works with the pair
/// named: it still moves within 2.0, whatever tag its file names before.
#[tokio::test]
async fn a_factory_on_2_0_moves_within_2_0_with_the_pair_named() {
    for (file, tag) in [
        ("v2.0.0", Some("v2.0.1")),
        ("v2.0.1", None),
        ("v2.1.7", Some("v2.0.1")),
        ("v2.2.0", Some("v2.0.1")),
    ] {
        for pair in PAIRS {
            let env = "TEHAS_MAX_CYCLES=3\n";
            let d = naming(file, pair);
            let u = asked_for(&d, ("v2.0.0", "v2.0.1", env), tag).await;
            let case = format!("file {file}, --tag {tag:?}, {pair:?}");
            assert_eq!(u.code, 0, "{case}: {}", u.e);
            let key = u.pushed.iter().find(|(to, _)| to == APP_KEY);
            assert!(key.is_none_or(|(_, k)| !k.is_empty()), "{case}");
        }
    }
}

/// The way up keeps its own answers: it is the target that is asked, never
/// the 2.1 release the factory runs or its file still names. A factory on
/// the App key is told that no upgrade moves it over
/// (tehas-app/tehas-industry#2907), and one that holds the four lines goes
/// through.
#[tokio::test]
async fn the_way_up_from_2_1_with_the_pair_named_is_judged_by_its_target() {
    for to in ["v2.2.0-alpha.1", "v2.2.0"] {
        let d = naming("v2.1.7", PAIRS[0]);
        let plain = ("v2.1.7", "v2.1.7", "TEHAS_MAX_CYCLES=3\n");
        let u = asked_for(&d, plain, Some(to)).await;
        assert_eq!(u.code, 78, "{to}: {}", u.e);
        assert!(
            u.e.contains("does not move a running factory to the gateway"),
            "{to}: {}",
            u.e
        );
        nothing_was_touched(&u);

        let d = naming("v2.1.7", PAIRS[0]);
        let on = upstream_block();
        let u = asked_for(&d, ("v2.1.7", "v2.1.7", &on), Some(to)).await;
        assert_eq!(u.code, 0, "{to}: {}", u.e);
    }
}

/// The mirror of [`an_upgrade_from_two_point_zero_with_no_pair_keeps_the_app_key`]
/// from the newest published release of this line, which already takes
/// the upstream: a factory naming neither half of the pair keeps the App
/// key through it. Nothing of it is taken away: the pushes carry no
/// upstream line, setup is given the key, no step removes it, and the
/// plugins call is made once with `--upstream direct` and the repository.
#[tokio::test]
async fn an_upgrade_from_two_point_one_with_no_pair_keeps_the_app_key() {
    let kit = kit_tag();
    let u = upgraded_no_pair("v2.1.0", kit, None, |_| {}).await;
    assert_eq!(u.code, 0, "{}", u.e);
    for env in &u.envs {
        assert!(
            !env.contains("TEHAS_ADAPTER_UPSTREAM"),
            "no upstream line is written: {env}"
        );
    }
    names_the_app_as_each_push_is_read(&u.envs, [OLD_APP_ID, ADAPTER_APP_ID]);
    assert!(
        setup_of(&u.calls)
            .ends_with("--app-key-file /home/tehas/.config/tehas/github-app.pem.setup"),
        "setup is given the App key: {}",
        setup_of(&u.calls)
    );
    assert!(
        !u.calls.iter().any(|c| {
            c.contains("rm -f") && (c.contains("github-app.pem ") || c.ends_with("github-app.pem"))
        }),
        "the App key itself is never taken away: {:#?}",
        u.calls
    );
    assert_eq!(
        root_step_calls(&u.calls),
        root_step_of(kit, " --upstream direct", REPO_ON)
    );
}

// --- The labels of an upstream factory, made through industry's App (#2685) ----

/// An upgrade on the adapter upstream's path makes the factory's labels
/// on its own repository through industry's own App: once, after the
/// install that follows `tehas update` and before the undrain, so a cycle
/// that starts after the undrain never reads a label that is not there.
#[tokio::test]
async fn an_upstream_upgrade_makes_the_labels_after_the_install_and_before_the_undrain() {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap_or_else(|e| panic!("a happy upgrade stands: {e:?}\nsaid: {said:#?}"));
    let asks = f.labels.asks();
    assert_eq!(f.labels.prepares(), 1, "the write is asked once: {asks:#?}");
    assert!(
        asks.iter().any(|a| a == "writes Ours(Agent)"),
        "the handle is the App's own agent, not the factory's: {asks:#?}"
    );
    let calls = f.calls();
    in_order(
        &calls,
        &[
            update_cmd("v2.31.0").as_str(),
            "/bin/tehas setup ",
            "github site acme/a as app 1",
            "tehas@a limit clear",
        ],
    );
}

/// The factory's user, as the upgrade's runs as that user name it.
fn the_factory_user() -> Who {
    Who::User {
        name: UserName::new("tehas").unwrap(),
        session: Some(1001),
    }
}

/// The labels the upgrade made on the upstream's path are pinned by the
/// factory's own `tehas labels`, as its user through its `env.sh`, before
/// the undrain: a cycle after it counts a person's ready label.
#[tokio::test]
async fn an_upstream_upgrade_pins_the_labels_as_the_factory_user_before_the_undrain() {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap_or_else(|e| panic!("a happy upgrade stands: {e:?}\nsaid: {said:#?}"));
    assert_eq!(common::labels_runs(f.port()), [the_factory_user()]);
    in_order(
        &f.calls(),
        &[
            "github site acme/a as app 1",
            "/home/tehas/tehas/env.sh; exec /home/tehas/tehas/bin/tehas labels",
            "tehas@a limit clear",
        ],
    );
}

/// A `tehas labels` that fails stops the upgrade with what to run, the
/// factory left drained and the undrain named, as the other failures after
/// the drain do.
#[tokio::test]
async fn an_upgrade_whose_labels_are_not_pinned_stays_drained_and_names_what_to_run() {
    for (exit, why) in [(78, "exit 78"), (1, "exit 1")] {
        let mut d = Dirs::release("v2.31.0");
        beside_a_listener(&mut d, Some("gw.example.org"));
        let f = upgradable("v2.30.0", "v2.31.0");
        *f.words.lock().unwrap() = Some(upstream_open());
        publish(&f, "v2.31.0");
        runs_on(&f, &upstream_block());
        common::factory_labels(f.port(), exit, "");
        let (r, _) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{e}");
        assert!(e.contains(why), "the why: {e}");
        assert!(e.contains(queue::ticket::READY), "{e}");
        assert!(e.contains("no work starts"), "{e}");
        assert!(
            e.contains("Run `tehas labels` as tehas on the machine of a"),
            "the command to run: {e}"
        );
        assert!(e.contains("`industry factory upgrade a` again"), "{e}");
        assert!(
            e.contains("industry factory undrain a"),
            "the undrain is named: {e}"
        );
        assert!(
            !f.calls().iter().any(|c| c.contains("tehas@a limit clear")),
            "never undrained: {:#?}",
            f.calls()
        );
    }
}

/// When the port's write refuses, the upgrade stops with the named cause
/// (the labels, the repository and the port's own why), the factory
/// drained: as the other failures after the drain do, it names the
/// undrain that clears it once an upgrade succeeds.
#[tokio::test]
async fn a_refused_prepare_leaves_the_upgraded_factory_drained_and_names_the_undrain() {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    f.labels.refuse_prepare(tehas_ports::Outcome::Forbidden);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("labels"), "{e}");
    assert!(e.contains("acme/a"), "{e}");
    assert!(e.contains("may not"), "the port's own why: {e}");
    assert!(
        e.contains("industry factory undrain a"),
        "the undrain is named: {e}"
    );
    let calls = f.calls();
    assert!(
        calls.iter().any(|c| c.contains("tehas@a drain --wait")),
        "the drain was taken: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("tehas@a limit clear")),
        "never undrained: {calls:#?}"
    );
    assert_eq!(
        f.labels.prepares(),
        1,
        "the write was asked once before it refused"
    );
}

/// When the write answers Ok but the read of the repository's labels
/// holds no row of the table, the upgrade stops naming that label, the
/// factory drained: as the other failures after the drain do, it names
/// the undrain that clears it once an upgrade succeeds.
#[tokio::test]
async fn an_upgrade_stops_naming_a_label_the_read_does_not_hold() {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    let held: Vec<tehas_ports::Mark> = tehas_ports::laws::marks::factory_marks()
        .into_iter()
        .filter(|m| *m != tehas_ports::Mark::Epic)
        .collect();
    f.labels.hold(held);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("epic"), "the missing label is named: {e}");
    assert!(e.contains("labels"), "{e}");
    assert!(e.contains("acme/a"), "{e}");
    assert!(
        e.contains("industry factory undrain a"),
        "the undrain is named: {e}"
    );
    let calls = f.calls();
    assert!(
        calls.iter().any(|c| c.contains("tehas@a drain --wait")),
        "the drain was taken: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("tehas@a limit clear")),
        "never undrained: {calls:#?}"
    );
    assert_eq!(
        f.labels.prepares(),
        1,
        "the write was asked once before the read lacked the row"
    );
}

/// A repository that spells one of tehas's labels differently from the
/// table, `Epic` where the table says `epic`, holds the row all the same:
/// the site compares a label name ignoring ASCII case, and `prepare`
/// keeps the case the project's label has. The scripted read here names
/// that row as a project's own mark, which the real read gives no more
/// for a row name, knowing such a name for tehas's own: what the law
/// holds is the read back's own agreement with `prepare` on case,
/// whatever case the read hands it. The upgrade the port's own check
/// allowed stands: the factory is undrained at its end.
#[tokio::test]
async fn an_upstream_upgrade_passes_a_repository_whose_labels_differ_from_the_table_in_case_alone()
{
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    let mut held: Vec<tehas_ports::Mark> = tehas_ports::laws::marks::factory_marks()
        .into_iter()
        .filter(|m| *m != tehas_ports::Mark::Epic)
        .collect();
    held.push(tehas_ports::Mark::Project(
        tehas_ports::MarkName::new("Epic").expect("Epic is a mark name"),
    ));
    f.labels.hold(held);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap_or_else(|e| panic!("a happy upgrade stands: {e:?}\nsaid: {said:#?}"));
    let calls = f.calls();
    assert!(
        calls.iter().any(|c| c.contains("tehas@a limit clear")),
        "the factory was undrained: {calls:#?}"
    );
    assert_eq!(
        f.labels.prepares(),
        1,
        "the write was asked once: {:#?}",
        f.labels.asks()
    );
}

/// A label that differs in more than case is no row of the table: where
/// the read holds `Epick` and no `epic`, the upgrade still stops naming
/// `epic`, as it does for a row that is absent outright, the factory left
/// drained and the undrain named.
#[tokio::test]
async fn an_upgrade_stops_naming_a_label_that_differs_in_more_than_case() {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    publish(&f, "v2.31.0");
    runs_on(&f, &upstream_block());
    let mut held: Vec<tehas_ports::Mark> = tehas_ports::laws::marks::factory_marks()
        .into_iter()
        .filter(|m| *m != tehas_ports::Mark::Epic)
        .collect();
    held.push(tehas_ports::Mark::Project(
        tehas_ports::MarkName::new("Epick").expect("Epick is a mark name"),
    ));
    f.labels.hold(held);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("epic"), "the lacking row is named: {e}");
    assert!(e.contains("labels"), "{e}");
    assert!(e.contains("acme/a"), "{e}");
    assert!(
        e.contains("industry factory undrain a"),
        "the undrain is named: {e}"
    );
    let calls = f.calls();
    assert!(
        calls.iter().any(|c| c.contains("tehas@a drain --wait")),
        "the drain was taken: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("tehas@a limit clear")),
        "never undrained: {calls:#?}"
    );
    assert_eq!(
        f.labels.prepares(),
        1,
        "the write was asked once before the read lacked the row"
    );
}

/// On the direct path, with no upstream named, an upgrade asks nothing of
/// the labels: neither the write nor the read, not even a site on the
/// factory's repository.
#[tokio::test]
async fn a_direct_upgrade_asks_nothing_of_the_labels() {
    let d = Dirs::release("v2.31.0");
    let f = upgradable("v2.30.0", "v2.31.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap_or_else(|e| panic!("a direct upgrade stands: {e:?}\nsaid: {said:#?}"));
    assert!(f.labels.asks().is_empty(), "{:#?}", f.labels.asks());
    assert!(
        common::labels_runs(f.port()).is_empty(),
        "the factory pins its own labels on the direct path"
    );
    assert!(
        !f.calls().iter().any(|c| c.contains("github site acme/a")),
        "{:#?}",
        f.calls()
    );
}

/// The same pass over the checkout's road, where no release is fetched:
/// the labels stand green here while the release's road waits for its
/// reader. The write is asked once, after the install and before the
/// undrain.
#[tokio::test]
async fn a_checkout_upgrade_on_the_upstream_makes_the_labels_after_the_install_and_before_the_undrain()
 {
    let mut d = Dirs::new("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    runs_on(&f, &upstream_block());
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap_or_else(|e| panic!("a happy checkout upgrade stands: {e:?}\nsaid: {said:#?}"));
    let asks = f.labels.asks();
    assert_eq!(f.labels.prepares(), 1, "the write is asked once: {asks:#?}");
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            "./install.sh --check",
            "github site acme/a as app 1",
            "tehas@a limit clear",
        ],
    );
}

/// The two pushed copies of an upgrade, the one before `tehas update` and
/// the install's after it, each naming the app 1 under its name of `names`
/// alone (tehas-app/tehas-industry#3181).
fn names_the_app_as_each_push_is_read(envs: &[String], names: [&str; 2]) {
    assert_eq!(envs.len(), 2, "before and after tehas update: {envs:#?}");
    for (env, name) in envs.iter().zip(names) {
        let line = format!("# Set by industry: the app it acts as.\n{name}=1\n");
        assert!(env.contains(&line), "{name}: {env}");
        let other = if name == OLD_APP_ID {
            ADAPTER_APP_ID
        } else {
            OLD_APP_ID
        };
        assert!(!env.contains(other), "{name} alone: {env}");
    }
}

/// The copy pushed before `tehas update` is read by the release it runs
/// from and by the one it moves to, so it names the app tehas 2.2's way
/// only when both read that name; the install after the update names it
/// as the tag it moved to reads it. Up from 2.1 the first copy keeps the
/// 2.1 name and the second takes 2.2's; on the way back to 2.1 both keep
/// the 2.1 name, which a 2.1 release reads alone; between two 2.2
/// releases both take 2.2's (tehas-app/tehas-industry#3181).
#[tokio::test]
async fn an_upgrade_names_the_app_as_each_release_that_reads_the_push_reads_it() {
    for (from, to, names) in [
        ("v2.1.3", "v2.2.1", [OLD_APP_ID, ADAPTER_APP_ID]),
        ("v2.2.1", "v2.1.3", [OLD_APP_ID, OLD_APP_ID]),
        ("v2.2.0", "v2.2.1", [ADAPTER_APP_ID, ADAPTER_APP_ID]),
    ] {
        let d = Dirs::release(to);
        let f = upgradable(from, to);
        publish(&f, to);
        let (r, said) = run_upgrade(&f, &d).await;
        r.unwrap_or_else(|e| panic!("{from} to {to}: {e:?}\nsaid: {said:#?}"));
        names_the_app_as_each_push_is_read(&pushed_envs(&f), names);
    }
}

/// The pinned label table, the one every fixture release here carries
/// unless a law gives it another.
const PINNED: &str = include_str!("../../../../vendor/tehas/host/labels.tsv");

/// An upgrade of an upstream factory to a release whose label table holds
/// one more label than the pin's, its word one the pinned ports do not
/// know, makes that label from the release's own row before the undrain,
/// and the factory's `tehas labels` then finds every row it reads
/// (tehas-app/tehas-industry#3186).
#[tokio::test]
async fn an_upstream_upgrade_makes_the_label_the_release_adds_to_the_pins_table() {
    let mut d = Dirs::release("v2.31.0");
    beside_a_listener(&mut d, Some("gw.example.org"));
    let f = upgradable("v2.30.0", "v2.31.0");
    *f.words.lock().unwrap() = Some(upstream_open());
    let (files, _key) = common::signed_release_with_labels("v2.31.0", &common::newer_labels());
    give(&f, "v2.31.0", &files);
    runs_on(&f, &upstream_block());
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap_or_else(|e| panic!("the upgrade stands: {e:?}\nsaid: {said:#?}"));
    let made = f.labels.ensured();
    assert_eq!(made.len(), 1, "the one row the read lacked: {made:#?}");
    assert_eq!(made[0].name.as_str(), "tehas:waiting");
    assert_eq!(made[0].colour.as_ref().map(|c| c.as_str()), Some("fbca04"));
    assert_eq!(
        made[0].about.as_deref(),
        Some("Tehas: waits on an outside answer")
    );
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            "github site acme/a as app 1",
            "tehas@a limit clear",
        ],
    );
    assert_eq!(f.labels.prepares(), 1, "{:#?}", f.labels.asks());
}

/// The pass over a release's table that holds one more label: the pin's
/// labels are prepared, the row the read lacks is made from its own name,
/// colour and text and read back, and a second pass over the repository
/// that holds it makes nothing. A refusal of the make stops the pass in
/// its words, naming the repository (tehas-app/tehas-industry#3186).
#[test]
fn the_labels_pass_makes_a_row_of_the_releases_table_the_pins_lacks() {
    let f = upgradable("v2.30.0", "v2.31.0");
    let newer = common::newer_labels();
    provision::releases::prepare_labels(&f, "acme/a", &newer).expect("the row is made");
    let asks = f.labels.asks();
    let made = asks.iter().position(|a| a == "ensure tehas:waiting");
    let made = made.unwrap_or_else(|| panic!("the row is made: {asks:#?}"));
    assert_eq!(
        asks.iter().skip(made).filter(|a| *a == "marks").count(),
        1,
        "read back once it is made: {asks:#?}"
    );
    provision::releases::prepare_labels(&f, "acme/a", &newer).expect("held now");
    assert_eq!(
        f.labels.ensured().len(),
        1,
        "made once: {:#?}",
        f.labels.asks()
    );
    let f = upgradable("v2.30.0", "v2.31.0");
    f.labels.refuse_ensure(tehas_ports::Outcome::Forbidden);
    let e = provision::releases::prepare_labels(&f, "acme/a", &newer).unwrap_err();
    assert!(e.contains("the labels of acme/a"), "{e}");
    assert!(
        e.contains("the adapter's app may not make the labels of this repository"),
        "{e}"
    );
}

/// The labels pass driven itself over the scripted site, three answers
/// of its own: the whole table held stands, a read that holds no row
/// names it, and a refused write gets the pass's words — what stands and
/// the command that goes on — never the road's clause that nothing was
/// touched, for the machine was already made.
#[test]
fn the_labels_pass_words_name_what_stands_and_the_command_that_goes_on() {
    let f = upgradable("v2.30.0", "v2.31.0");
    provision::releases::prepare_labels(&f, "acme/a", PINNED).expect("the whole table is held");
    let held: Vec<tehas_ports::Mark> = tehas_ports::laws::marks::factory_marks()
        .into_iter()
        .filter(|m| *m != tehas_ports::Mark::Epic)
        .collect();
    f.labels.hold(held);
    let e = provision::releases::prepare_labels(&f, "acme/a", PINNED).unwrap_err();
    assert!(
        e.contains("holds no") && e.contains("epic"),
        "the row is named: {e}"
    );
    f.labels.refuse_prepare(tehas_ports::Outcome::Forbidden);
    let e = provision::releases::prepare_labels(&f, "acme/a", PINNED).unwrap_err();
    assert!(e.contains("the labels of acme/a"), "the what is named: {e}");
    assert!(
        e.contains("the adapter's app may not make the labels of this repository"),
        "{e}"
    );
    assert!(e.contains("the machine stands as the run left it"), "{e}");
    assert!(
        e.contains("running the command again goes on with the labels"),
        "{e}"
    );
    assert!(
        !e.contains("nothing was touched"),
        "the road's clause is not this pass's: {e}"
    );
}
