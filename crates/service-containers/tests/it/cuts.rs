//! `workshop create` cut before each of its steps, in every way the people's
//! address can go: somebody answers people and hears the annexes, or doctor
//! says that nobody does, the annexes' port is root's as long as Caddy leads
//! there, doctor knows by the missing record that the run did not end, and the
//! next run ends what the cut one began. The scripts of the
//! switch run as they are, on real files; systemd is a model of what these
//! units have it do.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use provision::{Call, Ended, FakeMachines, GuestPath, Keep, Ran, Said, Service, Target};
use provision::{Fault, Op, Refusal, Times};
use service_containers::names;
use service_containers::workshop::{
    Alone, Mill, PROGRAM, PROGRAM_USER, SECRETS, ServedBy, Stop, alone, annexes_led_past,
    annexes_unheard, create_did_not_end, nobody_answers, people_wait, program_units,
};
use sha2::Digest as _;

mod annex_key;
mod doors;

use crate::common::Fake;
use crate::common::fake::{exec_text, shown};
use crate::program::{run_saying, run_served_by, stand_ins, with_a_sender};
use crate::workshop::{
    CADDYS, KEPT, NEVER_LOGGED, WORD_LEFT_OUT, WORKSHOPS, World, fix_repo_answers, fresh,
    full_world, has_all_of_now, host_answers, made, the_word_alone,
};

const UNITS: &str = "/etc/systemd/system";
const HANDS_OVER: &str = "/etc/systemd/system/industry-workshop.service.d/interface.conf";
const MILLS: &str = "/etc/systemd/system/industry-workshop.service.d/mills.conf";
const WAITS_FILE: &str = "/run/systemd/system/industry-interface.service.d/zzzz-waits.conf";
/// The record of a whole run.
const APPLIED: &str = "/var/lib/industry-workshop.applied";
/// The workshop's program, as the container has it.
const SHOPS: &str = "/usr/local/bin/industry-workshop";
const PEOPLE: &str = "industry-interface.socket";
const SERVICE: &str = "industry-interface.service";
const WORKSHOP: &str = "industry-workshop.service";
/// Caddy's way to the annexes' port.
const TO_THE_PORT: &str = "port 811\n";
/// What a run says of the time until the workshop has its sockets.
const AMISS: &str =
    "annexes and senders get no answer, everyone shares the sign-ins of one address";
/// The line by which Caddy sends the word.
const CADDYS_WORD: &str = "import industry-workshop.word";
/// The step in which Caddy starts with the names.
const CADDY_STARTS: &str = "Caddy: the factories' names";

type Files = BTreeMap<GuestPath, Vec<u8>>;

/// What runs in the program's unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Down,
    Sleeps,
    Runs,
}

/// The workshop's process, by what it was started with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shop {
    Down,
    /// It answers people itself.
    Alone,
    /// It has the program's socket and the annexes' port.
    Handed,
}

/// The container between two runs, and what Caddy runs with.
#[derive(Clone, Debug, PartialEq)]
struct State {
    there: bool,
    files: Files,
    /// systemd holds the people's address.
    held: bool,
    unit: Unit,
    shop: Shop,
    /// The ports below 1024 are root's.
    limit: bool,
    user: bool,
    caddy: Option<String>,
    /// The word Caddy runs with, and the one the workshop goes by.
    sends: Option<String>,
    asks: Option<String>,
    /// The key by which the workshop that runs knows Obeya.
    shop_key: Option<String>,
    obeya: annex_key::Annex,
    /// What systemd was asked for that these units cannot do.
    wrong: Vec<String>,
}

impl State {
    fn new() -> State {
        State {
            there: false,
            files: Files::new(),
            held: false,
            unit: Unit::Down,
            shop: Shop::Down,
            limit: false,
            user: false,
            caddy: None,
            sends: None,
            asks: None,
            shop_key: None,
            obeya: annex_key::Annex::default(),
            wrong: Vec::new(),
        }
    }

    fn has(&self, path: &str) -> bool {
        self.files.contains_key(&GuestPath::new(path).unwrap())
    }

    /// The word in the workshop's file.
    fn word(&self) -> Option<String> {
        let text = self.files.get(&GuestPath::new(WORKSHOPS).unwrap())?;
        Some(String::from_utf8_lossy(text).trim_end().to_owned())
    }

    /// The workshop's process read its files.
    fn read_at_start(&mut self) {
        self.asks = self.word();
        self.shop_key = annex_key::in_the_workshop(&self.files);
    }

    /// The program's unit started: what it runs, by its files.
    fn start_unit(&mut self) {
        self.unit = match self.has(WAITS_FILE) {
            true => Unit::Sleeps,
            false if self.has(&format!("/usr/local/bin/{PROGRAM}")) => Unit::Runs,
            false => Unit::Down,
        };
    }

    /// One call of systemctl, without the program's name.
    fn systemctl(&mut self, words: &[&str]) {
        let words: Vec<&str> = words
            .iter()
            .copied()
            .filter(|w| !w.starts_with("--"))
            .collect();
        match words[..] {
            ["stop", WORKSHOP] => {
                (self.shop, self.asks, self.shop_key) = (Shop::Down, None, None);
            }
            ["stop", SERVICE] => self.unit = Unit::Down,
            ["stop", PEOPLE] => self.held = false,
            ["start", PEOPLE] => self.held = true,
            ["restart", SERVICE] => self.start_unit(),
            ["try-restart", SERVICE] if self.unit != Unit::Down => self.start_unit(),
            ["restart", WORKSHOP] if self.has(HANDS_OVER) => {
                // It does not start with some of its sockets (78), and the
                // port's opens for nobody but root.
                if !self.has(MILLS) {
                    self.wrong.push("handed without the queue's".to_owned());
                }
                if !self.limit {
                    self.wrong
                        .push("the port opens before it is root's".to_owned());
                }
                self.shop = Shop::Handed;
                self.read_at_start();
                if self.unit == Unit::Down {
                    self.start_unit();
                }
            }
            ["restart", WORKSHOP] => {
                if self.held {
                    self.wrong.push("its address is another's".to_owned());
                }
                self.shop = Shop::Alone;
                self.read_at_start();
            }
            _ => {}
        }
    }

    fn answers(&self) -> bool {
        match self.shop {
            Shop::Down => false,
            Shop::Alone => !self.held,
            Shop::Handed => self.held && self.unit == Unit::Runs,
        }
    }
}

