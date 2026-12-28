//! The changes of a layer of industry's secrets, one at a time: a host whose
//! credstore is a folder of this test's, with `systemd-creds` a stand-in that
//! seals nothing, and whose locks are real ones. What two do at once is put in
//! order by what a command meets, never by a pause.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use industry_host::creds;
use industry_host::settings_phase_run as init;
use industry_host::{HostRunner, Needs, Never, NoAnswer, Prompt};
use provision::create::Runner;
use provision::layout::Layout;
use provision::{MachineHost, Machines, Output, Presence, Service, Target};

use crate::common::{Host, Script};
use crate::host_settings::{answers, facts, host, with_workshop};

const SHARED: &str = "industry.env";
/// What a file sealed by the stand-in begins with; it ends with [`END`], so a
/// part of one does not read.
const SEALED: &str = "sealed\n";
const END: &str = "sealed to here\n";
/// Longer than anything here takes, and an end to every wait.
const LONG: Duration = Duration::from_secs(30);

/// What is done when a command with some text in its line is asked for.
type Then = Rc<dyn Fn()>;

/// The host: the files of the credstore are real, all else is [`Host`]'s.
pub struct Vault {
    pub h: Host,
    l: Layout,
    met: RefCell<Vec<(String, Then)>>,
    /// Every line that was asked for, in order.
    pub asked: RefCell<Vec<String>>,
    /// The program that fails on the files of the credstore.
    pub fails: Cell<&'static str>,
    /// Whether `systemd-creds` seals.
    pub seals: Cell<bool>,
}

impl Vault {
    pub fn new(l: &Layout) -> Vault {
        std::fs::create_dir_all(l.credstore()).unwrap();
        Vault {
            h: Host::default(),
            l: l.clone(),
            met: RefCell::default(),
            asked: RefCell::default(),
            fails: Cell::default(),
            seals: Cell::new(true),
        }
    }

    /// `then`, before each command with `part` in its line, and before each ask
    /// of the machines where `part` is `machines`.
    pub fn meets(&self, part: &str, then: impl Fn() + 'static) {
        let then: Then = Rc::new(then);
        self.met.borrow_mut().push((part.to_owned(), then));
    }

    /// [`Vault::meets`], the first time alone.
    pub fn once(&self, part: &str, then: impl FnOnce() + 'static) {
        let then = Cell::new(Some(then));
        self.meets(part, move || {
            if let Some(then) = then.take() {
                then();
            }
        });
    }

    fn meet(&self, line: &str) {
        self.asked.borrow_mut().push(line.to_owned());
        let met: Vec<Then> = {
            let met = self.met.borrow();
            let here = met.iter().filter(|(part, _)| line.contains(part));
            here.map(|(_, then)| then.clone()).collect()
        };
        met.iter().for_each(|then| then());
    }

    fn file(&self, args: &[String]) -> bool {
        let store = self.l.credstore().display().to_string();
        args.iter().any(|a| a.starts_with(&store))
    }
}

fn said(status: i32, stdout: &[u8]) -> io::Result<Output> {
    Ok(Output {
        status: Some(status),
        stdout: stdout.to_vec(),
        stderr: if status == 0 { "" } else { "it failed" }.to_owned(),
        stderr_bytes: 0,
    })
}

impl Runner for Vault {
    fn machine_host(&self) -> impl MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        self.meet("machines");
        self.h.port()
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.meet(&format!("{program} {}", args.join(" ")));
        if !self.file(args) {
            return self.h.ask(program, args);
        }
        if program == self.fails.get() {
            return said(1, b"");
        }
        if program == "systemd-creds" {
            let at = args.iter().find(|a| a.starts_with('/')).unwrap();
            let text = std::fs::read_to_string(at).unwrap_or_default();
            let whole = text.strip_prefix(SEALED).and_then(|t| t.strip_suffix(END));
            return said(i32::from(whole.is_none()), whole.unwrap_or("").as_bytes());
        }
        let done = Command::new(program).args(args).output()?;
        said(done.status.code().unwrap(), &done.stdout)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    /// Seals in two parts, and meets `half` between them.
    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        use std::io::Write;
        self.meet(&format!("{program} {}", args.join(" ")));
        assert_eq!((program, args[0].as_str()), ("systemd-creds", "encrypt"));
        if !self.seals.get() {
            return said(1, b"");
        }
        let mut to = std::fs::File::create(&args[3])?;
        to.write_all(SEALED.as_bytes())?;
        to.write_all(&stdin[..stdin.len() / 2])?;
        self.meet("half");
        to.write_all(&stdin[stdin.len() / 2..])?;
        to.write_all(END.as_bytes())?;
        said(0, b"")
    }
}

