//! `workshop create` cut before each of its steps, in every way the people's
//! address can go: somebody answers people and hears the annexes, or doctor
//! says that nobody does, the annexes' port is root's as long as Caddy leads
//! there, and the next run ends what the cut one began. The scripts of the
//! switch run as they are, on real files; systemd is a model of what these
//! units have it do.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use provision::{Call, Ended, FakeMachines, GuestPath, Keep, Ran, Said, Service, Target};
use provision::{Fault, Op, Refusal, Times};
use service_containers::workshop::{
    PROGRAM, PROGRAM_USER, ServedBy, annexes_unheard, nobody_answers, people_wait, program_units,
};

use crate::common::Fake;
use crate::common::fake::{exec_text, shown};
use crate::program::{run_served_by, stand_ins, with_a_sender};
use crate::workshop::{World, fake, fix_repo_answers, fresh, full_world, host_answers, made};

const UNITS: &str = "/etc/systemd/system";
const HANDS_OVER: &str = "/etc/systemd/system/industry-workshop.service.d/interface.conf";
const MILLS: &str = "/etc/systemd/system/industry-workshop.service.d/mills.conf";
const WAITS_FILE: &str = "/run/systemd/system/industry-interface.service.d/zzzz-waits.conf";
const PEOPLE: &str = "industry-interface.socket";
const SERVICE: &str = "industry-interface.service";
const WORKSHOP: &str = "industry-workshop.service";
/// Caddy's way to the annexes' port.
const TO_THE_PORT: &str = "port 811\n";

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
            wrong: Vec::new(),
        }
    }

    fn has(&self, path: &str) -> bool {
        self.files.contains_key(&GuestPath::new(path).unwrap())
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
            ["stop", WORKSHOP] => self.shop = Shop::Down,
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
                if self.unit == Unit::Down {
                    self.start_unit();
                }
            }
            ["restart", WORKSHOP] => {
                if self.held {
                    self.wrong.push("its address is another's".to_owned());
                }
                self.shop = Shop::Alone;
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
    let f = fake();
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
    let shared = Arc::new(Mutex::new(state.clone()));
    let f = host(&shared, w, cut);
    let done = run_served_by(by, &f, w).map(|_| ());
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
    state.there |= calls.iter().any(|c| {
        matches!(c, Call::Launch(..)) && !matches!(cut, Some(Cut::Call(_, op, _)) if *op == c.op())
    });
    if ran
        .iter()
        .any(|l| l == "systemctl restart caddy" && !failed(l))
    {
        let names = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile"));
        state.caddy = Some(names.unwrap());
    }
    let done = done.map_err(|stop| format!("{stop:?}"));
    (done, cuts)
}

/// What holds at every moment between two steps.
fn holds(state: &State, w: &World, by: ServedBy, what: &str) {
    assert!(state.wrong.is_empty(), "{what}: {:?}", state.wrong);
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
    let waits = people_wait(&f);
    assert_eq!(waits, state.held && state.unit == Unit::Sleeps, "{what}");
    let said = waits || nobody_answers(&f, by, 8490).is_some();
    assert!(
        !leads || state.shop == Shop::Handed || said || annexes_unheard(&f, &w.l),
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
    let on = by == ServedBy::Program;
    let shop = if on { Shop::Handed } else { Shop::Alone };
    assert_eq!(state.shop, shop, "{what}");
    assert!(!state.has(WAITS_FILE), "{what}: requests wait");
    let caddy = state.caddy.as_ref().expect("Caddy's names");
    assert_eq!(caddy.contains(TO_THE_PORT), on, "{what}: {caddy}");
    for (name, _) in program_units("0.0.0.0:8490".parse().unwrap()) {
        let at = format!("{UNITS}/{name}");
        if on || !name.contains("mill") {
            assert_eq!(state.has(&at), on, "{what}: {at}");
        }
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
    let what = format!("{before:?} to {to:?}");
    let w = named_world();
    let mut start = State::new();
    for by in before {
        let (done, _) = runs(&mut start, &w, *by, None);
        done.unwrap_or_else(|e| panic!("{what}: {e}"));
        is_whole(&start, *by, &what);
    }
    if changed {
        for name in [PROGRAM, "industry-workshop"] {
            std::fs::write(w.l.bin().join(name), "another build").unwrap();
        }
    }
    let host = tree(&w.l.root);
    let mut whole = start.clone();
    let (done, cuts) = runs(&mut whole, &w, to, None);
    done.unwrap_or_else(|e| panic!("{what}: {e}"));
    is_whole(&whole, to, &what);
    assert!(cuts.len() > 30, "{what}: only {} cuts", cuts.len());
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
        let (done, _) = runs(&mut at, &w, to, Some(cut));
        holds(&at, &w, to, &what);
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
            let (done, _) = runs(&mut again, &w, next, None);
            done.unwrap_or_else(|e| panic!("{what}, then {next:?}: {e}"));
            is_whole(&again, next, &format!("{what}, then {next:?}"));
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

#[test]
fn a_run_that_turns_it_on_cut_anywhere() {
    cut_everywhere(&[OFF], ON, false);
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