/// The script of one of the switch's steps, run on the container's files. The
/// calls it made of systemctl come back, and whether it went through.
fn script(files: &mut Files, args: &[String]) -> (Vec<String>, bool) {
    let dir = testing::TestDir::new("cuts-inside");
    let at = |path: &str| dir.path().join("root").join(&path[1..]);
    let ours = |path: &GuestPath| {
        let path = path.as_str();
        path.starts_with(UNITS)
            || path.starts_with("/run/systemd/system/")
            || path.starts_with("/var/lib/industry-workshop.applied")
            || path == format!("/usr/local/bin/{PROGRAM}")
    };
    std::fs::create_dir_all(at(UNITS)).unwrap();
    for (path, bytes) in files.iter().filter(|(path, _)| ours(path)) {
        let to = at(path.as_str());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
    let log = dir.path().join("calls");
    let path = stand_ins(
        &dir.path().join("bin"),
        &[("systemctl", format!("echo \"$*\" >>'{}'", log.display()))],
    );
    let given = args[2..].iter().map(|a| match a.starts_with('/') {
        true => at(a).display().to_string(),
        false => a.clone(),
    });
    let done = std::process::Command::new("/bin/sh")
        .args(&args[..2])
        .arg(&args[2])
        .args(given.skip(1))
        .env("PATH", path)
        .status()
        .unwrap()
        .success();
    files.retain(|path, _| !ours(path));
    let root = dir.path().join("root");
    for (name, bytes) in tree(&root) {
        let path = format!("/{}", name.strip_prefix(&root).unwrap().display());
        files.insert(GuestPath::new(&path).unwrap(), bytes);
    }
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    (calls.lines().map(str::to_owned).collect(), done)
}

/// Every file under `dir`.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            all.extend(tree(&entry.path()));
        } else if kind.is_file() {
            all.insert(entry.path(), std::fs::read(entry.path()).unwrap());
        }
    }
    all
}

/// Puts the tree of `dir` back as [`tree`] found it.
fn put_back(dir: &Path, was: &BTreeMap<PathBuf, Vec<u8>>) {
    let now = tree(dir);
    for path in now.keys().filter(|path| !was.contains_key(*path)) {
        std::fs::remove_file(path).unwrap();
    }
    for (path, bytes) in was
        .iter()
        .filter(|(path, bytes)| now.get(*path) != Some(bytes))
    {
        std::fs::write(path, bytes).unwrap();
    }
}

/// Where a run ends: before one step.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Cut {
    /// The step after so many commands in the container.
    Command(usize, String),
    /// The call after so many of its kind.
    Call(usize, Op, String),
    /// The host's own step.
    Host(String),
}

/// What a command in the container does to `s`, as far as these units go.
fn does(s: &mut State, line: &str, args: &[String], program: &str) -> Option<bool> {
    let named = |name: &str| program == "sh" && args.get(2).is_some_and(|a| a == name);
    if ["is-out", "wait", "take-down", "let-go"]
        .iter()
        .any(|n| named(n))
    {
        let mut files = std::mem::take(&mut s.files);
        let (calls, done) = script(&mut files, args);
        s.files = files;
        for call in calls {
            s.systemctl(&call.split(' ').collect::<Vec<_>>());
        }
        return Some(done);
    }
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match (program, &words[..]) {
        ("sh", ["-c", text]) if text.starts_with(&format!("rm -f -- {WORKSHOPS} ")) => {
            s.files.remove(&GuestPath::new(WORKSHOPS).unwrap());
            if s.shop != Shop::Down {
                s.systemctl(&["restart", WORKSHOP]);
            }
            true
        }
        ("sh", _) if named("limit-stands") => s.limit,
        ("sh", _) if named("set-limit") => {
            s.limit = true;
            true
        }
        ("sh", _) if named("answers") || named("ails") => s.answers(),
        ("id", ["-u", user]) if *user == PROGRAM_USER => s.user,
        ("useradd", all) if all.last() == Some(&PROGRAM_USER) => {
            s.user = true;
            true
        }
        ("test", ["-e", path]) if path.contains("systemd/system") || path.ends_with(".applied") => {
            s.has(path)
        }
        ("test", ["!", "-e", path]) => !s.has(path),
        ("systemctl", ["is-active", .., PEOPLE]) => s.held,
        ("systemctl", ["is-active", .., WORKSHOP]) => s.shop != Shop::Down,
        ("systemctl", all) => {
            s.systemctl(all);
            // What it says is the table's to answer.
            return line.contains(WORKSHOP).then_some(true);
        }
        ("rm", ["-f", "--", paths @ ..]) => {
            for path in paths {
                s.files.remove(&GuestPath::new(path).unwrap());
            }
            true
        }
        _ => return None,
    })
}

/// The fake host over `state`, whose container is as it says.
fn host(state: &Arc<Mutex<State>>, w: &World, cut: Option<&Cut>) -> Fake {
    let f = crate::obeya::fake();
    let on = Target::Service(Service::Workshop);
    let now = state.lock().unwrap().clone();
    fix_repo_answers(&f, w);
    if now.there {
        host_answers(&f);
        made(&f);
        load(f.port(), &on, &now.files);
    } else {
        fresh(&f);
    }
    now.obeya.stands(&f);
    let nth = match cut {
        Some(Cut::Command(n, _)) => Some(*n),
        Some(Cut::Call(n, op, _)) => {
            let fault = Fault::Refused(Refusal::Invalid, Said::new("cut"));
            f.port().fail(*op, Times::Nth(*n), fault);
            None
        }
        Some(Cut::Host(line)) => {
            f.fail(line);
            None
        }
        None => None,
    };
    let ran = |status: bool| Ran {
        ended: Ended::Exit(i32::from(!status)),
        stdout: Vec::new(),
        said: String::new(),
    };
    let (state, seen) = (Arc::clone(state), Mutex::new(0));
    f.port().guest(move |t, run, stdin, files| {
        if run.keep != Keep::FirstLine || !stdin.is_empty() {
            let mut seen = seen.lock().unwrap();
            *seen += 1;
            if nth == Some(*seen - 1) {
                return Some(ran(false));
            }
        }
        let mut s = state.lock().unwrap();
        if *t == Target::Service(Service::Obeya) {
            return s.obeya.does(run, files);
        }
        s.files = files.clone();
        let line = exec_text(t, run);
        let did = does(&mut s, &line, run.cmd.args(), run.cmd.program());
        *files = s.files.clone();
        did.map(ran)
    });
    f
}

fn load(port: &FakeMachines, on: &Target, files: &Files) {
    for (path, bytes) in files {
        port.file(on, path, bytes);
    }
}

/// One run of `create`, `cut` or whole: whether it went through, and every
/// place at which it could have been cut.
fn runs(
    state: &mut State,
    w: &World,
    by: ServedBy,
    cut: Option<&Cut>,
) -> (Result<(), String>, Vec<Cut>) {
    acts(state, w, cut, |f| creates(f, w, by))
}

/// [`runs`], with nothing held of the order in which the run goes.
fn only_runs(
    state: &mut State,
    w: &World,
    by: ServedBy,
    cut: Option<&Cut>,
) -> (Result<(), String>, Vec<Cut>) {
    acts(state, w, cut, |f| run_served_by(by, f, w).map(|_| ()))
}