impl HostRunner for Vault {
    fn host(&self) -> impl MachineHost + provision::BridgeProbe + '_ {
        self.h.host()
    }
}

/// The layer's file as it lies there.
fn bytes(l: &Layout, layer: &str) -> Vec<u8> {
    std::fs::read(l.credstore().join(layer)).unwrap()
}

pub fn put(l: &Layout, layer: &str, text: &str) {
    std::fs::create_dir_all(l.credstore()).unwrap();
    std::fs::write(l.credstore().join(layer), format!("{SEALED}{text}{END}")).unwrap();
}

pub fn text(l: &Layout, layer: &str) -> String {
    creds::read(&Vault::new(l), l, layer).unwrap()
}

fn value(l: &Layout, name: &str) -> Option<String> {
    settings::envfile::value_of(&text(l, SHARED), name)
}

fn lock_of(l: &Layout, layer: &str) -> PathBuf {
    l.names_lock()
        .with_file_name(format!("industry-secrets-{layer}.lock"))
}

/// Whether nobody changes `layer` right now.
pub fn free(l: &Layout, layer: &str) -> bool {
    std::fs::create_dir_all(l.names_lock().parent().unwrap()).unwrap();
    !matches!(
        files::Lock::new().take(&lock_of(l, layer)),
        Err(files::Locked::Held(_))
    )
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

const GONE: &str = "GONE";
const LINE: &str = "c2VjcmV0XZhbHVl==";
const MCP: &str = "INDUSTRY_MCP_KEY_ACME_WEB";
const START: &str = "KEPT=k\nc2VjcmV0XZhbHVl==\nGONE=g\nINDUSTRY_MCP_KEY_ACME_WEB=old\n";
/// A key that `init` makes, and one that it asks for.
const MADE: &str = "INDUSTRY_GATEWAY_KEY_ACME_WEB";
const ASKED: &str = "INDUSTRY_MODEL_TOKEN_MAIN";

/// The roads to a change of the shared layer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Road {
    Set,
    Unset,
    UnsetLine,
    Renew,
    Init,
}

impl Road {
    const ALL: [Road; 5] = [
        Road::Set,
        Road::Unset,
        Road::UnsetLine,
        Road::Renew,
        Road::Init,
    ];

    fn go(self, r: &Vault, l: &Layout, say: &mut impl FnMut(&str)) -> Result<(), String> {
        match self {
            Road::Set => creds::set(r, l, None, "NEW", "n", say),
            Road::Unset => creds::unset(r, l, None, None, &[GONE], say),
            Road::UnsetLine => creds::unset_line(r, l, None, None, 2, say),
            Road::Renew => {
                let s = settings::load(&l.settings()).unwrap();
                creds::renew(r, l, &s, "acme-web", say)
            }
            Road::Init => init(r, l, &answers(), &facts(), &mut Never, say).map(|_| ()),
        }
    }

    /// Whether its change is in the layer.
    fn holds(self, l: &Layout) -> bool {
        match self {
            Road::Set => value(l, "NEW").is_some(),
            Road::Unset => value(l, GONE).is_none(),
            Road::UnsetLine => !text(l, SHARED).contains(LINE),
            Road::Renew => value(l, MCP).is_some_and(|v| v != "old"),
            Road::Init => value(l, MADE).is_some(),
        }
    }
}

fn started() -> (testing::TestDir, Layout) {
    let (root, l) = host();
    with_workshop(&l);
    put(&l, SHARED, START);
    (root, l)
}

