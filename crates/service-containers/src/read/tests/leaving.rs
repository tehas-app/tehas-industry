//! The ways back, and what is left of a factory that is gone.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io;
use std::sync::{Arc, Mutex};

use factory_api::factory::{Backend, Output};
use factory_read::Mark;
use provision::create::Runner;
use provision::layout::{READ_FORWARD, READ_PASS};
use provision::{Ended, GuestPath, Ran};
use settings::Settings;

use super::*;
use crate::read::{files_out, gone, is_left_over, leave, led_back, moved_back, over_https};

/// The host: its commands and the container of the workshop, whose key files
/// are in `keys`. From the step `ends` on nothing is done any more.
pub(super) struct Host {
    pub(super) machines: FakeMachines,
    pub(super) keys: Arc<Mutex<BTreeSet<String>>>,
    pub(super) ran: RefCell<Vec<String>>,
    /// Those of `ran` that went through.
    pub(super) done: RefCell<Vec<String>>,
    pub(super) ends: Cell<usize>,
    /// Called before each step.
    pub(super) before: Box<dyn Fn()>,
    pub(super) s: Settings,
}

/// The settings of the example with a workshop, for `factories`.
pub(super) fn settings_of(l: &Layout, factories: &[&str]) -> Settings {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let mut s = provision::layout::load_settings(l, &example)
        .unwrap()
        .settings;
    let (_, one) = s.factories.pop_first().unwrap();
    s.factories = factories
        .iter()
        .map(|name| {
            let mut f = one.clone();
            f.name = (*name).to_owned();
            (f.name.clone(), f)
        })
        .collect();
    s.workshop = Some(super::town::a_workshop(factories));
    s
}

pub(super) const BRIDGE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
pub(super) const FENCE: &str = "/etc/industry-fence.nft";

pub(super) fn workshop() -> Target {
    Target::Service(Service::Workshop)
}

pub(super) fn ended(status: i32, printed: String) -> Ran {
    Ran {
        ended: Ended::Exit(status),
        stdout: printed.into_bytes(),
        said: String::new(),
    }
}

impl Host {
    /// Two factories over HTTPS, whose keys are in the container, one over MCP,
    /// the units and the port in the fence.
    pub(super) fn new(l: &Layout) -> Host {
        first(l, &["acme", "beta", "gamma"]);
        to_https(l, "acme", 1);
        to_https(l, "beta", 2);
        let keys = [
            "acme.watch.00010001",
            "acme.session.00010003",
            "beta.watch.00020001",
        ];
        let keys: BTreeSet<String> = keys.map(str::to_owned).into();
        let keys = Arc::new(Mutex::new(keys));
        let machines = FakeMachines::new();
        for (name, last) in [("acme", 21), ("beta", 22), ("gamma", 23)] {
            machine(&machines, name, pin_at(last));
        }
        machines.machine(&workshop(), Presence::Running);
        let to = [80, 8483].map(|port| (BRIDGE, port).into()).to_vec();
        let rules = crate::fence::rules(&[crate::fence::Fenced {
            user: "mill-1".to_owned(),
            uid: 901,
            to,
        }]);
        machines.file(&workshop(), &path(FENCE), rules.as_bytes());
        let held = Arc::clone(&keys);
        let mills = ["acme", "beta", "gamma", "epsilon"];
        let mills = mills.map(|f| crate::workshop::Mill::of(f).user());
        let mills = mills.map(|user| format!("{user}:x:2\n")).concat();
        machines.guest(move |_, run, _, files| {
            let words: Vec<&str> = run.cmd.args().iter().map(String::as_str).collect();
            match words.as_slice() {
                ["passwd"] => Some(ended(0, format!("root:x:0\nmillwright:x:1\n{mills}"))),
                ["read-keys", "factories", ..] => {
                    let held = held.lock().unwrap();
                    let shared = held.iter().filter(|f| !f.contains(".session."));
                    let of = shared.filter_map(|f| f.split_once('.'));
                    let of: BTreeSet<String> = of.map(|(name, _)| format!("{name}\n")).collect();
                    Some(ended(0, of.into_iter().collect()))
                }
                ["read-keys", "clear", _, folder, name] => {
                    // The session's folder is its own.
                    let own = |file: &str| file.contains(".session.") == folder.contains("mills");
                    let of = format!("{name}.");
                    held.lock()
                        .unwrap()
                        .retain(|f| !f.starts_with(&of) || !own(f));
                    Some(ended(0, String::new()))
                }
                // What is loaded is what the file said at the last load.
                ["list", "table", ..] => files
                    .get(&path("/loaded"))
                    .map(|loaded| ended(0, String::from_utf8(loaded.clone()).unwrap())),
                ["restart", unit] if unit.contains("fence") => {
                    let rules = files.get(&path(FENCE)).cloned().unwrap_or_default();
                    files.insert(path("/loaded"), rules);
                    Some(ended(0, String::new()))
                }
                _ => None,
            }
        });
        machines.file(&workshop(), &path("/loaded"), rules.as_bytes());
        fs::create_dir_all(l.units()).unwrap();
        for unit in READ_PASS.into_iter().chain([READ_FORWARD]) {
            fs::write(l.units().join(unit), "[Unit]\n").unwrap();
        }
        let host = Host {
            machines,
            keys,
            ran: RefCell::default(),
            done: RefCell::default(),
            ends: Cell::new(usize::MAX),
            before: Box::new(|| ()),
            s: settings_of(l, &["acme", "beta", "gamma"]),
        };
        write_list(l, &host.machines, But::None, now()).unwrap();
        host
    }

    /// Factories that were never read over HTTPS, and a workshop that is `presence`.
    fn of_mcp(l: &Layout, factories: &[&str], presence: Presence) -> Host {
        first(l, factories);
        let host = Host {
            machines: FakeMachines::new(),
            keys: Arc::default(),
            ran: RefCell::default(),
            done: RefCell::default(),
            ends: Cell::new(usize::MAX),
            before: Box::new(|| ()),
            s: settings_of(l, factories),
        };
        host.machines.machine(&workshop(), presence);
        host
    }

    fn step(&self, line: String) -> io::Result<Output> {
        (self.before)();
        self.ran.borrow_mut().push(line.clone());
        let status = match self.ran.borrow().len() >= self.ends.get() {
            true => 1,
            false => 0,
        };
        if status == 0 {
            self.done.borrow_mut().push(line);
        }
        Ok(Output {
            status: Some(status),
            stdout: Vec::new(),
            stderr: String::new(),
            stderr_bytes: 0,
        })
    }

