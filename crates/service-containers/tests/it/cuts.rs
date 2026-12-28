//! `workshop create` cut before each of its steps, on a new host, on one whose
//! workshop has its sockets and on one of a release that knew none: somebody
//! answers people and hears the annexes, or doctor says that nobody does, the
//! annexes' port is root's as long as Caddy leads there, doctor knows by the
//! missing record that the run did not end, and the next run ends what the cut
//! one began. systemd is a model of what these units have it do. The
//! workshop is a stand-in that answers nobody where it is not handed its sockets.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use provision::{Call, Ended, FakeMachines, GuestPath, Keep, Ran, Said, Service, Target};
use provision::{Fault, Op, Refusal, Times};
use service_containers::names;
use service_containers::workshop::{
    Alone, Mill, PROGRAM, PROGRAM_USER, SECRETS, Stop, alone, annexes_led_past, annexes_unheard,
    create_did_not_end, forget_copies, nobody_answers, program_units,
};
use sha2::Digest as _;

mod annex_key;
mod doors;

use crate::common::Fake;
use crate::common::fake::{exec_text, shown};
use crate::program::{run_on, run_saying, stand_ins, with_a_sender};
use crate::workshop::{
    CADDYS, KEPT, NEVER_LOGGED, WORD_LEFT_OUT, WORKSHOPS, World, fix_repo_answers, fresh,
    full_world, has_all_of_now, host_answers, made, the_word_alone,
};

const UNITS: &str = "/etc/systemd/system";
const HANDS_OVER: &str = "/etc/systemd/system/industry-workshop.service.d/interface.conf";
const MILLS: &str = "/etc/systemd/system/industry-workshop.service.d/mills.conf";
/// The record of a whole run.
const APPLIED: &str = "/var/lib/industry-workshop.applied";
const PEOPLE: &str = "industry-interface.socket";
const SERVICE: &str = "industry-interface.service";
const WORKSHOP: &str = "industry-workshop.service";
/// Caddy's way to the annexes' port.
const TO_THE_PORT: &str = "port 811\n";
/// The workshop's program, and what stands for one of a release that knew no
/// sockets and answers people itself.
const SHOPS: &str = "/usr/local/bin/industry-workshop";
const EARLIER: &[u8] = b"of an earlier release";
/// The factory's MCP key, a copy of which the workshop has.
const A_KEY: &str = "INDUSTRY_MCP_KEY_ACME_WEB";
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
    Runs,
}