/// Of each two roads, the second begins while the first writes: it says for
/// which process it waits, and both changes are in the layer.
#[test]
fn two_changes_at_once_are_both_in_the_layer() {
    for first in Road::ALL {
        for second in Road::ALL {
            // Two removals meet at the container's lock before this one.
            let removal = |r: Road| matches!(r, Road::Unset | Road::UnsetLine);
            if first == second || removal(first) && removal(second) {
                continue;
            }
            let (_root, l) = started();
            let r = Vault::new(&l);
            let (tell, told) = mpsc::channel::<String>();
            let other = Rc::new(RefCell::new(None));
            let (keeps, at) = (other.clone(), l.clone());
            r.once("systemd-creds encrypt", move || {
                let ran = std::thread::spawn(move || {
                    let line = |m: &str| {
                        if m.starts_with("waiting for the change") {
                            let _ = tell.send(m.to_owned());
                        }
                    };
                    second.go(&Vault::new(&at), &at, &mut { line })
                });
                let waits = told.recv_timeout(LONG).unwrap_or_default();
                *keeps.borrow_mut() = Some((ran, waits));
            });
            first.go(&r, &l, &mut quiet()).unwrap();
            let (ran, waits) = other.take().unwrap();
            ran.join().unwrap().unwrap();
            assert!(first.holds(&l), "{first:?} is lost to {second:?}");
            assert!(second.holds(&l), "{second:?} is lost to {first:?}");
            assert_eq!(value(&l, "KEPT").as_deref(), Some("k"));
            assert_eq!(
                waits,
                format!(
                    "waiting for the change at work on industry.env: industry, process {}, 60 \
                     seconds at most",
                    std::process::id()
                )
            );
        }
    }
}

/// A key is taken out while `renew` of another one is at work, after its first
/// look at the secrets: it stays out, and the new key is there.
#[test]
fn a_key_taken_out_during_a_renew_stays_out() {
    let (_root, l) = started();
    let r = Vault::new(&l);
    let at = l.clone();
    r.once("machines", move || {
        creds::unset(&Vault::new(&at), &at, None, None, &[GONE], &mut quiet()).unwrap();
    });
    Road::Renew.go(&r, &l, &mut quiet()).unwrap();
    assert_eq!(value(&l, GONE), None, "the key that was taken out is back");
    assert!(Road::Renew.holds(&l), "the new key is not there");
}

/// Nobody has the layer while a unit starts again, or while the workshop's
/// container or a factory's machine is spoken to, however long that hangs.
#[test]
fn the_layer_is_free_while_units_and_machines_are_at_work() {
    for (road, units) in [
        (Road::Set, true),
        (Road::Unset, true),
        (Road::UnsetLine, true),
        (Road::Renew, false),
    ] {
        let (_root, l) = started();
        let r = Vault::new(&l);
        r.h.port()
            .machine(&Target::Service(Service::Workshop), Presence::Running);
        let seen = Rc::new(RefCell::new(Vec::new()));
        for what in ["systemctl try-restart", "machines"] {
            let (to, at) = (seen.clone(), l.clone());
            r.meets(what, move || {
                to.borrow_mut().push((what, free(&at, SHARED)))
            });
        }
        match road {
            // One the workshop has a copy of, so its container is asked.
            Road::Unset => {
                creds::unset(&r, &l, None, None, &[MCP], &mut quiet()).unwrap();
            }
            _ => road.go(&r, &l, &mut quiet()).unwrap(),
        }
        let seen = seen.take();
        let met = |what: &str| seen.iter().any(|(w, _)| *w == what);
        assert_eq!(met("systemctl try-restart"), units, "{road:?}: {seen:?}");
        let machines = matches!(road, Road::Unset | Road::Renew);
        assert_eq!(met("machines"), machines, "{road:?}: {seen:?}");
        assert!(
            seen.iter().all(|(_, free)| *free),
            "{road:?} holds the layer: {seen:?}"
        );
    }
}