    pub(super) fn fence(&self) -> (String, String) {
        let files = self.machines.files(&workshop());
        let text = |at: &str| String::from_utf8(files[&path(at)].clone()).unwrap();
        (text(FENCE), text("/loaded"))
    }
}

pub(super) fn path(at: &str) -> GuestPath {
    GuestPath::new(at).unwrap()
}

impl Runner for Host {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.step(format!("{program} {}", args.join(" ")))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.step(format!("{program} {}", args.join(" ")))
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.machines
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.machines
    }
}

/// The factories: what `tehas api` says, and each command they ran.
pub(super) struct Factories {
    features: Option<&'static str>,
    pub(super) ran: Mutex<Vec<String>>,
    /// Called before each command.
    pub(super) before: Box<dyn Fn() + Send + Sync>,
}

impl Factories {
    pub(super) fn with(features: Option<&'static str>) -> Factories {
        Factories {
            features,
            ran: Mutex::default(),
            before: Box::new(|| ()),
        }
    }
}

impl Backend for Factories {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        (self.before)();
        let line = args.join(" ");
        self.ran.lock().unwrap().push(format!("{factory}: {line}"));
        let Some(features) = self.features else {
            return Err(io::Error::other("no answer"));
        };
        let name = format!("industry-{}-watch", mark().as_str());
        let printed = match (args[0].as_str(), args.get(1).map(String::as_str)) {
            ("read-key", Some("list")) => format!(
                r#"{{"api":1,"keys":[{{"state":"good","id":"0a0a0a0a","name":"{name}"}},
                    {{"state":"good","id":"0b0b0b0b","name":"another-reader"}}]}}"#
            ),
            ("read-key", Some("remove")) => {
                format!(r#"{{"api":1,"removed":[{{"id":"{}"}}]}}"#, args[2])
            }
            _ => format!(
                r#"{{"api":1,"tehas":"v2.3.1","repo":"example/one","features":["status","limit"{features}]}}"#
            ),
        };
        Ok(Output {
            status: Some(0),
            stdout: printed.into_bytes(),
            stderr: String::new(),
            stderr_bytes: 0,
        })
    }
}

/// The tests' own mark: the machine that runs them may have no id.
pub(super) fn mark() -> Mark {
    Mark::of(&"0".repeat(32)).expect("an id")
}

pub(super) async fn left(
    host: &Host,
    l: &Layout,
    f: &impl Backend,
) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let mut say = |line: &str| said.push(line.to_owned());
    let (m, own) = (&host.machines, mark());
    let done = leave(host, m, l, &host.s, f, Some(&own), &mut say).await;
    (done, said)
}

/// Nothing of the interface is left, and each factory is read by MCP.
pub(super) fn is_out(host: &Host, l: &Layout, when: &str) {
    for name in ["acme", "beta", "gamma"] {
        assert_eq!(road(l, name), Ok(Road::Mcp), "{when}: {name}");
    }
    assert!(host.keys.lock().unwrap().is_empty(), "{when}");
    assert!(!l.read_factories().exists(), "{when}");
    for unit in READ_PASS.into_iter().chain([READ_FORWARD]) {
        assert!(!l.units().join(unit).exists(), "{when}: {unit}");
        let off = format!("systemctl disable --now {unit}");
        assert!(host.done.borrow().contains(&off), "{when}: {unit} is on");
    }
    let (file, loaded) = host.fence();
    for rules in [file, loaded] {
        assert!(
            !rules.contains("8483") && rules.contains("dport 80 "),
            "{when}"
        );
    }
}

#[tokio::test]
async fn industry_goes_back_and_takes_the_interface_out() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    assert_eq!(over_https(&l), ["acme", "beta"]);
    let factories = Factories::with(Some(r#","read-interface""#));
    let (done, said) = left(&host, &l, &factories).await;
    assert_eq!(done, Ok(()), "{said:?}");
    is_out(&host, &l, "whole");
    // Its own keys go at each factory, and nobody else's.
    let ran = factories.ran.lock().unwrap().clone();
    assert!(ran.contains(&"acme: read-key remove 0a0a0a0a --json".to_owned()));
    assert!(!ran.iter().any(|line| line.contains("0b0b0b0b")));
    assert!(!ran.iter().any(|line| line.starts_with("gamma")), "{ran:?}");
    // The names stay known, so no factory is taken for a new one.
    assert_eq!(
        fs::read_to_string(l.read_known()).unwrap(),
        "acme\nbeta\ngamma\n"
    );
    // Once more does no harm, and stops nothing.
    let steps = host.ran.borrow().len();
    assert_eq!(left(&host, &l, &factories).await.0, Ok(()));
    assert_eq!(host.ran.borrow().len(), steps);
}

/// While the way back is at work a pull of the settings writes the units of the pass
/// again, and starts it for a factory that still says HTTPS.
#[tokio::test]
async fn a_pass_that_a_pull_brings_back_goes_too() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let (mut pulls, units) = (Factories::with(Some("")), l.units());
    pulls.before = Box::new(move || {
        for unit in READ_PASS {
            fs::write(units.join(unit), "[Unit]\n").unwrap();
        }
    });
    assert_eq!(left(&host, &l, &pulls).await.0, Ok(()));
    is_out(&host, &l, "a pull in between");
    let off = format!("systemctl disable --now {}", READ_PASS[0]);
    let offs = host.done.borrow().iter().filter(|l| **l == off).count();
    assert_eq!(offs, 2);
}

/// The host's commands fail from any one on: the reads go by MCP all the same,
/// and the next run ends it.
#[tokio::test]
async fn a_way_back_that_was_cut_off_is_ended_by_the_next() {
    let factories = Factories::with(Some(""));
    let mut cuts = 0;
    for at in 1.. {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        host.ends.set(at);
        let (done, _) = left(&host, &l, &factories).await;
        if done.is_ok() {
            break;
        }
        cuts += 1;
        host.ends.set(usize::MAX);
        assert_eq!(left(&host, &l, &factories).await.0, Ok(()), "cut at {at}");
        is_out(&host, &l, &format!("cut at {at}"));
    }
    assert!(cuts >= 6, "{cuts}");
}