/// The workshop's process, by what it was started with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shop {
    Down,
    /// One of an earlier release, which answers people itself.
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
    /// The workshop starts at boot.
    enabled: bool,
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
            enabled: false,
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

    /// The workshop's program is that of a release that knew no sockets.
    fn is_earlier(&self) -> bool {
        let program = self.files.get(&GuestPath::new(SHOPS).unwrap());
        program.is_some_and(|bytes| bytes == EARLIER)
    }

    /// The workshop's process read its files.
    fn read_at_start(&mut self) {
        self.asks = self.word();
        self.shop_key = annex_key::in_the_workshop(&self.files);
    }

    /// The program's unit started: what it runs, by its files.
    fn start_unit(&mut self) {
        self.unit = match self.has(&format!("/usr/local/bin/{PROGRAM}")) {
            true => Unit::Runs,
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
            ["enable", WORKSHOP] => self.enabled = true,
            ["disable", WORKSHOP] => self.enabled = false,
            ["stop", SERVICE] => self.unit = Unit::Down,
            ["stop", PEOPLE] => self.held = false,
            ["start", PEOPLE] => self.held = true,
            ["restart", SERVICE] => self.start_unit(),
            ["try-restart", SERVICE] if self.unit != Unit::Down => self.start_unit(),
            ["try-restart", WORKSHOP] if self.shop == Shop::Down => {}
            ["restart" | "try-restart", WORKSHOP] if self.has(HANDS_OVER) => {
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
            ["restart" | "try-restart", WORKSHOP] => match self.is_earlier() {
                true => {
                    if self.held {
                        self.wrong.push("its address is another's".to_owned());
                    }
                    self.shop = Shop::Alone;
                    self.read_at_start();
                }
                // It ends with 78 before it reads a file, each time it is started.
                false => (self.shop, self.asks, self.shop_key) = (Shop::Down, None, None),
            },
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

/// The script of the step that lets go of an address, run on the container's files. The
/// calls it made of systemctl come back, and whether it went through.
fn script(files: &mut Files, args: &[String]) -> (Vec<String>, bool) {
    let dir = testing::TestDir::new("cuts-inside");
    let at = |path: &str| dir.path().join("root").join(&path[1..]);
    let ours = |path: &GuestPath| {
        let path = path.as_str();
        path.starts_with(UNITS)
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
    if named("let-go") {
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
fn runs(state: &mut State, w: &World, cut: Option<&Cut>) -> (Result<(), String>, Vec<Cut>) {
    acts(state, w, cut, |f| creates(f, w))
}

/// [`runs`], with nothing held of the order in which the run goes.
fn only_runs(state: &mut State, w: &World, cut: Option<&Cut>) -> (Result<(), String>, Vec<Cut>) {
    acts(state, w, cut, |f| run_on(f, w).map(|_| ()))
}

/// One run of `create`. Where it hands the workshop its sockets, that one stops
/// before anything else, and says so. Where Caddy has changed already, the run
/// says before Caddy changes what is amiss until the workshop is back.
fn creates(f: &Fake, w: &World) -> Result<(), Stop> {
    let changes = || {
        let calls = f.port().calls();
        calls.iter().filter(|c| !shown(c).0).count()
    };
    let has = |path: &str| {
        let path = GuestPath::new(path).unwrap();
        let on = Target::Service(Service::Workshop);
        f.port().files(&on).contains_key(&path)
    };
    let turns = !has(HANDS_OVER);
    let there = !f
        .port()
        .files(&Target::Service(Service::Workshop))
        .is_empty();
    let amiss = turns && caddy_leads(w) && there;
    let mut said: Vec<(String, usize)> = Vec::new();
    // The line of each start of Caddy.
    let mut starts: Vec<usize> = Vec::new();
    let done = run_saying(f, w, &mut |line| {
        if line.contains(CADDY_STARTS) {
            assert!(caddy_leads(w), "Caddy starts with other names");
            starts.push(said.len());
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
        // The record of what was applied is gone by then, and the workshop is off
        // at boot, and nothing else.
        assert!(turns && said[at].1 <= 2, "{said:#?}");
    }
    if let Some(first) = starts.first().filter(|_| amiss) {
        assert!(at(AMISS).is_some_and(|at| at < *first), "{said:#?}");
    }
    assert!(starts.len() <= 1, "{said:#?}");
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

/// The names written as `init` and an annex's apply write them.
fn writes_names(f: &Fake, w: &World) -> Result<(), Stop> {
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
    let names = provision::layout::load(&w.l).unwrap().unwrap().names;
    names::write(f, &w.l, &init(w), &names.unwrap(), &s, &mut |_| {}).map(|_| ())
}

/// Written so, Caddy leads to the annexes' port where the workshop has it, and
/// nowhere else.
fn names_go_with_the_workshop(state: &mut State, w: &World, what: &str) {
    let (done, _) = acts(state, w, None, |f| writes_names(f, w));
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
fn holds(state: &State, w: &World, what: &str) {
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
    let said = nobody_answers(&f, 8490).is_some();
    // A Caddy that has not started with the file it has now may lead there still,
    // where a run gives it the names of now back: the doctor says that by the
    // record of its start, and nothing else that it says of the word counts here.
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
    let old_names = !caddy_leads(w)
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
fn is_whole(state: &State, what: &str) {
    assert!(state.wrong.is_empty(), "{what}: {:?}", state.wrong);
    assert!(state.answers(), "{what}: nobody answers");
    assert!(state.has(APPLIED), "{what}: no record of the run");
    assert_eq!(state.shop, Shop::Handed, "{what}");
    assert!(state.enabled, "{what}: no boot starts the workshop");
    let caddy = state.caddy.as_ref().expect("Caddy's names");
    assert!(caddy.contains(TO_THE_PORT), "{what}: {caddy}");
    assert!(its_log(caddy).is_some(), "{what}: {caddy}");
    assert!(state.asks.is_some(), "{what}: the workshop has no word");
    assert_eq!(state.asks, state.sends, "{what}: two words");
    assert_ne!(state.asks.as_deref(), Some(KEPT), "{what}: a logged word");
    let mills = [Mill::of("acme-web")];
    for (name, _) in program_units("0.0.0.0:8490".parse().unwrap(), &mills) {
        let at = format!("{UNITS}/{name}");
        assert!(state.has(&at), "{what}: {at}");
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

/// What stands before a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    /// No container.
    Nothing,
    /// The host as a release leaves it that knew no sockets: the workshop answers
    /// people and the annexes, and Caddy leads there.
    Earlier,
    /// The host after a run on that one.
    Whole,
}
use Before::{Earlier, Nothing, Whole};

/// Every cut of the run on a host that is as `before`. `changed` puts another
/// build of both programs on the host first. After each cut the run is made again.
fn cut_everywhere(before: Before, changed: bool) {
    let w = named_world();
    let start = after(&w, before);
    cut_from(&w, start, &format!("{before:?}"), changed);
}

/// The host that is as `before`.
fn after(w: &World, before: Before) -> State {
    let mut state = State::new();
    if before == Nothing {
        return state;
    }
    let whole = |state: &mut State| {
        let (done, _) = runs(state, w, None);
        done.unwrap_or_else(|e| panic!("{before:?}: {e}"));
        is_whole(state, &format!("{before:?}"));
    };
    whole(&mut state);
    make_earlier(&mut state, w);
    if before == Whole {
        whole(&mut state);
    }
    state
}

/// Makes of a whole host one of a release that knew no sockets.
fn make_earlier(state: &mut State, w: &World) {
    for (name, _) in program_units("0.0.0.0:8490".parse().unwrap(), &[Mill::of("acme-web")]) {
        let at = GuestPath::new(&format!("{UNITS}/{name}")).unwrap();
        state
            .files
            .remove(&at)
            .unwrap_or_else(|| panic!("no {name}"));
    }
    let mut file = |path: &str, text: Option<&[u8]>| {
        let was = state.files.remove(&GuestPath::new(path).unwrap());
        assert!(was.is_some(), "no {path}");
        if let Some(text) = text {
            state
                .files
                .insert(GuestPath::new(path).unwrap(), text.to_vec());
        }
    };
    file(&format!("/usr/local/bin/{PROGRAM}"), None);
    file(SHOPS, Some(EARLIER));
    file(APPLIED, Some(b"of that release\n"));
    (state.held, state.unit) = (false, Unit::Down);
    (state.limit, state.user) = (false, false);
    state.systemctl(&["restart", WORKSHOP]);
    let (done, _) = acts(state, w, None, |f| writes_names(f, w));
    done.unwrap_or_else(|e| panic!("the names of an earlier release: {e}"));
    assert_eq!(state.shop, Shop::Alone);
    assert!(state.answers() && !caddy_leads(w) && state.wrong.is_empty());
    assert!(state.asks.is_some() && state.asks == state.sends);
}

/// The host as a release leaves it whose Caddy logs the word: [`KEPT`], in both
/// files and in both programs.
fn with_a_logged_word(w: &World) -> State {
    let mut state = after(w, Earlier);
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

/// Every cut of the run on `w` from `start`, as [`cut_everywhere`] says.
fn cut_from(w: &World, start: State, what: &str, changed: bool) {
    if changed {
        for name in [PROGRAM, "industry-workshop"] {
            std::fs::write(w.l.bin().join(name), "another build").unwrap();
        }
    }
    let host = tree(&w.l.root);
    let mut whole = start.clone();
    let (done, cuts) = runs(&mut whole, w, None);
    done.unwrap_or_else(|e| panic!("{what}: {e}"));
    is_whole(&whole, what);
    assert!(cuts.len() > 30, "{what}: only {} cuts", cuts.len());
    let same = |a: &State, b: &State, path: &str| {
        let path = GuestPath::new(path).unwrap();
        a.files.get(&path) == b.files.get(&path)
    };
    // An earlier release has a program of its own.
    let had = start.files.get(&GuestPath::new(SHOPS).unwrap());
    let of_now = had.is_some_and(|program| program != EARLIER);
    assert_eq!(same(&whole, &start, SHOPS), !changed && of_now, "{what}");
    let mut seen = None;
    for cut in &cuts {
        put_back(&w.l.root, &host);
        let what = format!("{what}, cut before {cut:?}");
        let mut at = start.clone();
        // Some steps may fail and the run goes on: then it is whole.
        let (done, _) = runs(&mut at, w, Some(cut));
        holds(&at, w, &what);
        assert!(
            same(&at, &start, SHOPS) || !at.has(APPLIED) || !same(&at, &start, APPLIED),
            "{what}: the record of the run before stands beside another program"
        );
        if done.is_ok() {
            is_whole(&at, &what);
        }
        let left = tree(&w.l.root);
        // Many steps change nothing that the next run could find.
        if seen.as_ref().is_some_and(|(s, l)| *s == at && *l == left) {
            continue;
        }
        let mut again = at.clone();
        let (done, _) = runs(&mut again, w, None);
        done.unwrap_or_else(|e| panic!("{what}, then again: {e}"));
        is_whole(&again, &format!("{what}, then again"));

        put_back(&w.l.root, &left);
        let what = format!("{what}, then the names");
        let mut named = at.clone();
        names_go_with_the_workshop(&mut named, w, &what);
        holds(&named, w, &what);
        let (done, _) = runs(&mut named, w, None);
        done.unwrap_or_else(|e| panic!("{what}: {e}"));
        is_whole(&named, &what);
        seen = Some((at, left));
    }
}

#[test]
fn a_first_run_cut_anywhere() {
    cut_everywhere(Nothing, false);
}

/// The upgrade of a host whose Caddy logged the word makes a new one by itself,
/// with each of its cuts. The run after it changes nothing.
#[test]
fn a_run_that_makes_a_logged_word_new_cut_anywhere() {
    let w = named_world();
    let start = with_a_logged_word(&w);
    let mut state = start.clone();
    let host = tree(&w.l.root);
    runs(&mut state, &w, None).0.unwrap();
    is_whole(&state, "a new word");
    let word = state.asks.clone();
    let f = host_of(&state, &w);
    run_on(&f, &w).unwrap();
    assert!(!f.ran().iter().any(|l| l.contains("restart")));
    assert_eq!(state.word(), word);
    put_back(&w.l.root, &host);
    cut_from(&w, start, "a logged word", true);
}

/// A host whose Caddy's log leaves out the word alone gets the log that leaves
/// out all, with each cut of the run. The word stays: no log had it.
#[test]
fn a_run_from_a_log_without_the_word_alone_cut_anywhere() {
    let w = named_world();
    let mut start = after(&w, Earlier);
    let word = start.asks.clone();
    let at = w.l.root.join("etc/caddy/Caddyfile");
    let names = the_word_alone(&std::fs::read_to_string(&at).unwrap());
    std::fs::write(&at, &names).unwrap();
    std::fs::write(w.l.caddy_started(), "of that file\n").unwrap();
    start.caddy = Some(names);
    let host = tree(&w.l.root);
    let mut whole = start.clone();
    let (done, cuts) = runs(&mut whole, &w, None);
    done.unwrap();
    assert_eq!(whole.asks, word, "a new word");
    for cut in &cuts {
        put_back(&w.l.root, &host);
        let mut at = start.clone();
        let _ = runs(&mut at, &w, Some(cut));
        runs(&mut at, &w, None).0.unwrap();
        assert_eq!(at.asks, word, "cut before {cut:?}: a new word");
    }
    put_back(&w.l.root, &host);
    cut_from(&w, start, "a log without the word alone", true);
}

/// The host as a release leaves it that knows no word: Caddy sends none, and its
/// log is Caddy's own.
fn without_the_word(w: &World) -> State {
    let mut state = after(w, Earlier);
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
    let state = after(w, Earlier);
    std::fs::remove_file(w.l.root.join(CADDYS)).unwrap();
    state
}

/// The whole host starts anew: what was running is gone, what is on its disks is
/// read again, and the workshop starts where it is enabled. None where Caddy does
/// not start, for want of its word's file.
fn booted(state: &State, w: &World) -> Option<State> {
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
    if now.enabled && now.has(&format!("{UNITS}/{WORKSHOP}")) {
        // The workshop's unit wants the people's socket where it is handed it.
        now.held = now.has(HANDS_OVER) && now.has(&format!("{UNITS}/{PEOPLE}"));
        now.systemctl(&["restart", WORKSHOP]);
    }
    Some(now)
}

/// `industry secrets unset` of a key the workshop has: its copy goes, and the
/// workshop that runs starts again.
fn unset(state: &mut State, w: &World) {
    let alone = alone(&w.l, "secrets unset").unwrap();
    let mut took = Vec::new();
    let (done, _) = acts(state, w, None, |f| {
        let done = forget_copies(f, &alone, &[A_KEY], &mut |_| {});
        took = done.unwrap_or_else(|held| panic!("{held:?}")).found;
        Ok(())
    });
    done.unwrap();
    assert!(!state.has(&format!("{SECRETS}/{A_KEY}")), "{took:?}");
}

/// A run ends before any of its steps, and then the workshop starts again by
/// itself, as after a crash, or by `industry secrets unset`, or the whole host
/// does. The workshop never asks for a word that Caddy does not send. After each
/// of them what holds between two steps holds: somebody answers people, or doctor
/// says that nobody does. A host whose workshop had its sockets answers after a
/// boot, wherever the run ended. The next run goes through and leaves the host
/// whole.
fn starts_again_after_each_cut(name: &str, host: fn(&World) -> State) {
    let mut bad = Vec::new();
    let w = named_world();
    let start = host(&w);
    let was = tree(&w.l.root);
    let (done, cuts) = only_runs(&mut start.clone(), &w, None);
    done.unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut seen = None;
    // How often nobody answered, and doctor said so.
    let mut nobody = 0;
    for cut in &cuts {
        put_back(&w.l.root, &was);
        let what = format!("{name}, cut before {cut:?}");
        let mut at = start.clone();
        let ended = only_runs(&mut at, &w, Some(cut)).0;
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
        let mut crashed = at.clone();
        crashed.systemctl(&["try-restart", WORKSHOP]);
        let mut without_a_key = at.clone();
        if at.there {
            unset(&mut without_a_key, &w);
        }
        let boot = booted(&at, &w);
        if let Some(boot) = boot.as_ref().filter(|_| apart.is_empty()) {
            let answers = boot.answers() || start.shop != Shop::Handed;
            assert!(answers, "{what}, then a boot");
        }
        // A Caddy whose word's file is lost holds nothing until a run went through.
        let sound = apart.is_empty() && boot.is_some();
        for (then, state) in [
            ("a crash", Some(crashed)),
            ("an unset", Some(without_a_key)),
            ("a boot", boot),
        ] {
            let Some(mut again) = state else { continue };
            put_back(&w.l.root, &left);
            let what = format!("{what}, then {then}");
            if sound {
                holds(&again, &w, &what);
                nobody += usize::from(again.there && !again.answers());
            }
            match only_runs(&mut again, &w, None).0 {
                Ok(()) => is_whole(&again, &what),
                Err(why) => bad.push(format!("{what}: {why}")),
            }
        }
        seen = Some((at, left));
    }
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(nobody > 0, "{name}: no cut left nobody to answer");
}

/// A run that stops the workshop of an earlier release and ends anywhere after that
/// leaves it off: neither a crash nor a boot starts it again. Doctor names the run,
/// and the next one starts the workshop and has it start at boot.
#[test]
fn a_create_that_is_cut_leaves_the_workshop_off_until_it_is_run_again() {
    let w = named_world();
    let start = after(&w, Earlier);
    assert!(booted(&start, &w).unwrap().answers(), "before the run");
    let was = tree(&w.l.root);
    let (done, cuts) = only_runs(&mut start.clone(), &w, None);
    done.unwrap();
    let (mut stopped, mut back) = (0, Vec::new());
    for cut in &cuts {
        put_back(&w.l.root, &was);
        let mut at = start.clone();
        let ended = only_runs(&mut at, &w, Some(cut)).0;
        if ended.is_ok() || at.shop == Shop::Alone {
            continue;
        }
        stopped += 1;
        let left = tree(&w.l.root);
        let mut crashed = at.clone();
        crashed.systemctl(&["try-restart", WORKSHOP]);
        let boot = booted(&at, &w).expect("Caddy starts");
        for (then, mut state) in [("a crash", crashed), ("a boot", boot)] {
            let what = format!("cut before {cut:?}, then {then}");
            if state.shop == Shop::Alone {
                back.push(what);
                continue;
            }
            let named = create_did_not_end(&host_of(&state, &w), &w.l);
            assert!(named || state.has(APPLIED), "{what}: doctor names no run");
            put_back(&w.l.root, &left);
            only_runs(&mut state, &w, None).0.unwrap();
            is_whole(&state, &what);
        }
    }
    assert!(stopped > 20, "{stopped}");
    assert!(
        back.is_empty(),
        "it runs again after {}: {back:#?}",
        back.len()
    );
}

#[test]
fn a_new_host_starts_again_after_each_cut() {
    starts_again_after_each_cut("a new host", |_| State::new());
}

#[test]
fn a_whole_host_starts_again_after_each_cut() {
    starts_again_after_each_cut("an earlier release", |w| after(w, Earlier));
    starts_again_after_each_cut("with its sockets", |w| {
        let state = after(w, Whole);
        std::fs::write(w.l.bin().join("industry-workshop"), "another build").unwrap();
        state
    });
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
    let state = after(&w, Whole);
    let f = host_of(&state, &w);
    let workshop = Target::Service(Service::Workshop);
    f.port().stop(&workshop).unwrap();
    run_on(&f, &w).unwrap();
    let ran = f.ran();
    for not in ["restart caddy".to_owned(), format!("restart {WORKSHOP}")] {
        assert!(!ran.iter().any(|line| line.contains(&not)), "{ran:#?}");
    }
}

/// A host whose drop-in for Caddy is of a build that names no time for its end:
/// the first run starts Caddy once for it. The workshop is left as it is but for a
/// run that hands it its sockets, and the run after it starts neither.
#[test]
fn a_changed_drop_in_starts_caddy_once_and_nothing_at_the_next_run() {
    for (before, first) in [(Whole, [1, 0]), (Earlier, [1, 1])] {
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
                run_on(f, &w)?;
                ran = f.ran();
                Ok(())
            });
            done.unwrap();
            let of = |what: &str| ran.iter().filter(|l| l.ends_with(what)).count();
            let got = [of("restart caddy"), of(&format!("restart {WORKSHOP}"))];
            assert_eq!(got, starts, "{before:?}: {ran:#?}");
            is_whole(&state, "a changed drop-in");
        }
    }
}

/// A run ended after Caddy had the program's names, and the workshop is down. A
/// boot changes nothing of that: the workshop has no sockets and answers nobody,
/// and doctor says so. The next run may be cut anywhere too.
#[test]
fn a_run_after_one_that_ended_past_caddys_change_cut_anywhere() {
    let stop = format!("systemctl stop {WORKSHOP}");
    for ends in [stop.as_str(), "let-go"] {
        let w = named_world();
        let mut start = after(&w, Earlier);
        let was = tree(&w.l.root);
        let (_, cuts) = only_runs(&mut start.clone(), &w, None);
        put_back(&w.l.root, &was);
        let is = |c: &&Cut| matches!(c, Cut::Command(_, line) if line.contains(ends));
        let end = cuts.iter().rfind(is).expect("the run gets there").clone();
        assert!(only_runs(&mut start, &w, Some(&end)).0.is_err());
        assert!(caddy_leads(&w) && !start.has(HANDS_OVER), "{ends}");
        assert_eq!(start.shop, Shop::Down, "{ends}");
        let start = booted(&start, &w).expect("Caddy starts");
        assert_eq!(start.shop, Shop::Down, "{ends}: after a boot");
        holds(&start, &w, ends);
        cut_from(&w, start, &format!("ended before {ends}"), false);
    }
}

/// The fake host over `state`, which is not changed.
fn host_of(state: &State, w: &World) -> Fake {
    host(&Arc::new(Mutex::new(state.clone())), w, None)
}

#[test]
fn a_run_on_an_earlier_release_cut_anywhere() {
    cut_everywhere(Earlier, false);
}

/// The workshop knows Caddy by the word that Caddy sends after the run that hands
/// it its sockets. The next run has nothing to do.
#[test]
fn the_run_that_hands_over_gives_the_word_that_caddy_sends() {
    let w = named_world();
    let state = after(&w, Whole);
    let word = std::fs::read_to_string(w.l.root.join("etc/caddy/industry-workshop.word")).unwrap();
    let word = word.trim_end().rsplit(' ').next().unwrap();
    let at = format!("{SECRETS}/{}", settings::bridge::CALLER_WORD);
    let given = &state.files[&GuestPath::new(&at).unwrap()];
    assert_eq!(String::from_utf8_lossy(given), format!("{word}\n"));

    let said = run_on(&host_of(&state, &w), &w).unwrap();
    assert!(!said.iter().any(|l| l == doors::TOLD), "{said:#?}");
    let applied = "workshop's files, programs and skills: already applied";
    assert!(said.iter().any(|l| l == applied), "{said:#?}");
}

/// At every line of the run that hands over an `init` finds the container
/// taken, and the names it writes when it has it lead to the port.
#[test]
fn an_init_beside_the_run_that_hands_over_leaves_its_names() {
    let w = named_world();
    let mut state = after(&w, Earlier);
    let mut lines = 0;
    let (done, _) = acts(&mut state, &w, None, |f| {
        run_saying(f, &w, &mut |line| {
            lines += 1;
            let Err(Stop::Failed(why)) = alone(&w.l, "init") else {
                panic!("init has it at: {line}");
            };
            assert!(why.contains("industry workshop create, process "), "{why}");
        })
    });
    done.unwrap();
    assert!(lines > 10, "{lines}");
    let (done, _) = acts(&mut state, &w, None, |f| writes_names(f, &w));
    done.unwrap();
    is_whole(&state, "init after it");
    assert!(caddy_leads(&w));
}

/// A workshop with its sockets and Caddy's names of before is told apart, and
/// the next run puts it right.
#[test]
fn names_that_lead_past_the_sockets_are_seen_and_written_again() {
    let w = named_world();
    let mut state = after(&w, Earlier);
    let old = tree(&w.l.root);
    let past = |state: &State| {
        let f = host(&Arc::new(Mutex::new(state.clone())), &w, None);
        annexes_led_past(&f, &w.l)
    };
    assert!(!past(&state), "it has no sockets");
    runs(&mut state, &w, None).0.unwrap();
    assert!(!past(&state), "whole");
    put_back(&w.l.root, &old);
    assert!(!caddy_leads(&w) && past(&state));
    runs(&mut state, &w, None).0.unwrap();
    assert!(!past(&state));
    is_whole(&state, "after names of before");
}

/// A workshop that lost its sockets is handed them again, whatever the record of
/// what a run applied says.
#[test]
fn a_workshop_without_its_sockets_is_handed_them() {
    for runs_still in [true, false] {
        let w = named_world();
        let mut state = State::new();
        runs(&mut state, &w, None).0.unwrap();
        state.files.remove(&GuestPath::new(HANDS_OVER).unwrap());
        if !runs_still {
            state.shop = Shop::Down;
        }
        runs(&mut state, &w, None).0.unwrap();
        is_whole(&state, "its sockets gone");
    }
}

/// Where the container does not say whether the workshop has its sockets, the
/// names lead where they led.
#[test]
fn names_stay_where_the_container_does_not_answer() {
    for before in [Earlier, Whole] {
        for op in [Op::State, Op::Read] {
            let w = named_world();
            let state = after(&w, before);
            let was = caddy_leads(&w);
            assert_eq!(was, before == Whole);
            let f = host(&Arc::new(Mutex::new(state)), &w, None);
            let fault = Fault::Refused(Refusal::Invalid, Said::new("no answer"));
            f.port().fail(op, Times::Always, fault);
            // It may refuse to write them, too.
            let _ = writes_names(&f, &w);
            assert_eq!(caddy_leads(&w), was, "{before:?} {op:?}");
        }
    }
}

#[test]
fn a_run_of_another_build_cut_anywhere() {
    cut_everywhere(Whole, true);
}