/// Past its minute a change is refused with the process it waited for, and the
/// layer lies there byte for byte.
#[test]
fn a_change_gives_up_after_a_minute() {
    for road in Road::ALL {
        let (_root, l) = started();
        let before = bytes(&l, SHARED);
        let lock = files::Lock::new();
        let held = lock.take_as(&lock_of(&l, SHARED), "industry").unwrap();
        std::fs::write(lock_of(&l, SHARED), "industry, process 4242\n").unwrap();
        let r = Vault::new(&l);
        let mut lines = Vec::new();
        let (done, waited) =
            files::paused(|| road.go(&r, &l, &mut |m: &str| lines.push(m.to_owned())));
        drop(held);
        assert_eq!(
            done.unwrap_err(),
            format!(
                "waited 60 seconds for the change at work on industry.env: industry, process \
                 4242. This one gave up and industry.env was not changed: run it again when \
                 that one has ended, and leave the lock {} where it is",
                lock_of(&l, SHARED).display()
            )
        );
        lines.retain(|m| m.starts_with("waiting for the change"));
        assert_eq!(
            lines,
            [
                "waiting for the change at work on industry.env: industry, process 4242, 60 \
                 seconds at most"
            ],
            "{road:?}"
        );
        assert_eq!(waited, Duration::from_secs(60), "{road:?}");
        assert_eq!(bytes(&l, SHARED), before, "{road:?} changed the layer");
    }
}

/// What lies beside the shared layer, but for the copy of the one before.
fn beside(l: &Layout) -> Vec<PathBuf> {
    let all = std::fs::read_dir(l.credstore()).unwrap();
    all.map(|e| e.unwrap().path())
        .filter(|p| !p.ends_with(SHARED) && !p.ends_with("industry.env.previous"))
        .collect()
}

/// A run that is killed anywhere in a write leaves the layer of before, whole,
/// and the next change clears what lies beside it, but no copy of a person's.
#[test]
fn a_kill_leaves_a_whole_layer() {
    for cut in ["systemd-creds encrypt", "half", "mv "] {
        let (_root, l) = started();
        let before = bytes(&l, SHARED);
        let r = Vault::new(&l);
        r.once(cut, || panic!("killed"));
        let run = std::panic::AssertUnwindSafe(|| Road::Set.go(&r, &l, &mut quiet()));
        std::panic::catch_unwind(run).unwrap_err();
        assert_eq!(bytes(&l, SHARED), before, "a kill at {cut:?} left a part");
        let left = beside(&l).len();
        assert_eq!(left, usize::from(cut != "systemd-creds encrypt"), "{cut:?}");
        let own = l.credstore().join("industry.env.new");
        std::fs::write(&own, "a person's").unwrap();
        Road::Unset.go(&Vault::new(&l), &l, &mut quiet()).unwrap();
        assert_eq!(beside(&l), [own], "{cut:?}");
        assert_eq!(value(&l, GONE), None, "{cut:?}");
        assert_eq!(value(&l, "NEW"), None, "{cut:?}");
    }
}

/// The process that sealed for a killed run lives on, and writes to its file
/// between the next change's seal and its rename, or once the new layer is in
/// place: the layer is the one of that next change.
#[test]
fn what_a_killed_run_started_does_not_reach_the_layer() {
    for late in [false, true] {
        let (_root, l) = started();
        let r = Vault::new(&l);
        let at = Rc::new(RefCell::new(PathBuf::new()));
        let (to, host) = (at.clone(), l.clone());
        r.once("half", move || {
            to.replace(beside(&host).remove(0));
            panic!("killed");
        });
        let run = std::panic::AssertUnwindSafe(|| Road::Set.go(&r, &l, &mut quiet()));
        std::panic::catch_unwind(run).unwrap_err();
        let at = at.take();
        let old = format!("{SEALED}{START}NEW=n\n{END}");
        let next = Vault::new(&l);
        if late {
            // It has its file open by then, and writes after the rename.
            let open = Rc::new(RefCell::new(None));
            let to = open.clone();
            next.once("half", move || {
                let mut file = std::fs::OpenOptions::new();
                file.write(true).create(true).truncate(false);
                to.replace(Some(file.open(&at).unwrap()));
            });
            next.once("systemctl try-restart", move || {
                use std::io::Write;
                let mut file = open.take().unwrap();
                file.set_len(0).unwrap();
                file.write_all(old.as_bytes()).unwrap();
            });
        } else {
            next.once("mv ", move || {
                let part = at.with_extension("part");
                std::fs::write(&part, old).unwrap();
                std::fs::rename(&part, &at).unwrap();
            });
        }
        Road::Unset.go(&next, &l, &mut quiet()).unwrap();
        assert_eq!(
            value(&l, GONE),
            None,
            "late {late}: the removed key is back"
        );
        assert_eq!(value(&l, "NEW"), None, "late {late}");
        assert_eq!(value(&l, "KEPT").as_deref(), Some("k"), "late {late}");
    }
}