/// The fence's file was written and not loaded.
#[tokio::test]
async fn a_port_that_is_loaded_still_is_closed_by_the_next_run() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let shut = host
        .fence()
        .0
        .replace("tcp dport 8483 accept", "tcp dport 81 accept");
    host.machines
        .file(&workshop(), &path(FENCE), shut.as_bytes());
    let (done, said) = left(&host, &l, &Factories::with(Some(""))).await;
    assert_eq!(done, Ok(()), "{said:?}");
    assert!(!host.fence().1.contains("8483"));
}

/// One factory does not answer and one has a damaged record; neither holds the
/// other up, nor the way back. A workshop that does not run is said.
#[tokio::test]
async fn what_does_not_answer_holds_no_way_back_up() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    fs::write(l.read_records().join("beta/record.json"), "{").unwrap();
    let (done, said) = left(&host, &l, &Factories::with(None)).await;
    assert_eq!(done, Ok(()));
    assert_eq!(road(&l, "acme"), Ok(Road::Mcp));
    assert_eq!(
        fs::read(l.read_records().join("beta/record.json")).unwrap(),
        b"{"
    );
    assert!(host.keys.lock().unwrap().is_empty());
    for part in [
        "factory acme: its keys",
        "factory beta: the record",
        "tehas read-key remove",
    ] {
        assert!(
            said.iter().any(|line| line.contains(part)),
            "{part}: {said:?}"
        );
    }

    let (_dir, l) = self::host();
    let host = Host::new(&l);
    host.machines.machine(&workshop(), Presence::Stopped);
    let (done, said) = left(&host, &l, &Factories::with(Some(""))).await;
    assert_eq!(done, Ok(()));
    assert!(
        said.iter().any(|line| line.contains("does not run")),
        "{said:?}"
    );
}

/// What `workshop create` does for the reads: the container is held to its
/// address and shown the records, and the forwarder's unit is written. Nothing
/// starts before a factory is in the list.
#[tokio::test]
async fn a_create_makes_the_way_in_and_starts_nothing() {
    let way_in = |host: &Host, l: &Layout| {
        let mut said = Vec::new();
        let mut say = |line: &str| said.push(line.to_owned());
        crate::read::way_in(host, l, ["acme", "beta"], BRIDGE, &mut say).unwrap();
        (said, std::mem::take(&mut *host.ran.borrow_mut()))
    };
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    left(&host, &l, &Factories::with(Some(""))).await.0.unwrap();
    host.ran.borrow_mut().clear();
    machine(&host.machines, "workshop", pin_at(9));
    let (_, ran) = way_in(&host, &l);
    assert_eq!(ran, Vec::<String>::new());
    let unit = fs::read_to_string(l.units().join(READ_FORWARD)).unwrap();
    let words = "--listen 192.0.2.1:8483 --workshop 192.0.2.9 ";
    assert!(unit.contains(words), "{unit}");
    let (from, to) = host.machines.shown(&workshop()).unwrap().unwrap();
    assert_eq!(from.as_path(), l.read_records());
    assert_eq!(to.as_str(), crate::read::SHOWN);
    assert_eq!(way_in(&host, &l).1, Vec::<String>::new());

    // With a factory in the list it runs, by this program from now on.
    to_https(&l, "acme", 1);
    write_list(&l, &host.machines, But::None, now()).unwrap();
    let again = [
        "systemctl daemon-reload",
        "systemctl try-restart industry-read-forward.service",
    ];
    assert_eq!(way_in(&host, &l).1, again);

    // An address that cannot be held stops nothing else.
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    fs::remove_file(l.units().join(READ_FORWARD)).unwrap();
    machine(&host.machines, "workshop", None);
    let (said, ran) = way_in(&host, &l);
    assert!(
        said.iter()
            .any(|line| line.contains("not held to one address")),
        "{said:?}"
    );
    assert_eq!(ran, Vec::<String>::new());
    assert!(!l.units().join(READ_FORWARD).exists());
    assert!(host.machines.shown(&workshop()).unwrap().is_some());
}

/// A factory is led to MCP by its own word alone. Until it says so its line is
/// away and its record stays, so its reads stop.
#[tokio::test]
async fn a_factory_is_led_back_only_when_it_says_that_it_moved() {
    for (features, https, listed) in [
        (Some(""), false, false),
        (Some(r#","read-interface""#), true, true),
        (None, true, false),
    ] {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        write_list(&l, &host.machines, But::Without("acme"), now()).unwrap();
        let factories = Factories::with(features);
        let said = moved_back(&l, &host.machines, None, &factories, "acme").await;
        assert!(!said.unwrap().is_empty());
        assert_eq!(is_https(&l, "acme"), https, "{features:?}");
        assert_eq!(list(&l).contains("acme.incus"), listed, "{features:?}");
        assert!(list(&l).contains("beta.incus") && is_https(&l, "beta"));
        let keys = host.keys.lock().unwrap().clone();
        assert_eq!(keys.iter().any(|f| f.starts_with("acme")), https);
        assert!(keys.iter().any(|f| f.starts_with("beta")));
    }
}

#[tokio::test]
async fn a_destroyed_factory_leaves_nothing_and_its_name_is_free() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let said = gone(&l, &host.machines, None, "acme").await.unwrap();
    assert_eq!(said, Vec::<String>::new());
    assert_eq!(road(&l, "acme"), Err(RecordError::Missing));
    assert!(!list(&l).contains("acme") && list(&l).contains("beta"));
    assert!(
        !host
            .keys
            .lock()
            .unwrap()
            .iter()
            .any(|f| f.starts_with("acme"))
    );
    assert_eq!(
        gone(&l, &host.machines, None, "acme").await.unwrap().len(),
        0
    );
    // Another of that name is a new one.
    assert_eq!(first(&l, &["acme"]), Vec::<String>::new());
    assert_eq!(road(&l, "acme"), Ok(Road::Mcp));

    // Ended before the name went: the same command does the rest.
    fs::remove_file(l.read_records().join("beta/record.json")).unwrap();
    gone(&l, &host.machines, None, "beta").await.unwrap();
    assert_eq!(fs::read_to_string(l.read_known()).unwrap(), "acme\ngamma\n");
}

fn of<'a>(said: &'a [String], part: &str) -> Vec<&'a String> {
    said.iter().filter(|line| line.contains(part)).collect()
}

fn keys_of(host: &Host, name: &str) -> Vec<String> {
    let held = host.keys.lock().unwrap();
    held.iter()
        .filter(|f| f.starts_with(name))
        .cloned()
        .collect()
}