/// One run of `create`. Where it hands the workshop its sockets, that one stops
/// before anything else, and says so. Where Caddy has changed already, the run
/// says before Caddy changes what is amiss until the workshop is back.
fn creates(f: &Fake, w: &World, by: ServedBy) -> Result<(), Stop> {
    let changes = || {
        let calls = f.port().calls();
        calls.iter().filter(|c| !shown(c).0).count()
    };
    let has = |path: &str| {
        let path = GuestPath::new(path).unwrap();
        let on = Target::Service(Service::Workshop);
        f.port().files(&on).contains_key(&path)
    };
    let turns = by == ON && !has(HANDS_OVER);
    let there = !f
        .port()
        .files(&Target::Service(Service::Workshop))
        .is_empty();
    let amiss = turns && caddy_leads(w) && there;
    let mut said: Vec<(String, usize)> = Vec::new();
    // The line of each start of Caddy, and whether it is with the program's names.
    let mut starts: Vec<(usize, bool)> = Vec::new();
    let done = run_saying(by, f, w, &mut |line| {
        if line.contains(CADDY_STARTS) {
            starts.push((said.len(), caddy_leads(w)));
        }
        said.push((line.to_owned(), changes()));
    });
    let at = |what: &str| said.iter().position(|(line, _)| line.contains(what));
    let told = said.iter().filter(|(line, _)| line.contains(AMISS));
    let told = told.count();
    assert!(told <= usize::from(amiss), "{said:#?}");
    assert!(done.is_err() || told == usize::from(amiss), "{said:#?}");
    let shop = has(&format!("{UNITS}/{WORKSHOP}"));
    if let Some(at) = at(doors::TOLD).filter(|_| shop) {
        // The record of what was applied is gone by then, and nothing else.
        assert!(turns && said[at].1 <= 1, "{said:#?}");
    }
    if let Some((first, _)) = starts.first().filter(|_| amiss) {
        assert!(at(AMISS).is_some_and(|at| at < *first), "{said:#?}");
    }
    if turns {
        // The names of now come first, where Caddy does not run with them and
        // with the word: the program's come once, and right before the stop.
        let kinds: Vec<bool> = starts.iter().map(|(_, leads)| *leads).collect();
        let whole: &[bool] = if amiss { &[false, true] } else { &[true] };
        assert!(
            [false, true].starts_with(&kinds) || kinds == [true],
            "{said:#?}"
        );
        assert!(done.is_err() || kinds.ends_with(whole), "{said:#?}");
        if let Some((caddy, true)) = starts.last() {
            let next = said[caddy + 1..].iter().find(|(l, _)| !l.contains("Caddy"));
            let stops = next.is_none_or(|(line, _)| line.contains("stop the workshop"));
            assert!(stops, "{said:#?}");
        }
    } else {
        assert!(starts.len() <= 1, "{said:#?}");
    }
    done
}