/// A new layer that cannot be made, or not put in place, is an error that says
/// how the layer stands: byte for byte as before, no unit starts again and
/// nothing is left beside it.
#[test]
fn a_write_that_fails_is_told_and_changes_nothing() {
    for (fails, why) in [
        ("systemd-creds encrypt", "cannot encrypt industry.env: "),
        ("mv", "cannot replace industry.env: mv "),
    ] {
        for road in Road::ALL {
            let (_root, l) = started();
            let before = bytes(&l, SHARED);
            let r = Vault::new(&l);
            // The layer is still to be read, and only then the seal fails.
            if fails == "mv" {
                r.fails.set("mv");
            } else {
                r.seals.set(false);
            }
            let mut said = Vec::new();
            let e = road
                .go(&r, &l, &mut |m: &str| said.push(m.to_owned()))
                .unwrap_err();
            let kept = l.credstore().join("industry.env.previous");
            let end = format!(
                "; industry.env was not changed, and {} is a copy of it",
                kept.display()
            );
            assert!(e.starts_with(why) && e.ends_with(&end), "{road:?}: {e}");
            let done = ["before its last change", "still holds"];
            assert!(
                !said.iter().any(|m| done.iter().any(|d| m.contains(d))),
                "{road:?}: {said:?}"
            );
            assert_eq!(bytes(&l, SHARED), before, "{road:?}");
            assert_eq!(beside(&l), Vec::<PathBuf>::new(), "{road:?}");
            let asked = r.asked.borrow();
            assert!(!asked.iter().any(|a| a.contains("restart")), "{asked:?}");
        }
    }
}