/// A key file is there though the record says MCP: a first step was cut off, or
/// the container was down at the way back. A destroy goes by the files too.
#[tokio::test]
async fn a_destroy_takes_the_key_files_whatever_the_record_says() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    host.keys
        .lock()
        .unwrap()
        .insert("gamma.watch.00030001".to_owned());
    let said = gone(&l, &host.machines, None, "gamma").await.unwrap();
    assert_eq!((keys_of(&host, "gamma"), said), (vec![], vec![]));

    // One that is not there has no file. One that is stopped may have some.
    {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        host.machines.machine(&workshop(), Presence::Missing);
        let (done, said) = left(&host, &l, &Factories::with(Some(""))).await;
        assert_eq!(done, Ok(()));
        let may = of(&said, "may be left in the workshop's container");
        assert_eq!(may.len(), 0, "{said:#?}");
    }
    host.machines.machine(&workshop(), Presence::Stopped);
    let (done, said) = left(&host, &l, &Factories::with(Some(""))).await;
    assert_eq!(done, Ok(()));
    let may = of(&said, "may be left in the workshop's container");
    assert!(
        may.len() == 1 && may[0].starts_with("acme, beta: "),
        "{said:#?}"
    );
    host.machines.machine(&workshop(), Presence::Running);
    let said = gone(&l, &host.machines, None, "acme").await.unwrap();
    assert_eq!((keys_of(&host, "acme"), said), (vec![], vec![]));
    assert!(!keys_of(&host, "beta").is_empty());
}

/// The names were lost, or the folder of the records was. What is left goes all
/// the same, and the lost names are not begun anew: with a record of HTTPS there
/// that would hide the loss.
#[tokio::test]
async fn a_destroy_goes_by_each_trace_that_is_left() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    fs::remove_file(l.read_known()).unwrap();
    gone(&l, &host.machines, None, "acme").await.unwrap();
    assert_eq!(keys_of(&host, "acme"), Vec::<String>::new());
    assert_eq!(road(&l, "acme"), Err(RecordError::Missing));
    assert!(!list(&l).contains("acme") && list(&l).contains("beta"));
    assert!(!l.read_known().exists());

    let (_dir, l) = self::host();
    let host = Host::new(&l);
    fs::remove_dir_all(l.read_records()).unwrap();
    gone(&l, &host.machines, None, "acme").await.unwrap();
    assert_eq!(keys_of(&host, "acme"), Vec::<String>::new());
    // The line of beta stays: it tells that factories were read over HTTPS.
    let of_beta = "beta.incus 192.0.2.22:8083\n";
    assert!(list(&l) == of_beta && !l.read_records().exists());
    assert_eq!(fs::read_to_string(l.read_known()).unwrap(), "beta\ngamma\n");

    // Both are lost. No other factory is taken for a new one after it.
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    fs::remove_dir_all(l.read_records()).unwrap();
    fs::remove_file(l.read_known()).unwrap();
    gone(&l, &host.machines, None, "acme").await.unwrap();
    assert_eq!(keys_of(&host, "acme"), Vec::<String>::new());
    assert!(!keys_of(&host, "beta").is_empty());
    assert_eq!(list(&l), of_beta);
    assert_eq!(first(&l, &["beta"]).len(), 1);
    assert_eq!(road(&l, "beta"), Err(RecordError::Missing));

    // A host that never had any of it is not touched.
    let (_dir, l) = self::host();
    let host = FakeMachines::new();
    assert_eq!(gone(&l, &host, None, "acme").await, Ok(Vec::new()));
    assert_eq!(host.calls(), []);
}

/// The folder of a destroyed factory goes whole, with the lock in it.
#[tokio::test]
async fn a_destroy_leaves_no_folder() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    fs::write(l.read_records().join("acme/.record.json.tmp.1.1"), "").unwrap();
    gone(&l, &host.machines, None, "acme").await.unwrap();
    assert!(!l.read_records().join("acme").exists());
    assert!(l.read_records().join("beta").exists());
}

/// Others can write in the folder of one factory: the same command would end so each
/// time, and hold the whole way back up. The step that is said ends well.
#[tokio::test]
async fn a_folder_that_is_open_holds_a_way_back_up_until_the_step_is_taken() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let folder = l.read_records().join("beta");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).unwrap();
    let f = Factories::with(Some(""));
    let why = left(&host, &l, &f).await.0.unwrap_err();
    let (_, step) = why.split_once("Next: ").expect(&why);
    assert!(step.starts_with("make ") && step.contains(folder.to_str().unwrap()));
    assert!(step.ends_with("then the same command again"), "{why}");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(left(&host, &l, &f).await.0, Ok(()));
    is_out(&host, &l, "the folder is closed again");
}

/// A record that was lost: the name is known, and there are keys still.
#[tokio::test]
async fn a_way_back_says_a_lost_record_and_takes_its_keys() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    fs::remove_file(l.read_records().join("acme/record.json")).unwrap();
    // delta is named by nothing but its file, epsilon by the names alone, and
    // the sound record of gamma says MCP.
    first(&l, &["epsilon"]);
    fs::remove_file(l.read_records().join("epsilon/record.json")).unwrap();
    host.keys.lock().unwrap().extend(
        [
            "delta.watch.00040001",
            "epsilon.session.00050003",
            "gamma.watch.00030001",
        ]
        .map(str::to_owned),
    );
    let f = Factories::with(Some(r#","read-interface""#));
    let (done, said) = left(&host, &l, &f).await;
    assert_eq!(done, Ok(()));
    assert_eq!(of(&said, "factory acme: the record").len(), 1, "{said:#?}");
    assert!(host.keys.lock().unwrap().is_empty());
    let ran = f.ran.lock().unwrap().clone();
    for name in ["acme", "delta", "epsilon", "gamma"] {
        let asked = format!("{name}: read-key remove 0a0a0a0a --json");
        assert!(ran.contains(&asked), "{ran:?}");
    }
}

/// A host that does not know its mark leaves its keys at the factories.
#[tokio::test]
async fn a_way_back_without_a_mark_says_that_keys_stay() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let mut said = Vec::new();
    let mut say = |line: &str| said.push(line.to_owned());
    let f = Factories::with(Some(""));
    let done = leave(&host, &host.machines, &l, &host.s, &f, None, &mut say).await;
    assert_eq!(done, Ok(()));
    let told = of(&said, "has no machine id");
    assert!(
        told.len() == 1 && told[0].starts_with("acme, beta: "),
        "{said:#?}"
    );
}