/// One run on `state`, `cut` or whole: whether it went through, and every place
/// at which it could have been cut.
fn acts(
    state: &mut State,
    w: &World,
    cut: Option<&Cut>,
    run: impl FnOnce(&Fake) -> Result<(), Stop>,
) -> (Result<(), String>, Vec<Cut>) {
    let shared = Arc::new(Mutex::new(state.clone()));
    let f = host(&shared, w, cut);
    let done = run(&f);
    let failed = |line: &str| matches!(cut, Some(Cut::Host(at)) if line == at);
    let ran = f.ran();
    let mut cuts = Vec::new();
    let (mut commands, mut of_a_kind) = (0, BTreeMap::new());
    let calls = f.port().calls();
    let told: BTreeSet<String> = calls.iter().map(|c| shown(c).1).collect();
    for call in &calls {
        let (asks, line) = shown(call);
        if matches!(call, Call::Exec(..)) {
            if !asks {
                cuts.push(Cut::Command(commands, line));
                commands += 1;
            }
        } else if !asks {
            let n = of_a_kind.entry(format!("{:?}", call.op())).or_insert(0);
            cuts.push(Cut::Call(*n, call.op(), line));
            *n += 1;
        }
    }
    let own = ran.iter().filter(|line| !told.contains(*line));
    cuts.extend(own.cloned().map(Cut::Host));
    // What the host's own steps wrote, since the fake runs nothing.
    let root = w.l.root.display().to_string();
    for (line, text) in f.inputs() {
        let at = line.split(' ').find(|word| word.starts_with(&root));
        if let Some(at) = at.filter(|_| !failed(&line) && !line.starts_with("exec ")) {
            std::fs::create_dir_all(Path::new(at).parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
    }
    *state = shared.lock().unwrap().clone();
    let on = Target::Service(Service::Workshop);
    state.files = f.port().files(&on);
    state.obeya.files = f.port().files(&Target::Service(Service::Obeya));
    state.there |= calls.iter().any(|c| {
        matches!(c, Call::Launch(..)) && !matches!(cut, Some(Cut::Call(_, op, _)) if *op == c.op())
    });
    if ran
        .iter()
        .any(|l| l == "systemctl restart caddy" && !failed(l))
    {
        let names = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile"));
        let names = names.unwrap();
        state.sends = names.contains(CADDYS_WORD).then(|| {
            let text = std::fs::read_to_string(w.l.root.join(CADDYS)).unwrap();
            text.trim_end().rsplit(' ').next().unwrap().to_owned()
        });
        state.caddy = Some(names);
    }
    let done = done.map_err(|stop| format!("{stop:?}"));
    (done, cuts)
}

/// Whether the host's names send the annexes to their port.
fn caddy_leads(w: &World) -> bool {
    std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile"))
        .is_ok_and(|names| names.contains(TO_THE_PORT))
}

/// The lock of the workshop's container, as `init` takes it.
fn init(w: &World) -> Alone {
    alone(&w.l, "init").unwrap()
}

/// The names written as `init` and an annex's apply write them, in a release
/// whose program gets the people's address: Caddy leads to the annexes' port
/// where the workshop has it, and nowhere else.
fn names_go_with_the_workshop(state: &mut State, w: &World, what: &str) {
    let write = |f: &Fake| {
        let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
        names::write_until(ON, f, &w.l, &init(w), "example", &s, &mut |_| {}).map(|_| ())
    };
    let (done, _) = acts(state, w, None, write);
    done.unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(caddy_leads(w), state.has(HANDS_OVER), "{what}: the names");
}

/// The part of Caddy's file by which its log leaves the word out.
fn its_log(names: &str) -> Option<&str> {
    let from = names.find("    log {\n")?;
    let end = "\n    }\n";
    let log = &names[from..from + names[from..].find(end)? + end.len()];
    has_all_of_now(log).then_some(log)
}

/// The workshop goes by the word Caddy runs with, or by none. Caddy may start at
/// any moment, with what stands there: a word that its file says no log had is
/// one that it does not send without the log that leaves it out.
fn the_word_holds(state: &State, w: &World, what: &str) {
    let State { asks, sends, .. } = state;
    assert!(asks.is_none() || asks == sends, "{what}: two words");
    let read = |at: &str| std::fs::read_to_string(w.l.root.join(at)).unwrap_or_default();
    let names = read("etc/caddy/Caddyfile");
    let sent = names.contains(CADDYS_WORD);
    let word = read(CADDYS);
    assert!(!sent || !word.is_empty(), "{what}: Caddy does not start");
    let left_out = its_log(&names).is_some() || names.contains(WORD_LEFT_OUT);
    assert!(
        !sent || !word.starts_with(NEVER_LOGGED) || left_out,
        "{what}: a new word is for a Caddy that logs it"
    );
}

/// Also where the workshop starts again by itself, as after a crash, and where
/// the whole host boots.
fn the_word_holds_over_a_start(state: &State, w: &World, what: &str) {
    let apart = words_apart_after_a_start(state, w);
    assert!(apart.is_empty(), "{what}: {apart:?}");
}

/// The starts after which the workshop asks for a word that Caddy does not send:
/// it goes by its file then, and Caddy, at a boot, by its own.
fn words_apart_after_a_start(state: &State, w: &World) -> Vec<&'static str> {
    let mut apart = Vec::new();
    let mut now = state.clone();
    if now.shop != Shop::Down {
        now.systemctl(&["restart", WORKSHOP]);
        if now.asks.is_some() && now.asks != now.sends {
            apart.push("the workshop starts again and asks for a word that Caddy does not send");
        }
    }
    let read = |at: &str| std::fs::read_to_string(w.l.root.join(at)).ok();
    let sent = read("etc/caddy/Caddyfile").is_some_and(|names| names.contains(CADDYS_WORD));
    let line = read(CADDYS);
    if sent && line.is_none() {
        // Without that file Caddy does not start, so nobody comes through it.
        return apart;
    }
    let sends = line.filter(|_| sent);
    let sends = sends.map(|line| line.trim_end().rsplit(' ').next().unwrap().to_owned());
    // It starts with the host, once its unit is there.
    let asks = state
        .word()
        .filter(|_| state.has(&format!("{UNITS}/{WORKSHOP}")));
    if asks.is_some() && asks != sends {
        apart.push("the host boots and the workshop asks for a word that Caddy does not send");
    }
    apart
}

/// What holds at every moment between two steps.
fn holds(state: &State, w: &World, by: ServedBy, what: &str) {
    assert!(state.wrong.is_empty(), "{what}: {:?}", state.wrong);
    the_word_holds(state, w, what);
    the_word_holds_over_a_start(state, w, what);
    let leads = state
        .caddy
        .as_ref()
        .is_some_and(|c| c.contains(TO_THE_PORT));
    assert!(
        state.limit || !leads,
        "{what}: Caddy leads to a port that anybody can open"
    );
    if !state.there {
        return;
    }
    let shared = Arc::new(Mutex::new(state.clone()));
    let f = host(&shared, w, None);
    // Only while no run has the container.
    let cut = !state.has(APPLIED);
    assert_eq!(create_did_not_end(&f, &w.l), cut, "{what}: the record");
    let at_work = alone(&w.l, "workshop create").unwrap();
    assert!(!create_did_not_end(&f, &w.l), "{what}: a run is at work");
    drop(at_work);
    let waits = people_wait(&f);
    assert_eq!(waits, state.held && state.unit == Unit::Sleeps, "{what}");
    let said = waits || nobody_answers(&f, by, 8490).is_some();
    // A Caddy that has not started with the file it has now may lead there still,
    // where a run gives it the names of now back: the doctor says that by the
    // record of its start, and nothing else that it says of the word counts here.
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
    let old_names = by == ON
        && !caddy_leads(w)
        && names::word_off(&f, &w.l, &s.settings)
            .is_some_and(|why| why.contains("no record that Caddy started"));
    assert!(
        !leads || state.shop == Shop::Handed || said || annexes_unheard(&f, &w.l) || old_names,
        "{what}: nobody hears the annexes, and nothing says so"
    );
    assert!(
        state.answers() || said,
        "{what}: nobody answers people, and nothing says so: held {} {:?} {:?}",
        state.held,
        state.unit,
        state.shop
    );
}

/// What a whole run leaves.
fn is_whole(state: &State, by: ServedBy, what: &str) {
    assert!(state.wrong.is_empty(), "{what}: {:?}", state.wrong);
    assert!(state.answers(), "{what}: nobody answers");
    assert!(state.has(APPLIED), "{what}: no record of the run");
    let on = by == ServedBy::Program;
    let shop = if on { Shop::Handed } else { Shop::Alone };
    assert_eq!(state.shop, shop, "{what}");
    assert!(!state.has(WAITS_FILE), "{what}: requests wait");
    let caddy = state.caddy.as_ref().expect("Caddy's names");
    assert_eq!(caddy.contains(TO_THE_PORT), on, "{what}: {caddy}");
    assert!(its_log(caddy).is_some(), "{what}: {caddy}");
    assert!(state.asks.is_some(), "{what}: the workshop has no word");
    assert_eq!(state.asks, state.sends, "{what}: two words");
    assert_ne!(state.asks.as_deref(), Some(KEPT), "{what}: a logged word");
    let mills = [Mill::of("acme-web")];
    for (name, _) in program_units("0.0.0.0:8490".parse().unwrap(), &mills) {
        let at = format!("{UNITS}/{name}");
        // The queue's sockets are there whoever has the address.
        let there = on || name.contains("mill");
        assert_eq!(state.has(&at), there, "{what}: {at}");
    }
}

/// The world with names and a sender, so that Caddy has a way to the port.
fn named_world() -> World {
    let w = full_world();
    with_a_sender(&w, None);
    let answers = provision::layout::Answers {
        settings_url: "https://git.example.org/acme/settings".to_owned(),
        settings_dir: None,
        names: Some("example".to_owned()),
    };
    provision::layout::save(&w.l, &answers).unwrap();
    w
}

/// Every cut of the run that goes `to`, on a host where the runs `before` went
/// through. `changed` puts another build of both programs on the host first.
/// After each cut the run is made again, and in a second pass the one that goes
/// the other way.
fn cut_everywhere(before: &[ServedBy], to: ServedBy, changed: bool) {
    let w = named_world();
    let start = after(&w, before);
    cut_from(&w, start, &format!("{before:?} to {to:?}"), to, changed);
}

/// The host after the runs `before`.
fn after(w: &World, before: &[ServedBy]) -> State {
    let mut state = State::new();
    for by in before {
        let (done, _) = runs(&mut state, w, *by, None);
        done.unwrap_or_else(|e| panic!("{before:?}: {e}"));
        is_whole(&state, *by, &format!("{before:?}"));
    }
    state
}

/// The host as a release leaves it whose Caddy logs the word: [`KEPT`], in both
/// files and in both programs.
fn with_a_logged_word(w: &World) -> State {
    let mut state = after(w, &[OFF]);
    let at = w.l.root.join("etc/caddy/Caddyfile");
    let names = std::fs::read_to_string(&at).unwrap();
    let names = names.replace(its_log(&names).unwrap(), "");
    std::fs::write(at, &names).unwrap();
    let line = format!("header_up x-industry-caller-word {KEPT}\n");
    std::fs::write(w.l.root.join(CADDYS), line).unwrap();
    std::fs::write(w.l.caddy_started(), "of that release\n").unwrap();
    let theirs = GuestPath::new(WORKSHOPS).unwrap();
    state.files.insert(theirs, format!("{KEPT}\n").into());
    state.caddy = Some(names);
    (state.sends, state.asks) = (Some(KEPT.to_owned()), Some(KEPT.to_owned()));
    state
}

/// Every cut of the run on `w` that goes `to` from `start`, as
/// [`cut_everywhere`] says.
fn cut_from(w: &World, start: State, what: &str, to: ServedBy, changed: bool) {
    if changed {
        for name in [PROGRAM, "industry-workshop"] {
            std::fs::write(w.l.bin().join(name), "another build").unwrap();
        }
    }
    let host = tree(&w.l.root);
    let mut whole = start.clone();
    let (done, cuts) = runs(&mut whole, w, to, None);
    done.unwrap_or_else(|e| panic!("{what}: {e}"));
    is_whole(&whole, to, what);
    assert!(cuts.len() > 30, "{what}: only {} cuts", cuts.len());
    let same = |a: &State, b: &State, path: &str| {
        let path = GuestPath::new(path).unwrap();
        a.files.get(&path) == b.files.get(&path)
    };
    assert_eq!(
        same(&whole, &start, SHOPS),
        !changed && start.there,
        "{what}"
    );
    let other = match to {
        ServedBy::Program => ServedBy::Workshop,
        ServedBy::Workshop => ServedBy::Program,
    };
    let mut seen = None;
    for cut in &cuts {
        put_back(&w.l.root, &host);
        let what = format!("{what}, cut before {cut:?}");
        let mut at = start.clone();
        // Some steps may fail and the run goes on: then it is whole.
        let (done, _) = runs(&mut at, w, to, Some(cut));
        holds(&at, w, to, &what);
        assert!(
            same(&at, &start, SHOPS) || !at.has(APPLIED) || !same(&at, &start, APPLIED),
            "{what}: the record of the run before stands beside another program"
        );
        if done.is_ok() {
            is_whole(&at, to, &what);
        }
        let left = tree(&w.l.root);
        // Many steps change nothing that the next run could find.
        if seen.as_ref().is_some_and(|(s, l)| *s == at && *l == left) {
            continue;
        }
        for next in [to, other] {
            put_back(&w.l.root, &left);
            let mut again = at.clone();
            let (done, _) = runs(&mut again, w, next, None);
            done.unwrap_or_else(|e| panic!("{what}, then {next:?}: {e}"));
            is_whole(&again, next, &format!("{what}, then {next:?}"));
        }
        if to == ON {
            put_back(&w.l.root, &left);
            let what = format!("{what}, then the names");
            let mut named = at.clone();
            names_go_with_the_workshop(&mut named, w, &what);
            holds(&named, w, to, &what);
            let (done, _) = runs(&mut named, w, to, None);
            done.unwrap_or_else(|e| panic!("{what}: {e}"));
            is_whole(&named, to, &what);
        }
        seen = Some((at, left));
    }
}

const ON: ServedBy = ServedBy::Program;
const OFF: ServedBy = ServedBy::Workshop;

#[test]
fn a_first_run_with_it_on_cut_anywhere() {
    cut_everywhere(&[], ON, false);
}

#[test]
fn a_first_run_with_it_off_cut_anywhere() {
    cut_everywhere(&[], OFF, false);
}

/// The upgrade of a host whose Caddy logged the word makes a new one by itself,
/// with each of its cuts and whoever answers people after it. The run after it
/// changes nothing.
#[test]
fn a_run_that_makes_a_logged_word_new_cut_anywhere() {
    for to in [OFF, ON] {
        let w = named_world();
        let start = with_a_logged_word(&w);
        let mut state = start.clone();
        let host = tree(&w.l.root);
        runs(&mut state, &w, to, None).0.unwrap();
        is_whole(&state, to, "a new word");
        let word = state.asks.clone();
        let f = host_of(&state, &w);
        run_served_by(to, &f, &w).unwrap();
        assert!(!f.ran().iter().any(|l| l.contains("restart")), "{to:?}");
        assert_eq!(state.word(), word);
        put_back(&w.l.root, &host);
        cut_from(&w, start, &format!("a logged word, to {to:?}"), to, true);
    }
}

/// A host whose Caddy's log leaves out the word alone gets the log that leaves
/// out all, with each cut of the run and whoever answers people after it. The
/// word stays: no log had it.
#[test]
fn a_run_from_a_log_without_the_word_alone_cut_anywhere() {
    for to in [OFF, ON] {
        let w = named_world();
        let mut start = after(&w, &[OFF]);
        let word = start.asks.clone();
        let at = w.l.root.join("etc/caddy/Caddyfile");
        let names = the_word_alone(&std::fs::read_to_string(&at).unwrap());
        std::fs::write(&at, &names).unwrap();
        std::fs::write(w.l.caddy_started(), "of that file\n").unwrap();
        start.caddy = Some(names);
        let host = tree(&w.l.root);
        let mut whole = start.clone();
        let (done, cuts) = runs(&mut whole, &w, to, None);
        done.unwrap();
        assert_eq!(whole.asks, word, "to {to:?}: a new word");
        for cut in &cuts {
            put_back(&w.l.root, &host);
            let mut at = start.clone();
            let _ = runs(&mut at, &w, to, Some(cut));
            runs(&mut at, &w, to, None).0.unwrap();
            assert_eq!(at.asks, word, "to {to:?}, cut before {cut:?}: a new word");
        }
        put_back(&w.l.root, &host);
        let what = format!("a log without the word alone, to {to:?}");
        cut_from(&w, start, &what, to, true);
    }
}

/// The host as a release leaves it that knows no word: Caddy sends none, and its
/// log is Caddy's own.
fn without_the_word(w: &World) -> State {
    let mut state = after(w, &[OFF]);
    let at = w.l.root.join("etc/caddy/Caddyfile");
    let names = std::fs::read_to_string(&at).unwrap();
    let names = names.replace(its_log(&names).unwrap(), "");
    let names = names.replace(CADDYS_WORD, "");
    std::fs::write(at, &names).unwrap();
    std::fs::remove_file(w.l.root.join(CADDYS)).unwrap();
    std::fs::remove_file(w.l.caddy_started()).unwrap();
    state.files.remove(&GuestPath::new(WORKSHOPS).unwrap());
    state.caddy = Some(names);
    (state.sends, state.asks) = (None, None);
    state
}

/// The host whose word file for Caddy is gone, while Caddy runs on with the word
/// it read there.
fn with_caddys_word_lost(w: &World) -> State {
    let state = after(w, &[OFF]);
    std::fs::remove_file(w.l.root.join(CADDYS)).unwrap();
    state
}

/// The whole host starts anew: what was running is gone, what is on its disks is
/// read again, and the workshop starts where it had been started before
/// (`enabled`). None where Caddy does not start, for want of its word's file.
fn booted(state: &State, w: &World, enabled: bool) -> Option<State> {
    let read = |at: &str| std::fs::read_to_string(w.l.root.join(at)).ok();
    let mut now = state.clone();
    now.files
        .retain(|path, _| !path.as_str().starts_with("/run/"));
    (now.held, now.unit) = (false, Unit::Down);
    (now.shop, now.asks) = (Shop::Down, None);
    if let Some(names) = read("etc/caddy/Caddyfile") {
        now.sends = None;
        if names.contains(CADDYS_WORD) {
            let line = read(CADDYS)?;
            now.sends = Some(line.trim_end().rsplit(' ').next().unwrap().to_owned());
        }
        now.caddy = Some(names);
    }
    if enabled && now.has(&format!("{UNITS}/{WORKSHOP}")) {
        // The workshop's unit wants the people's socket where it is handed it.
        now.held = now.has(HANDS_OVER) && now.has(&format!("{UNITS}/{PEOPLE}"));
        now.systemctl(&["restart", WORKSHOP]);
    }
    Some(now)
}

/// A run ends before any of its steps, and then the workshop starts again by
/// itself, as after a crash, or the whole host does. The workshop never asks for
/// a word that Caddy does not send. After a boot somebody answers people where
/// somebody did before the run, and what holds between two steps holds. The next
/// run goes through and leaves the host whole.
fn starts_again_after_each_cut(name: &str, host: fn(&World) -> State) {
    let mut bad = Vec::new();
    for to in [OFF, ON] {
        let w = named_world();
        let start = host(&w);
        let was = tree(&w.l.root);
        let (done, cuts) = only_runs(&mut start.clone(), &w, to, None);
        done.unwrap_or_else(|e| panic!("{name}, to {to:?}: {e}"));
        let mut seen = None;
        for cut in &cuts {
            put_back(&w.l.root, &was);
            let what = format!("{name}, to {to:?}, cut before {cut:?}");
            let mut at = start.clone();
            let ended = only_runs(&mut at, &w, to, Some(cut)).0;
            if ended.is_ok() && matches!(cut, Cut::Call(_, Op::SetNic, _)) {
                // An address that is refused is said and stops no run.
                continue;
            }
            let left = tree(&w.l.root);
            if seen.as_ref().is_some_and(|(s, l)| *s == at && *l == left) {
                continue;
            }
            let apart = words_apart_after_a_start(&at, &w);
            bad.extend(apart.iter().map(|why| format!("{what}: {why}")));
            // One that a run stopped to let go of the people's address stays down.
            let mut crashed = at.clone();
            if at.shop != Shop::Down || !at.held {
                crashed.systemctl(&["restart", WORKSHOP]);
            }
            let boot = booted(&at, &w, start.answers());
            if let Some(boot) = boot.as_ref().filter(|_| apart.is_empty()) {
                holds(boot, &w, to, &format!("{what}, then a boot"));
                assert!(boot.answers() || !start.answers(), "{what}, then a boot");
            }
            for (then, state) in [("a crash", Some(crashed)), ("a boot", boot)] {
                let Some(mut again) = state else { continue };
                put_back(&w.l.root, &left);
                let what = format!("{what}, then {then}");
                match only_runs(&mut again, &w, to, None).0 {
                    Ok(()) => is_whole(&again, to, &what),
                    Err(why) => bad.push(format!("{what}: {why}")),
                }
            }
            seen = Some((at, left));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_new_host_starts_again_after_each_cut() {
    starts_again_after_each_cut("a new host", |_| State::new());
}

#[test]
fn a_whole_host_starts_again_after_each_cut() {
    starts_again_after_each_cut("off", |w| after(w, &[OFF]));
    starts_again_after_each_cut("on", |w| after(w, &[OFF, ON]));
    starts_again_after_each_cut("on, then off", |w| after(w, &[OFF, ON, OFF]));
}

#[test]
fn a_host_without_the_word_starts_again_after_each_cut() {
    starts_again_after_each_cut("a release without the word", without_the_word);
}

#[test]
fn a_host_with_a_logged_word_starts_again_after_each_cut() {
    starts_again_after_each_cut("a logged word", with_a_logged_word);
}

#[test]
fn a_host_that_lost_caddys_word_starts_again_after_each_cut() {
    starts_again_after_each_cut("Caddy's word file lost", with_caddys_word_lost);
}

/// A run that finds the container stopped, on a host whose program has the
/// people's address: it starts the container and has nothing to turn, so neither
/// Caddy nor the workshop starts again.
#[test]
fn a_stopped_container_that_has_its_sockets_is_started_and_nothing_else() {
    use provision::Machines as _;
    let w = named_world();
    let state = after(&w, &[OFF, ON]);
    let f = host_of(&state, &w);
    let workshop = Target::Service(Service::Workshop);
    f.port().stop(&workshop).unwrap();
    run_served_by(ON, &f, &w).unwrap();
    let ran = f.ran();
    for not in ["restart caddy".to_owned(), format!("restart {WORKSHOP}")] {
        assert!(!ran.iter().any(|line| line.contains(&not)), "{ran:#?}");
    }
}

/// A host whose drop-in for Caddy is of a build that names no time for its end:
/// the first run starts Caddy once for it, and the run that turns it on once more
/// at the turn. The workshop is left as it is but for the turn, and the run after
/// it starts neither.
#[test]
fn a_changed_drop_in_starts_caddy_once_and_nothing_at_the_next_run() {
    for (before, to, first) in [
        (&[OFF][..], OFF, [1, 0]),
        (&[OFF, ON], ON, [1, 0]),
        (&[OFF], ON, [2, 1]),
    ] {
        let w = named_world();
        let mut state = after(&w, before);
        let dropin = w.l.units().join("caddy.service.d/industry.conf");
        let text = std::fs::read_to_string(&dropin).unwrap();
        let old = text.replace("TimeoutStopSec=5s\n", "");
        assert_ne!(old, text);
        std::fs::write(&dropin, &old).unwrap();
        let read = |at: &str| std::fs::read_to_string(w.l.root.join(at)).unwrap();
        let word = state.sends.clone().unwrap();
        let with = format!("{}{old}{word}", read("etc/caddy/Caddyfile"));
        let record = format!("{:x}\n", sha2::Sha256::digest(with));
        std::fs::write(w.l.caddy_started(), record).unwrap();
        for starts in [first, [0, 0]] {
            let mut ran = Vec::new();
            let (done, _) = acts(&mut state, &w, None, |f| {
                run_served_by(to, f, &w)?;
                ran = f.ran();
                Ok(())
            });
            done.unwrap();
            let of = |what: &str| ran.iter().filter(|l| l.ends_with(what)).count();
            let got = [of("restart caddy"), of(&format!("restart {WORKSHOP}"))];
            assert_eq!(got, starts, "{before:?} to {to:?}: {ran:#?}");
            is_whole(&state, to, "a changed drop-in");
        }
    }
}

/// `create` asks whether the workshop has its sockets: before its first
/// change, and right before Caddy's names. Where the container does not answer,
/// the run stops there and says what it could not ask. Caddy keeps its names each
/// time, whoever has the people's address. A workshop that has its sockets runs
/// on, and one without them does where the first question is the one without an
/// answer. `test` writes nothing, so a 1 with words is of whoever ran it. A 1
/// without is "no": the runs that turn it on go by that.
#[test]
fn a_run_that_cannot_ask_for_the_sockets_stops_before_caddy() {
    let question = format!("test -e {HANDS_OVER}");
    let caddy = "Caddy was not changed";
    for before in [&[OFF][..], &[OFF, ON]] {
        for ended in [None, Some(Ended::Signal), Some(Ended::Exit(1))] {
            for (last, words) in [(false, "The workshop was not changed"), (true, caddy)] {
                let w = named_world();
                let state = after(&w, before);
                let was = tree(&w.l.root);
                let f = host_of(&state, &w);
                run_served_by(ON, &f, &w).unwrap();
                let calls = f.port().calls();
                let execs = calls.iter().filter(|c| matches!(c, Call::Exec(..)));
                let asked: Vec<String> = execs.map(|c| shown(c).1).collect();
                let asks = asked.iter().enumerate();
                let asks = asks.filter(|(_, line)| line.ends_with(&question));
                let asks: Vec<usize> = asks.map(|(at, _)| at).collect();
                // Where Caddy leads to the annexes' port, the question before
                // these is for what a person is told, and stops nothing.
                let told = usize::from(before.ends_with(&[ON]));
                assert!(asks.len() > told + 1, "{asked:#?}");
                let nth = if last { asks.len() - 1 } else { told };
                put_back(&w.l.root, &was);

                let f = host_of(&state, &w);
                if let Some(ended) = ended {
                    let (question, seen) = (question.clone(), Mutex::new(0));
                    f.port().guest(move |t, run, _, _| {
                        if !exec_text(t, run).ends_with(&question) {
                            return None;
                        }
                        let mut seen = seen.lock().unwrap();
                        *seen += 1;
                        (*seen == nth + 1).then(|| Ran {
                            ended,
                            stdout: Vec::new(),
                            said: "Error: no answer".to_owned(),
                        })
                    });
                } else {
                    let fault = Fault::Refused(Refusal::Invalid, Said::new("Error: no answer"));
                    f.port().fail(Op::Exec, Times::Nth(asks[nth]), fault);
                }
                let what = format!("{before:?}, {ended:?}, last {last}");
                let Err(Stop::Failed(why)) = run_served_by(ON, &f, &w) else {
                    panic!("{what}: the run went on: {:#?}", f.ran());
                };
                for words in [
                    "whether the workshop has its sockets",
                    "Error: no answer",
                    words,
                ] {
                    assert!(why.contains(words), "{what}: {why}");
                }
                let ran = f.ran();
                let has = |what: &str| ran.iter().any(|line| line.contains(what));
                assert!(!has("restart caddy"), "{what}: {ran:#?}");
                let stopped = last && before == [OFF];
                assert_eq!(
                    has(&format!("stop {WORKSHOP}")),
                    stopped,
                    "{what}: {ran:#?}"
                );
                let said = why.contains("the workshop is stopped until");
                assert_eq!(said, stopped, "{what}: {why}");
                assert!(tree(&w.l.root) == was, "{what}: a file of the host changed");
            }
        }
    }
}

/// A run ended after Caddy had the program's names, before or after the stop of
/// the workshop, which a boot may have started since. The next one stops it and
/// gives Caddy the names of now, which stay until its own turn. That run may be
/// cut anywhere too.
#[test]
fn a_run_after_one_that_ended_past_caddys_change_cut_anywhere() {
    let stop = format!("systemctl stop {WORKSHOP}");
    for ends in [stop.as_str(), "let-go"] {
        let w = named_world();
        let mut start = after(&w, &[OFF]);
        let was = tree(&w.l.root);
        let (_, cuts) = only_runs(&mut start.clone(), &w, ON, None);
        put_back(&w.l.root, &was);
        let is = |c: &&Cut| matches!(c, Cut::Command(_, line) if line.contains(ends));
        let end = cuts.iter().rfind(is).expect("the run gets there").clone();
        assert!(only_runs(&mut start, &w, ON, Some(&end)).0.is_err());
        assert!(caddy_leads(&w) && !start.has(HANDS_OVER), "{ends}");
        assert_eq!(start.shop, Shop::Down, "{ends}");
        if ends == stop {
            start.systemctl(&["restart", WORKSHOP]);
            assert!(start.answers(), "{ends}: as after a boot");
        }

        let left = tree(&w.l.root);
        let (done, cuts) = only_runs(&mut start.clone(), &w, ON, None);
        done.unwrap();
        let mut back = 0;
        for cut in &cuts {
            put_back(&w.l.root, &left);
            let mut at = start.clone();
            let _ = only_runs(&mut at, &w, ON, Some(cut));
            let leads = at.caddy.as_ref().unwrap().contains(TO_THE_PORT);
            if !leads {
                back += 1;
                assert_eq!(at.shop, Shop::Down, "{ends}, then {cut:?}");
            }
        }
        assert!(back > 30, "{ends}: the names of now for {back} steps alone");
        put_back(&w.l.root, &left);
        cut_from(&w, start, &format!("ended before {ends}"), ON, false);
    }
}

/// The fake host over `state`, which is not changed.
fn host_of(state: &State, w: &World) -> Fake {
    host(&Arc::new(Mutex::new(state.clone())), w, None)
}

#[test]
fn a_run_that_turns_it_on_cut_anywhere() {
    cut_everywhere(&[OFF], ON, false);
}

/// The run that turns it on writes Caddy's names once all else stands: from
/// Caddy's start on the next step in the container is the stop of the workshop,
/// which comes back with its sockets. The run has said before it that nobody is
/// answered till then.
/// The next run has nothing to turn.
#[test]
fn the_names_change_right_before_the_workshop_stops() {
    let w = named_world();
    let mut state = State::new();
    runs(&mut state, &w, OFF, None).0.unwrap();
    let was = tree(&w.l.root);
    let shared = Arc::new(Mutex::new(state.clone()));
    let f = host(&shared, &w, None);
    let said = run_served_by(ON, &f, &w).unwrap();
    let ran = f.ran();
    let at = |what: &str| ran.iter().position(|line| line.contains(what)).unwrap();
    let caddy = at("systemctl restart caddy");
    let next = ran[caddy + 1..].iter().find(|l| l.contains("workshop"));
    let next = next.unwrap();
    assert!(
        next.contains(&format!("systemctl stop {WORKSHOP}")),
        "{next}: {ran:#?}"
    );
    assert!(at("industry-workshop-relay.service") < caddy, "{ran:#?}");
    let told = |said: &[String]| said.iter().position(|l| l == doors::TOLD);
    let starts = said.iter().position(|l| l == CADDY_STARTS);
    assert!(told(&said).unwrap() < starts.unwrap(), "{said:#?}");

    put_back(&w.l.root, &was);
    runs(&mut state, &w, ON, None).0.unwrap();
    // The workshop knows Caddy by the word that Caddy sends from here on.
    let word = std::fs::read_to_string(w.l.root.join("etc/caddy/industry-workshop.word")).unwrap();
    let word = word.trim_end().rsplit(' ').next().unwrap();
    let at = format!("{SECRETS}/{}", settings::bridge::CALLER_WORD);
    let given = &state.files[&GuestPath::new(&at).unwrap()];
    assert_eq!(String::from_utf8_lossy(given), format!("{word}\n"));

    let f = host(&Arc::new(Mutex::new(state)), &w, None);
    let said = run_served_by(ON, &f, &w).unwrap();
    assert_eq!(told(&said), None, "{said:#?}");
    let applied = "workshop's files, programs and skills: already applied";
    assert!(said.iter().any(|l| l == applied), "{said:#?}");
}

/// The factories have their parts of the memory before Caddy starts for that
/// run. Where one does not get its part, the run stops with the names as they
/// were, and says what to do.
#[test]
fn a_part_that_fails_stops_before_the_names_change() {
    let w = named_world();
    let mut state = State::new();
    runs(&mut state, &w, OFF, None).0.unwrap();
    let was = tree(&w.l.root);
    let f = host(&Arc::new(Mutex::new(state.clone())), &w, None);
    run_served_by(ON, &f, &w).unwrap();
    let ran = f.ran();
    let at = |what: &str| ran.iter().position(|line| line.contains(what)).unwrap();
    assert!(
        at(" part acme-web ") < at("systemctl restart caddy"),
        "{ran:#?}"
    );

    put_back(&w.l.root, &was);
    let f = host(&Arc::new(Mutex::new(state)), &w, None);
    f.fail(" part acme-web ");
    let Err(Stop::Failed(why)) = run_served_by(ON, &f, &w) else {
        panic!("the run went on: {:#?}", f.ran());
    };
    assert!(why.contains("the chats that could start still do"), "{why}");
    let ran = f.ran();
    let caddy = "systemctl restart caddy";
    assert!(!ran.iter().any(|line| line.contains(caddy)), "{ran:#?}");
    // The one before the first file, and not the one at the turn.
    let stops = format!("systemctl stop {WORKSHOP}");
    let stops = ran.iter().filter(|line| line.contains(&stops));
    assert_eq!(stops.count(), 1, "{ran:#?}");
}

/// A run that stops at Caddy's start has the factories' sockets already. It says
/// which chats start until a run goes through.
#[test]
fn a_run_that_stops_at_caddy_says_which_chats_start() {
    let w = named_world();
    let mut state = State::new();
    runs(&mut state, &w, OFF, None).0.unwrap();
    let f = host(&Arc::new(Mutex::new(state)), &w, None);
    f.fail("systemctl restart caddy");
    let Err(Stop::Failed(why)) = run_served_by(ON, &f, &w) else {
        panic!("the run went on: {:#?}", f.ran());
    };
    for words in [
        "sudo journalctl -u caddy says why",
        "; on the first run no chat starts until a run goes through; on a later one the chats \
         that could start still do",
    ] {
        assert!(why.contains(words), "{words}: {why}");
    }
    let ran = f.ran();
    let has = |what: &str| ran.iter().any(|line| line.contains(what));
    assert!(
        has("systemctl restart industry-agent-96de3724.socket"),
        "{ran:#?}"
    );
    let stops = format!("systemctl stop {WORKSHOP}");
    let stops = ran.iter().filter(|line| line.contains(&stops));
    assert_eq!(stops.count(), 1, "the one before the first file: {ran:#?}");
}

/// At every line of the run that turns it on an `init` finds the container
/// taken, and the names it writes when it has it lead to the port.
#[test]
fn an_init_beside_the_run_that_turns_it_on_leaves_its_names() {
    let w = named_world();
    let mut state = State::new();
    runs(&mut state, &w, OFF, None).0.unwrap();
    let mut lines = 0;
    let (done, _) = acts(&mut state, &w, None, |f| {
        run_saying(ON, f, &w, &mut |line| {
            lines += 1;
            let Err(Stop::Failed(why)) = alone(&w.l, "init") else {
                panic!("init has it at: {line}");
            };
            assert!(why.contains("industry workshop create, process "), "{why}");
        })
    });
    done.unwrap();
    assert!(lines > 10, "{lines}");
    let (done, _) = acts(&mut state, &w, None, |f| {
        let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
        names::write_until(ON, f, &w.l, &init(&w), "example", &s, &mut |_| {}).map(|_| ())
    });
    done.unwrap();
    is_whole(&state, ON, "init after it");
    assert!(caddy_leads(&w));
}

/// A workshop with its sockets and Caddy's names of before is told apart, and
/// the next run puts it right.
#[test]
fn names_that_lead_past_the_sockets_are_seen_and_written_again() {
    let w = named_world();
    let mut state = State::new();
    runs(&mut state, &w, OFF, None).0.unwrap();
    let old = tree(&w.l.root);
    let past = |state: &State| {
        let f = host(&Arc::new(Mutex::new(state.clone())), &w, None);
        annexes_led_past(&f, &w.l)
    };
    assert!(!past(&state), "it has no sockets");
    runs(&mut state, &w, ON, None).0.unwrap();
    assert!(!past(&state), "whole");
    put_back(&w.l.root, &old);
    assert!(!caddy_leads(&w) && past(&state));
    runs(&mut state, &w, ON, None).0.unwrap();
    assert!(!past(&state));
    is_whole(&state, ON, "after names of before");
}

/// A workshop that lost its sockets is handed them again, whatever the record of
/// what a run applied says.
#[test]
fn a_workshop_without_its_sockets_is_handed_them() {
    for runs_still in [true, false] {
        let w = named_world();
        let mut state = State::new();
        runs(&mut state, &w, ON, None).0.unwrap();
        state.files.remove(&GuestPath::new(HANDS_OVER).unwrap());
        if !runs_still {
            state.shop = Shop::Down;
        }
        runs(&mut state, &w, ON, None).0.unwrap();
        is_whole(&state, ON, "its sockets gone");
    }
}

/// Where the container does not say whether the workshop has its sockets, the
/// names lead where they led.
#[test]
fn names_stay_where_the_container_does_not_answer() {
    for (runs_before, by) in [(&[OFF][..], OFF), (&[OFF, ON][..], ON)] {
        for op in [Op::State, Op::Read] {
            let w = named_world();
            let mut state = State::new();
            for by in runs_before {
                runs(&mut state, &w, *by, None).0.unwrap();
            }
            let was = caddy_leads(&w);
            assert_eq!(was, by == ON);
            let f = host(&Arc::new(Mutex::new(state)), &w, None);
            let fault = Fault::Refused(Refusal::Invalid, Said::new("no answer"));
            f.port().fail(op, Times::Always, fault);
            let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
            // It may refuse to write them, too.
            let _ = names::write_until(ON, &f, &w.l, &init(&w), "example", &s, &mut |_| {});
            assert_eq!(caddy_leads(&w), was, "{by:?} {op:?}");
        }
    }
}

#[test]
fn a_run_that_turns_it_off_cut_anywhere() {
    cut_everywhere(&[OFF, ON], OFF, false);
}

#[test]
fn a_run_of_another_build_with_it_on_cut_anywhere() {
    cut_everywhere(&[ON], ON, true);
}

#[test]
fn a_run_of_another_build_with_it_off_cut_anywhere() {
    cut_everywhere(&[OFF], OFF, true);
}