/// Root alone opens the lock, as whoever has it open can hold it.
#[test]
fn the_lock_is_roots_alone() {
    use std::os::unix::fs::PermissionsExt;
    let (_root, l) = started();
    Road::Set.go(&Vault::new(&l), &l, &mut quiet()).unwrap();
    let mode = std::fs::metadata(lock_of(&l, SHARED))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// What is told after a removal goes by the secrets of then: a name that was
/// set again meanwhile is said to be set.
#[test]
fn an_unset_tells_what_is_set_by_then() {
    let (_root, l) = started();
    let r = Vault::new(&l);
    let at = l.clone();
    r.once("systemctl try-restart", move || {
        creds::set(&Vault::new(&at), &at, None, MCP, "again", &mut quiet()).unwrap();
    });
    let mut lines = Vec::new();
    let say = &mut |m: &str| lines.push(m.to_owned());
    creds::unset(&r, &l, None, None, &[MCP], say).unwrap();
    let again = format!("{MCP} is still set in industry.env, and the next sudo industry");
    assert!(lines.iter().any(|m| m.starts_with(&again)), "{lines:#?}");
}

/// Each road that takes a value out of the layer or puts another in its place
/// says whose earlier value the copy beside it holds, and the ones that add a
/// name say nothing of it.
#[test]
fn every_road_tells_whose_earlier_value_the_copy_holds() {
    for road in Road::ALL {
        let (_root, l) = started();
        let mut lines = Vec::new();
        let say = &mut |m: &str| lines.push(m.to_owned());
        road.go(&Vault::new(&l), &l, say).unwrap();
        let told = lines.iter().filter_map(|m| m.split_once(" still holds "));
        let whose: Vec<&str> = told
            .map(|(_, rest)| rest.split_once(", until ").unwrap().0)
            .collect();
        let want: &[&str] = match road {
            Road::Set | Road::Init => &[],
            Road::Unset => &["the earlier value of GONE"],
            Road::UnsetLine => &["the earlier value of a line with no name to show"],
            Road::Renew => &["the earlier value of INDUSTRY_MCP_KEY_ACME_WEB"],
        };
        assert_eq!(whose, want, "{road:?}: {lines:#?}");
        assert!(!lines.iter().any(|m| m.contains("c2Vj")), "{lines:#?}");
    }
}

/// The command that takes the copy away does so as it is pasted, whatever is in
/// the path, and leaves the layer.
#[test]
fn the_command_for_the_kept_copy_can_be_pasted() {
    let root = testing::TestDir::new("industry-kept");
    let l = Layout::under(&root.join("it's a $(false); root"));
    put(&l, "acme-web.env", "A_A=1\nB_B=2\n");
    let mut lines = Vec::new();
    let say = &mut |m: &str| lines.push(m.to_owned());
    creds::unset(&Vault::new(&l), &l, None, Some("acme-web"), &["A_A"], say).unwrap();
    let copy = l.credstore().join("acme-web.env.previous");
    assert!(copy.exists());
    let command = lines.iter().find_map(|m| m.split_once(": sudo "));
    let (_, command) = command.unwrap_or_else(|| panic!("{lines:#?}"));
    let done = Command::new("sh").args(["-c", command]).status().unwrap();
    assert!(done.success() && !copy.exists(), "{command}");
    assert_eq!(text(&l, "acme-web.env"), "B_B=2\n");
}

/// Two setups try at once whether a key can be kept, each with a file of its
/// own.
#[test]
fn the_probe_has_a_file_of_its_own() {
    let (_root, l) = started();
    let r = Vault::new(&l);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (to, at) = (seen.clone(), l.clone());
    r.meets("half", move || to.borrow_mut().extend(beside(&at)));
    for _ in 0..2 {
        creds::probe_write(&r, &l, SHARED).unwrap();
        assert_eq!(beside(&l), Vec::<PathBuf>::new(), "the probe is left there");
    }
    let seen = seen.take();
    assert!(seen.len() == 2 && seen[0] != seen[1], "{seen:?}");
}

/// The secrets are sealed in one place of the workspace, so no other one can
/// write a layer beside the lock.
#[test]
fn one_function_seals_the_secrets() {
    fn sources(dir: &std::path::Path, to: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let at = e.unwrap().path();
            if at.is_dir() {
                sources(&at, to);
            } else if at.extension().is_some_and(|x| x == "rs") {
                to.push(at);
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for e in std::fs::read_dir(&crates).unwrap() {
        let src = e.unwrap().path().join("src");
        if src.is_dir() {
            sources(&src, &mut found);
        }
    }
    assert!(found.len() > 100, "{}", found.len());
    let mut seals = Vec::new();
    for at in found {
        let text = std::fs::read_to_string(&at).unwrap();
        // A crate's own tests stand at the end of a file.
        let program = text.split("#[cfg(test)]\nmod ").next().unwrap();
        for part in ["\"encrypt\"", "systemd-creds encrypt"] {
            for _ in program.matches(part) {
                seals.push(at.strip_prefix(&crates).unwrap().display().to_string());
            }
        }
    }
    assert_eq!(seals, ["industry-host/src/creds.rs"]);
}

/// A person who answers from a script, and what happens on the host right
/// before they answer the secret `at`, or, where that is empty, a question that
/// is none.
struct Asked<'a> {
    person: Script,
    at: &'a str,
    then: Box<dyn Fn() + 'a>,
}

impl Prompt for Asked<'_> {
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, NoAnswer> {
        if self.at.is_empty() {
            (self.then)();
        }
        self.person.line(question, default)
    }

    fn hidden(&mut self, question: &str) -> Result<String, NoAnswer> {
        if question == self.at {
            (self.then)();
        }
        self.person.hidden(question)
    }

    fn wait(&mut self, message: &str) -> Result<(), NoAnswer> {
        self.person.wait(message)
    }
}

const APP_KEY: &str = settings::ADAPTER_APP_KEY;
const ID: &str = settings::ADAPTER_CLIENT_ID;
const SECRET: &str = settings::ADAPTER_CLIENT_SECRET;
const OLD_ID: &str = settings::GITHUB_CLIENT_ID;

/// Every key the settings of [`started`] need, but `without`.
fn complete(without: &[&str]) -> String {
    let all = [
        APP_KEY,
        ID,
        SECRET,
        ASKED,
        "INDUSTRY_MODEL_TOKEN_BACKUP",
        MADE,
        MCP,
        "INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
    ];
    let here = all.iter().filter(|n| !without.contains(n));
    let key = "0123456789abcdef0123456789abcdef0123";
    here.map(|n| format!("{n}={key}\n")).collect()
}

/// `init` on a host whose layer lacks `without`: its person gives `answers`,
/// and right before the answer to `at` this does `then`. What `init` waits for,
/// and what it said.
fn init_while(
    l: &Layout,
    without: &[&str],
    given: &[&str],
    at: &str,
    then: impl Fn(&Vault),
) -> (Needs, Vec<String>) {
    put(l, SHARED, &format!("GONE=g\n{}", complete(without)));
    let mut person = Script::default();
    person.hidden.extend(given.iter().map(|v| (*v).to_owned()));
    let mut asked = Asked {
        person,
        at,
        then: Box::new(|| then(&Vault::new(l))),
    };
    let mut said = Vec::new();
    let needs = init(
        &Vault::new(l),
        l,
        &answers(),
        &facts(),
        &mut asked,
        &mut |m| said.push(m.to_owned()),
    );
    assert!(
        asked.person.asked_hidden.iter().any(|q| q == at),
        "{at} is not asked for"
    );
    (needs.unwrap(), said)
}

fn unset(l: &Layout, name: &str) -> impl Fn(&Vault) {
    move |r| creds::unset(r, l, None, None, &[name], &mut quiet()).unwrap()
}

fn set(l: &Layout, name: &str, value: &str) -> impl Fn(&Vault) {
    move |r| creds::set(r, l, None, name, value, &mut quiet()).unwrap()
}

/// A key is taken out while `init` waits for an answer: it stays out, and the
/// answer is written. Where the settings need it, `init` says that it is
/// missing, whether it is one that is asked for or one that `init` makes.
#[test]
fn what_is_taken_out_while_init_asks_stays_out() {
    for (name, needed) in [
        (GONE, false),
        (APP_KEY, true),
        ("INDUSTRY_MODEL_TOKEN_BACKUP", true),
        (MADE, true),
        (MCP, true),
    ] {
        let (_root, l) = started();
        let (needs, said) = init_while(&l, &[ASKED], &["typed"], ASKED, unset(&l, name));
        assert_eq!(value(&l, name), None, "{name} is back");
        assert_eq!(value(&l, ASKED).as_deref(), Some("typed"));
        let missing: &[&str] = if needed { &[name] } else { &[] };
        assert_eq!(needs.secrets, missing, "{name}: {said:#?}");
        let line = format!(
            "{name} was taken out of industry.env while this ran: none is made in its place"
        );
        assert_eq!(
            said.contains(&line),
            [MADE, MCP].contains(&name),
            "{said:#?}"
        );
    }
}

/// With no app ID in the settings, whether the app's key is there is told as it
/// is at the end of the questions.
#[test]
fn the_apps_key_is_looked_for_when_the_questions_are_over() {
    for taken in [false, true] {
        let (_root, l) = started();
        let toml = l.settings().join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let text = text.replacen("[adapter]\napp_id = 123456\n", "", 1);
        std::fs::write(&toml, text).unwrap();
        let (needs, _) = init_while(&l, &[ASKED], &["typed"], ASKED, |r| {
            if taken {
                unset(&l, APP_KEY)(r);
            }
        });
        assert_eq!((needs.github, needs.app_key), (true, !taken));
    }
}

/// What `init` asked for was set meanwhile, under either of its names: that
/// value is kept, and said to be.
#[test]
fn what_is_set_while_init_asks_is_kept() {
    for (asked, by) in [
        (ASKED, ASKED),
        (APP_KEY, APP_KEY),
        (APP_KEY, settings::GITHUB_APP_KEY),
    ] {
        let (_root, l) = started();
        let (needs, said) = init_while(&l, &[asked], &["typed"], asked, set(&l, by, "theirs"));
        assert_eq!(value(&l, by).as_deref(), Some("theirs"), "{by}");
        assert!(
            !text(&l, SHARED).contains("typed"),
            "{by}: the typed one is written"
        );
        assert_eq!(needs.secrets, Vec::<String>::new());
        let line = format!("{asked} has a value in industry.env by now, so it stays");
        assert!(said.contains(&line), "{by}: {said:#?}");
    }
}

/// What a person typed of the sign-in's client is written while the pair is the
/// one that stood when it was asked for, and else none of it: an ID and a
/// secret that do not belong together are never made a pair.
#[test]
fn the_client_id_and_its_secret_stay_a_pair() {
    let none = "the app's client ID or its secret changed in industry.env since they were asked \
                for, and the two belong together: what was typed for ";
    // What is missing, what is done before the secret is given, and then the ID
    // under either name, the secret, what is still missing and what is not
    // written.
    type Then = fn(&Layout, &Vault);
    type Case<'a> = (
        &'a [&'a str],
        Then,
        Option<&'a str>,
        Option<&'a str>,
        &'a [&'a str],
        Option<&'a str>,
    );
    let keep: Then = |_, _| {};
    let new: Then = |l, r| set(l, ID, "theirs")(r);
    let old: Then = |l, r| set(l, OLD_ID, "theirs")(r);
    let gone: Then = |l, r| unset(l, ID)(r);
    let whole = "0123456789abcdef0123456789abcdef0123";
    let both = format!("{ID} and {SECRET}");
    let cases: [Case; 6] = [
        (
            &[ID, SECRET],
            keep,
            Some("typed-id"),
            Some("typed"),
            &[],
            None,
        ),
        (&[SECRET], keep, Some(whole), Some("typed"), &[], None),
        (
            &[ID, SECRET],
            new,
            Some("theirs"),
            None,
            &[SECRET],
            Some(&both),
        ),
        (
            &[ID, SECRET],
            old,
            Some("theirs"),
            None,
            &[SECRET],
            Some(&both),
        ),
        (
            &[SECRET],
            new,
            Some("theirs"),
            None,
            &[SECRET],
            Some(SECRET),
        ),
        (&[SECRET], gone, None, None, &[ID, SECRET], Some(SECRET)),
    ];
    for (i, (without, then, id, secret, missing, not_written)) in cases.into_iter().enumerate() {
        let (_root, l) = started();
        let given: &[&str] = if without.len() == 2 {
            &["typed-id", "typed"]
        } else {
            &["typed"]
        };
        let (needs, said) = init_while(&l, without, given, SECRET, |r| then(&l, r));
        let has = value(&l, ID).or_else(|| value(&l, OLD_ID));
        assert_eq!(has.as_deref(), id, "case {i}: {said:#?}");
        assert_eq!(value(&l, SECRET).as_deref(), secret, "case {i}: {said:#?}");
        assert_eq!(needs.secrets, missing, "case {i}");
        let line = said.iter().find(|m| m.starts_with(none));
        let want = not_written.map(|names| {
            format!("{none}{names} is not written. Set both with sudo industry secrets set")
        });
        assert_eq!(line, want.as_ref(), "case {i}: {said:#?}");
    }
}