/// What stays on the host is told, once.
#[tokio::test]
async fn a_way_back_says_what_it_leaves() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let (_, said) = left(&host, &l, &Factories::with(Some(""))).await;
    let told = of(&said, "left on this host");
    assert_eq!(told.len(), 1, "{said:#?}");
    for path in [l.read_records(), l.read_known()] {
        assert!(told[0].contains(path.to_str().unwrap()), "{told:?}");
    }
}

/// The keys were not removed: each way in which that ends is told, with what ends them
/// there, and the word stays, so that this and a later release ask again. A read server
/// that goes on is said once.
#[tokio::test]
async fn a_way_back_that_removed_no_key_keeps_their_names() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let (done, said) = left(&host, &l, &Factories::with(None)).await;
    assert_eq!(done, Ok(()));
    for name in ["acme", "beta"] {
        assert!(Record::has_first_step(&l.read_records(), name), "{name}");
    }
    let goes_on = of(&said, "goes on. To stop it");
    assert_eq!(goes_on.len(), 1, "{said:#?}");
    assert!(
        goes_on[0].ends_with("disable --now tehas-read.service"),
        "{goes_on:?}"
    );
    // Asked again, and they are gone.
    let f = Factories::with(Some(r#","read-interface""#));
    let (done, said) = left(&host, &l, &f).await;
    assert_eq!(done, Ok(()));
    assert_eq!(of(&said, "goes on. To stop it").len(), 0, "{said:#?}");
    // They were there all the time, so none is still to come.
    assert_eq!(of(&said, "may land").len(), 0, "{said:#?}");
    for name in ["acme", "beta"] {
        let asked = format!("{name}: read-key remove 0a0a0a0a --json");
        assert!(f.ran.lock().unwrap().contains(&asked), "{name}");
        // None is left for a later release to look for.
        assert!(!Record::has_first_step(&l.read_records(), name), "{name}");
    }
}

/// The word of keys that stay cannot be written, as others can write in the folder of a
/// factory that has no record there: that is said, and the way back goes on.
#[tokio::test]
async fn a_word_that_the_way_back_cannot_write_is_said() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    first(&l, &["epsilon"]);
    let own = l.read_records().join("epsilon");
    fs::remove_file(own.join("record.json")).unwrap();
    fs::set_permissions(&own, fs::Permissions::from_mode(0o777)).unwrap();
    let (done, said) = left(&host, &l, &Factories::with(None)).await;
    assert_eq!(done, Ok(()));
    let told = of(&said, "does not know that keys may be left there");
    assert!(
        told.len() == 1 && told[0].starts_with("factory epsilon: "),
        "{said:#?}"
    );
}

/// A closed store stays closed whatever key is removed by its id: only the removal of all
/// opens it.
#[tokio::test]
async fn a_way_back_at_a_closed_store_names_the_removal_that_works() {
    struct Closed;
    impl Backend for Closed {
        async fn run(&self, _: &str, _: &[String]) -> io::Result<Output> {
            let closed = r#"{"api":1,"keys":[],"closed":{"word":"log-lost","step":"x"}}"#;
            Ok(Output {
                status: Some(0),
                stdout: closed.into(),
                ..Output::default()
            })
        }
    }
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let mut said = Vec::new();
    let mut say = |line: &str| said.push(line.to_owned());
    let own = mark();
    let done = leave(
        &host,
        &host.machines,
        &l,
        &host.s,
        &Closed,
        Some(&own),
        &mut say,
    )
    .await;
    assert_eq!(done, Ok(()));
    for line in of(&said, "its keys to the read port may be left") {
        assert!(
            line.contains("tehas read-key remove --all, and run it again until"),
            "{line}"
        );
        assert!(!line.contains("remove ID"), "{line}");
        assert!(
            line.contains("another host's too") && line.contains("make room"),
            "{line}"
        );
    }
    assert_eq!(of(&said, "remove --all").len(), 2, "{said:#?}");
}

/// Factories that were never read over HTTPS cause no alarm, and are asked
/// nothing.
#[tokio::test]
async fn a_way_back_where_nothing_went_over_https_raises_no_alarm() {
    let factories = Factories::with(Some(""));
    for presence in [Presence::Missing, Presence::Stopped] {
        let (_dir, l) = self::host();
        let host = Host::of_mcp(&l, &["acme", "beta"], presence);
        let (done, said) = left(&host, &l, &factories).await;
        assert_eq!(done, Ok(()));
        assert_eq!(of(&said, "may be left").len(), 0, "{said:#?}");
        // One line for both, and only where there is a place to look into.
        let unsaid = of(&said, "does not say whose keys it has").len();
        assert_eq!(unsaid, usize::from(presence == Presence::Stopped));
    }
    assert_eq!(*factories.ran.lock().unwrap(), Vec::<String>::new());
}

/// The container runs and says of no fence that it is loaded, or it is not
/// loaded again. Nothing listens at the port by then.
#[tokio::test]
async fn a_fence_that_does_not_answer_holds_no_way_back_up() {
    for broken in ["list", "restart"] {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        host.machines.guest(move |_, run, _, _| {
            let first = run.cmd.args().first().map(String::as_str);
            (first == Some(broken)).then(|| ended(1, String::new()))
        });
        let (done, said) = left(&host, &l, &Factories::with(Some(""))).await;
        assert_eq!(done, Ok(()), "{broken}");
        let told = of(&said, "port 8483 may be open");
        assert!(
            told.len() == 1 && told[0].contains("sudo industry workshop create"),
            "{said:#?}"
        );
        assert!(!host.fence().0.contains("8483"), "{broken}");
    }
}

/// Those led back by a run before this one are named too, until a person says yes
/// to HTTPS again.
#[tokio::test]
async fn who_was_led_back_is_known_after_a_second_run() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    assert_eq!(led_back(&l), Vec::<String>::new());
    // It fails before any record is touched, and nobody was led back.
    host.ends.set(1);
    left(&host, &l, &Factories::with(Some("")))
        .await
        .0
        .unwrap_err();
    assert_eq!((led_back(&l).len(), over_https(&l).len()), (0, 2));
    host.ends.set(usize::MAX);
    for _ in 0..2 {
        assert_eq!(left(&host, &l, &Factories::with(Some(""))).await.0, Ok(()));
        assert_eq!(led_back(&l), ["acme", "beta"]);
    }
    to_https(&l, "acme", 1);
    let word = l.read_records().join("acme/led-back");
    assert!(!word.exists());
    // A run that was cut off between the word and the record led nobody back.
    fs::write(word, "").unwrap();
    assert_eq!(led_back(&l), ["beta"]);
}

