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

use super::*;
use crate::read::{gone, leave, moved_back, over_https};

/// The host: its commands and the container of the workshop, whose key files
/// are in `keys`. From the step `ends` on nothing is done any more.
struct Host {
    machines: FakeMachines,
    keys: Arc<Mutex<BTreeSet<String>>>,
    ran: RefCell<Vec<String>>,
    /// Those of `ran` that went through.
    done: RefCell<Vec<String>>,
    ends: Cell<usize>,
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
    fn new(l: &Layout) -> Host {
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
        machines.guest(move |_, run, _, files| {
            let words: Vec<&str> = run.cmd.args().iter().map(String::as_str).collect();
            match words.as_slice() {
                ["read-keys", step, _, folder, name] => {
                    let mut held = held.lock().unwrap();
                    // The session's folder is its own.
                    let own = |file: &str| file.contains(".session.") == folder.contains("mills");
                    if *step == "remove" {
                        held.remove(*name);
                    }
                    let of = format!("{name}.");
                    let names = held.iter().filter(|f| f.starts_with(&of) && own(f));
                    Some(ended(0, names.map(|f| format!("{f}\n")).collect()))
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
        };
        write_list(l, &host.machines, But::None, now()).unwrap();
        host
    }

    fn step(&self, line: String) -> io::Result<Output> {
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

    fn fence(&self) -> (String, String) {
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
struct Factories {
    features: Option<&'static str>,
    ran: Mutex<Vec<String>>,
}

impl Factories {
    fn with(features: Option<&'static str>) -> Factories {
        Factories {
            features,
            ran: Mutex::default(),
        }
    }
}

impl Backend for Factories {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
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

/// The mark of the machine that runs the test, or the test's own where that has
/// no id.
pub(super) fn mark() -> Mark {
    Mark::of_this_host().expect("the machine of the tests has an id")
}

async fn left(host: &Host, l: &Layout, f: &Factories) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let mut say = |line: &str| said.push(line.to_owned());
    let (m, own) = (&host.machines, mark());
    let done = leave(host, m, l, Some(BRIDGE.into()), f, Some(&own), &mut say).await;
    (done, said)
}

/// Nothing of the interface is left, and each factory is read by MCP.
fn is_out(host: &Host, l: &Layout, when: &str) {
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
    fs::write(l.read_records().join("beta.json"), "{").unwrap();
    let (done, said) = left(&host, &l, &Factories::with(None)).await;
    assert_eq!(done, Ok(()));
    assert_eq!(road(&l, "acme"), Ok(Road::Mcp));
    assert_eq!(fs::read(l.read_records().join("beta.json")).unwrap(), b"{");
    assert!(host.keys.lock().unwrap().is_empty());
    for part in ["factory acme: its keys", "factory beta: the record"] {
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
        let said = moved_back(&l, &host.machines, &factories, "acme").await;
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
    let said = gone(&l, &host.machines, "acme").await.unwrap();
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
    assert_eq!(gone(&l, &host.machines, "acme").await.unwrap().len(), 0);
    // Another of that name is a new one.
    assert_eq!(first(&l, &["acme"]), Vec::<String>::new());
    assert_eq!(road(&l, "acme"), Ok(Road::Mcp));

    // Ended before the name went: the same command does the rest.
    fs::remove_file(l.read_records().join("beta.json")).unwrap();
    gone(&l, &host.machines, "beta").await.unwrap();
    assert_eq!(fs::read_to_string(l.read_known()).unwrap(), "acme\ngamma\n");
}