/// A key that was there when `init` began, and is taken out while the app's
/// setup asks, is not made anew.
#[test]
fn what_is_taken_out_during_the_apps_setup_stays_out() {
    let (_root, l) = started();
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = text.replacen("[adapter]\napp_id = 123456\n", "", 1);
    std::fs::write(&toml, text).unwrap();
    put(&l, SHARED, &complete(&[APP_KEY]));
    let took = Cell::new(false);
    let mut asked = Asked {
        person: Script::default(),
        at: "",
        then: Box::new(|| {
            if !took.replace(true) {
                unset(&l, MADE)(&Vault::new(&l));
            }
        }),
    };
    let r = Vault::new(&l);
    let needs = init(&r, &l, &answers(), &facts(), &mut asked, &mut quiet()).unwrap();
    assert!(took.get(), "the setup asked nothing");
    assert_eq!(value(&l, MADE), None, "the key is back");
    assert_eq!(needs.secrets, [MADE]);
}

/// What `init` refuses in the secrets, it refuses also when it came while a
/// person was asked, and writes nothing.
#[test]
fn a_refused_line_that_comes_while_init_asks_is_refused() {
    let (_root, l) = started();
    put(&l, SHARED, &complete(&[ASKED]));
    let mut person = Script::default();
    person.hidden.push_back("typed".to_owned());
    let mut asked = Asked {
        person,
        at: ASKED,
        then: Box::new(|| {
            put(&l, SHARED, "KEPT=two words\n");
        }),
    };
    let r = Vault::new(&l);
    let e = init(&r, &l, &answers(), &facts(), &mut asked, &mut quiet()).unwrap_err();
    assert!(e.starts_with("industry's secrets, line 1: "), "{e}");
    assert_eq!(text(&l, SHARED), "KEPT=two words\n");
}