/// The factory moved, and its record is damaged: it is not led to MCP by that,
/// and a person is told that its reads stay stopped.
#[tokio::test]
async fn a_moved_factory_with_a_damaged_record_is_told() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    fs::write(l.read_records().join("acme/record.json"), "{").unwrap();
    let said = moved_back(&l, &host.machines, None, &Factories::with(Some("")), "acme").await;
    let said = said.unwrap();
    assert_eq!(of(&said, "its reads stay stopped").len(), 1, "{said:#?}");
    assert!(matches!(road(&l, "acme"), Err(RecordError::Damaged(_))));
    assert_eq!(keys_of(&host, "acme"), Vec::<String>::new());
}

/// A destroy that was cut off before its last step leaves the name alone. A
/// factory made then would get no record and never be read.
#[test]
fn a_name_without_a_record_is_left_over() {
    let (_dir, l) = self::host();
    assert_eq!(is_left_over(&l, "acme"), Ok(false));
    first(&l, &["acme"]);
    assert_eq!(is_left_over(&l, "acme"), Ok(false));
    fs::remove_file(l.read_records().join("acme/record.json")).unwrap();
    assert_eq!(is_left_over(&l, "acme"), Ok(true));
    first(&l, &["beta"]);
    to_https(&l, "beta", 2);
    assert_eq!(is_left_over(&l, "beta"), Ok(true));
}

/// Its line was lost while its record says HTTPS: a create puts it back.
#[test]
fn a_create_puts_the_list_right() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    write_list(&l, &host.machines, But::Without("acme"), now()).unwrap();
    machine(&host.machines, "workshop", pin_at(9));
    crate::read::way_in(&host, &l, ["acme", "beta"], BRIDGE, &mut |_| ()).unwrap();
    assert!(list(&l).contains("acme.incus") && list(&l).contains("beta.incus"));
}

/// What a session is shown stays the same while records are replaced in it.
#[test]
fn a_session_is_shown_a_folder_and_not_a_file() {
    let shown = crate::read::record_shown("acme");
    let (_dir, l) = self::host();
    first(&l, &["acme"]);
    let own = Path::new(&shown)
        .strip_prefix(crate::read::SHOWN)
        .unwrap()
        .to_owned();
    let own = l.read_records().join(own);
    let before = fs::File::open(&own).unwrap();
    to_https(&l, "acme", 1);
    // The record was replaced, and the folder is the one it was.
    use std::os::unix::fs::MetadataExt;
    let same = |at: &Path| fs::metadata(at).unwrap().ino() == before.metadata().unwrap().ino();
    assert!(own.is_dir() && same(&own));
    assert_eq!(mode(&own), 0o755);
}

/// The command that a person is told to run, run here: it takes the key files of
/// the factories that it is for, those that a cut step staged too, and nothing
/// else. It names the project of the machines.
#[test]
fn the_command_for_the_files_takes_what_is_left_and_no_more() {
    let (acme, beta) = (("acme".to_owned(), true), ("beta".to_owned(), true));
    let keys = [
        "acme.watch.00010001",
        ".new-acme.watch.00010002",
        "beta.console.00020001",
        ".new-beta.console.00020002",
        "acme-web.watch.00030001",
        ".new-acme-web.watch.00030002",
    ];
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    // Each step fails: a command for each folder of a factory. Nobody could
    // look: one for all.
    host.machines.guest(|_, run, _, _| {
        let first = run.cmd.args().first().map(String::as_str);
        (first == Some("read-keys")).then(|| ended(74, String::new()))
    });
    let told = |of: &[(String, bool)]| {
        let said = files_out(&host.machines, Some("made-up"), of, Instant::now);
        let named = |line: &String| line.contains(" --project made-up exec workshop -- ");
        assert!(said.iter().all(named), "{said:#?}");
        said
    };
    let single = told(std::slice::from_ref(&acme));
    assert_eq!(single.len(), 2, "{single:#?}");
    host.machines.machine(&workshop(), Presence::Stopped);
    let both = told(&[acme, beta]);
    assert_eq!(both.len(), 1, "{both:#?}");

    let mill = crate::workshop::Mill::of("acme").read_keys();
    let shared = crate::read::keys_folder();
    let of_both = [shared.as_str(), mill.as_str()];
    for (line, folders, left) in [
        (&single[0], &of_both[..1], 4),
        (&single[1], &of_both[1..], 4),
        (&both[0], &of_both[..], 2),
    ] {
        let dir = TestDir::new("industry-read-by-hand");
        let here = |folder: &str| dir.join(folder.trim_start_matches('/'));
        for folder in of_both {
            fs::create_dir_all(here(folder)).unwrap();
            for name in keys {
                fs::write(here(folder).join(name), "").unwrap();
            }
        }
        // What stands in the container is in a folder of the test's own here.
        let from = line.find("find /").unwrap();
        let to = line.find("-delete").unwrap() + "-delete".len();
        let root = format!(" {}/var/lib/", dir.display());
        let command = line[from..to].replace(" /var/lib/", &root);
        let mut sh = std::process::Command::new("sh");
        assert!(sh.args(["-c", &command]).status().unwrap().success());
        for folder in folders {
            let names = fs::read_dir(here(folder)).unwrap();
            let names = names.map(|e| e.unwrap().file_name().into_string().unwrap());
            let names: BTreeSet<String> = names.collect();
            assert_eq!(names.len(), left, "{command}: {names:?}");
            assert!(names.contains(keys[4]) && names.contains(keys[5]));
            assert!(!names.contains(keys[0]) && !names.contains(keys[1]));
        }
    }
}

/// Another command has the record for longer than it is waited for, at the end of
/// a move: it is said whose reads stand still, and what ends that.
#[tokio::test(start_paused = true)]
async fn a_record_that_is_held_at_the_end_of_a_move_is_told_with_the_next_step() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let held = Writing::take_now(&l.read_records(), "acme").unwrap();
    let factories = Factories::with(Some(""));
    let back = || moved_back(&l, &host.machines, None, &factories, "acme");
    let why = back().await.unwrap_err();
    for part in [
        "acme has moved",
        "stand still",
        "Run the same command again",
    ] {
        assert!(why.contains(part), "{part}: {why}");
    }
    drop(held);
    back().await.unwrap();
    assert_eq!(road(&l, "acme"), Ok(Road::Mcp));
}

/// The folder of the records is lost at the end of a move, or another user's: the same
/// command would end so each time. It is said what is wrong and what mends it, and no
/// key file of the factory stays unsaid.
#[tokio::test]
async fn a_move_whose_record_cannot_be_held_says_what_mends_it() {
    for (is_lost, mends) in [
        (true, "Next: sudo industry read first acme"),
        (false, "Next: make "),
    ] {
        for is_down in [false, true] {
            let (_dir, l) = self::host();
            let host = Host::new(&l);
            match is_lost {
                true => fs::remove_dir_all(l.read_records()).unwrap(),
                false => {
                    let open = fs::Permissions::from_mode(0o777);
                    fs::set_permissions(l.read_records(), open).unwrap();
                }
            }
            if is_down {
                host.machines.machine(&workshop(), Presence::Stopped);
            }
            let moved = Factories::with(Some(""));
            let why = moved_back(&l, &host.machines, None, &moved, "acme")
                .await
                .unwrap_err();
            assert!(why.contains(mends), "{why}");
            assert!(!why.contains("which leads them to MCP"), "{why}");
            let keys = host.keys.lock().unwrap().clone();
            let has_files = keys.iter().any(|f| f.starts_with("acme."));
            assert_eq!(has_files, is_down);
            assert_eq!(why.contains("files with the keys"), is_down, "{why}");
            assert!(keys.iter().any(|f| f.starts_with("beta.")));
        }
    }
}

/// Without a machine id this host cannot tell its keys from another's. Each line that
/// has a person remove some says so: that on factories which were never read over HTTPS
/// too, also where it is the only one.
#[tokio::test]
async fn each_word_on_keys_without_a_mark_warns_of_a_second_host() {
    let silent = Presence::Stopped;
    for (is_any_over_https, never) in [(true, "gamma: "), (false, "acme, beta, gamma: ")] {
        let (_dir, l) = self::host();
        let host = match is_any_over_https {
            true => Host::new(&l),
            false => Host::of_mcp(&l, &["acme", "beta", "gamma"], silent),
        };
        host.machines.machine(&workshop(), silent);
        let (f, mut said) = (Factories::with(Some("")), Vec::new());
        let mut say = |line: &str| said.push(line.to_owned());
        let done = leave(&host, &host.machines, &l, &host.s, &f, None, &mut say).await;
        assert_eq!(done, Ok(()));
        let removes = of(&said, "read-key remove");
        assert_eq!(
            removes.len(),
            1 + usize::from(is_any_over_https),
            "{said:?}"
        );
        assert!(removes.iter().any(|l| l.starts_with(never)), "{said:?}");
        for line in removes {
            assert!(line.contains("second industry host"), "unwarned: {line}");
        }
    }
}

/// A first step to HTTPS was cut off once gamma had a key: its record says MCP,
/// and the word beside it that a step began. The factory is asked for its keys
/// though the container does not say that it has one of gamma's.
#[tokio::test]
async fn a_key_of_a_cut_first_step_is_removed_at_the_factory() {
    for is_down in [false, true] {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        fs::write(l.read_records().join("gamma/first-step"), "").unwrap();
        match is_down {
            true => {
                host.machines.machine(&workshop(), Presence::Stopped);
            }
            false => {
                host.machines.guest(|_, run, _, _| {
                    let step = run.cmd.args().get(1).map(String::as_str);
                    (step == Some("factories")).then(|| ended(74, String::new()))
                });
            }
        }
        let f = Factories::with(Some(r#","read-interface""#));
        let (done, said) = left(&host, &l, &f).await;
        assert_eq!(done, Ok(()));
        let ran = f.ran.lock().unwrap().clone();
        let removed = "gamma: read-key remove 0a0a0a0a --json".to_owned();
        assert!(ran.contains(&removed), "{is_down}: {ran:?}");
        let files = of(&said, "may be left in the workshop's container");
        assert_eq!(files.iter().any(|line| line.contains("gamma")), is_down);
    }
}

/// The names, the records and the list are all lost, and the container does not run.
/// The factories of the settings are asked for keys and named with their files, and it
/// is said how a person finds the keys that nothing names any more.
#[tokio::test]
async fn a_way_back_with_all_lost_says_what_may_be_left() {
    for (factories, is_damaged) in [
        (&["acme", "beta"][..], false),
        (&[][..], false),
        (&["acme", "beta"][..], true),
    ] {
        let (_dir, l) = self::host();
        let mut host = Host::new(&l);
        host.s = settings_of(&l, factories);
        host.machines.machine(&workshop(), Presence::Stopped);
        fs::remove_dir_all(l.read_records()).unwrap();
        fs::remove_file(l.read_factories()).unwrap();
        match is_damaged {
            true => fs::write(l.read_known(), "acme\nbe").unwrap(),
            false => fs::remove_file(l.read_known()).unwrap(),
        }
        let f = Factories::with(Some(r#","read-interface""#));
        let (done, said) = left(&host, &l, &f).await;
        assert_eq!(done, Ok(()), "{said:#?}");
        assert_eq!(of(&said, "it is damaged").len(), usize::from(is_damaged));

        let ran = f.ran.lock().unwrap().clone();
        for name in factories {
            let removed = format!("{name}: read-key remove 0a0a0a0a --json");
            assert!(ran.contains(&removed), "{name} was not asked: {ran:?}");
        }
        let files = of(&said, "files with the keys to their read ports may be left");
        assert_eq!(files.len(), usize::from(!factories.is_empty()), "{said:#?}");
        assert!(files.iter().all(|l| l.starts_with("acme, beta: ")));

        // gamma is in no settings: its keys are named by nothing.
        let lost = of(&said, "names of the factories that had a record were lost");
        assert_eq!(lost.len(), 1, "nothing is said of the others: {said:#?}");
        for part in ["tehas read-key remove", &mark().names()] {
            assert!(lost[0].contains(part), "{part}: {lost:?}");
        }
        assert_eq!(looked(lost[0]), ["acme.watch.1", "gamma.session.2"]);
    }

    // With the names there nothing is said of others.
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    host.machines.machine(&workshop(), Presence::Stopped);
    let (_, said) = left(&host, &l, &Factories::with(Some(""))).await;
    assert_eq!(of(&said, "that had a record were lost").len(), 0);
}

/// Runs the command of `line` by which a person looks for keys, over a made-up
/// container with two of them. Gives what it finds.
fn looked(line: &str) -> Vec<String> {
    let dir = TestDir::new("industry-read-look");
    let mill = crate::workshop::Mill::of("gamma").read_keys();
    for (folder, key) in [
        (crate::read::keys_folder(), "acme.watch.1"),
        (mill, "gamma.session.2"),
    ] {
        let folder = dir.join(folder.trim_start_matches('/'));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(key), "").unwrap();
    }
    let (_, command) = line.split_once(" sh -c '").expect(line);
    let (command, _) = command.split_once('\'').expect(line);
    let command = command.replace(" /var/lib/", &format!(" {}/var/lib/", dir.display()));
    let mut sh = std::process::Command::new("sh");
    let out = sh.args(["-c", &command]).output().unwrap();
    assert!(out.status.success(), "{command}");
    let found = String::from_utf8(out.stdout).unwrap();
    let names = found.lines().filter_map(|at| at.rsplit_once('/'));
    let mut names: Vec<String> = names.map(|(_, name)| name.to_owned()).collect();
    names.sort();
    names
}

/// A person's first step for gamma is at work when the way back comes to it, and ends
/// while its record is waited for: with keys left behind and the word that says so, or
/// with a record of HTTPS. Neither was there when the way back began. The factory is
/// asked for its keys, and its files are gone or named.
#[tokio::test(start_paused = true)]
async fn a_first_step_that_ends_while_the_way_back_waits_leaves_no_key_unsaid() {
    for is_cut in [true, false] {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        host.machines.machine(&workshop(), Presence::Stopped);
        let held = Writing::take_now(&l.read_records(), "gamma").unwrap();
        let f = Factories::with(Some(r#","read-interface""#));
        let step = async {
            // By now the way back has led the others and waits for this one.
            tokio::time::sleep(Duration::from_secs(5)).await;
            assert_eq!(road(&l, "beta"), Ok(Road::Mcp));
            assert!(!Record::may_have_keys(&l.read_records(), "gamma", now()));
            match is_cut {
                true => fs::write(l.read_records().join("gamma/first-step"), "").unwrap(),
                false => lead(&held, 3),
            }
            drop(held);
        };
        let ((done, said), ()) = tokio::join!(left(&host, &l, &f), step);
        assert_eq!(done, Ok(()), "{said:#?}");
        assert_eq!(road(&l, "gamma"), Ok(Road::Mcp));
        let ran = f.ran.lock().unwrap().clone();
        let removed = "gamma: read-key remove 0a0a0a0a --json".to_owned();
        assert!(ran.contains(&removed), "gamma was not asked: {ran:?}");
        let files = of(&said, "may be left in the workshop's container");
        assert!(
            files.len() == 1 && files[0].starts_with("acme, beta, gamma: "),
            "{said:#?}"
        );
    }
}

/// The way back stops the hourly pass, which may be making a key for acme just then:
/// the key can land after the factory was asked for all of them. That is said of acme
/// alone, and by one line, with how such a key is found.
#[tokio::test]
async fn a_key_that_may_land_after_the_way_back_is_told() {
    for (features, part) in [
        (
            Some(r#","read-interface""#),
            "may land some minutes after this",
        ),
        (None, "may be left there"),
    ] {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        fs::write(l.read_records().join("acme/first-step"), "").unwrap();
        let (done, said) = left(&host, &l, &Factories::with(features)).await;
        assert_eq!(done, Ok(()));
        let told = of(&said, "tehas read-key remove");
        let of_acme: Vec<_> = told
            .iter()
            .filter(|l| l.contains("factory acme: "))
            .collect();
        assert_eq!(of_acme.len(), 1, "{said:#?}");
        assert!(of_acme[0].contains(part) && of_acme[0].ends_with(&mark().names()));
        assert_eq!(
            told.len(),
            if features.is_some() { 1 } else { 2 },
            "{said:#?}"
        );
        // The next pass of a release with the interface asks once more by it.
        assert!(Record::has_first_step(&l.read_records(), "acme"));
    }

    // The word is older than any key of that step can be late.
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let word = l.read_records().join("acme/first-step");
    fs::write(&word, "").unwrap();
    let then = std::time::SystemTime::now() - Duration::from_secs(60 * 60);
    let word = fs::File::options().write(true).open(word).unwrap();
    word.set_modified(then).unwrap();
    let (_, said) = left(&host, &l, &Factories::with(Some(""))).await;
    assert_eq!(of(&said, "may land").len(), 0, "{said:#?}");
}

/// The look at the factories takes as long as a key may be late. One that could land as it
/// began can have landed behind it, so its word stays and it is told, though the word is old
/// by then. So is one of a step that a person begins meanwhile.
#[tokio::test]
async fn a_key_that_lands_behind_a_slow_look_keeps_its_word() {
    let hour_ago = || std::time::SystemTime::now() - Duration::from_secs(60 * 60);
    let written = |at: &std::path::Path, then: std::time::SystemTime| {
        let word = fs::File::create(at).unwrap();
        word.set_modified(then).unwrap();
    };
    for is_young_first in [true, false] {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        let word = l.read_records().join("acme/first-step");
        let young = std::time::SystemTime::now();
        let (first, then) = match is_young_first {
            true => (young, hour_ago()),
            false => (hour_ago(), young),
        };
        written(&word, first);
        let mut f = Factories::with(Some(r#","read-interface""#));
        f.before = Box::new({
            let word = word.clone();
            move || written(&word, then)
        });
        let (done, said) = left(&host, &l, &f).await;
        assert_eq!(done, Ok(()));
        assert!(word.exists(), "young first: {is_young_first}: {said:#?}");
        let told = of(&said, "may land some minutes after this");
        assert!(
            told.len() == 1 && told[0].starts_with("factory acme: "),
            "young first: {is_young_first}: {said:#?}"
        );
    }
}

/// Nothing on the host tells of a key of gamma's, and the container does not say
/// whose it has: that is said, with how a key at the factory is ended.
#[tokio::test]
async fn a_container_that_does_not_name_its_keys_is_told() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    host.machines.guest(|_, run, _, _| {
        let step = run.cmd.args().get(1).map(String::as_str);
        (step == Some("factories")).then(|| ended(74, String::new()))
    });
    let (done, said) = left(&host, &l, &Factories::with(Some(""))).await;
    assert_eq!(done, Ok(()));
    let told = of(&said, "does not say whose keys it has");
    assert!(
        told.len() == 1 && told[0].starts_with("gamma: "),
        "{said:#?}"
    );
    let own = mark().names();
    assert!(told[0].contains("tehas read-key remove") && told[0].ends_with(&own));
}
