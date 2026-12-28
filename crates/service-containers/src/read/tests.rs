mod leaving;

use std::net::Ipv4Addr;

use factory_read::{CertPin, HttpsRoad, KeyId, Keys, Pinned};
use provision::{FakeMachines, Fault, MachineName, Nic, Op, Presence, Said, Sent, Times};
use testing::TestDir;

use super::*;
use crate::machine::pinned;

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap()
}

fn host() -> (TestDir, Layout) {
    let dir = TestDir::new("industry-read");
    for folder in ["etc/industry", "var/lib", "run"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let l = Layout::under(&dir);
    (dir, l)
}

fn first(l: &Layout, names: &[&str]) -> Vec<String> {
    first_records(l, names.iter().copied())
}

fn road(l: &Layout, name: &str) -> Result<Road, RecordError> {
    Record::read(&l.read_records(), name, now()).map(|r| r.road().clone())
}

/// Leads `name` to HTTPS, with a pin and keys that are the `n`th's own.
fn to_https(l: &Layout, name: &str, n: u8) {
    let key = |of: u8| KeyId::new(&format!("{n:04x}{of:04x}")).unwrap();
    let cert = factory_read::Cert {
        pin: CertPin::new(&format!("{n:02x}").repeat(32)).unwrap(),
        made: now(),
        ends: now() + chrono::TimeDelta::days(90),
        certificate: "made up".to_owned(),
    };
    let road = HttpsRoad {
        at: "192.0.2.1:8483".parse().unwrap(),
        pin: Some(Pinned::take(&cert, now()).unwrap()),
        waiting: None,
        keys: Keys {
            watch: key(1),
            console: key(2),
            session: key(3),
        },
        compared: now(),
    };
    let held = Writing::take_now(&l.read_records(), name).unwrap();
    Record::https(name, road).write(&held, now()).unwrap();
}

fn on(name: &str) -> Target {
    Target::Factory(MachineName::new(name).unwrap())
}

fn machine(m: &FakeMachines, name: &str, nic: Option<Nic>) {
    m.machine(&on(name), Presence::Running)
        .with_nic(&on(name), nic);
}

fn pin_at(last: u8) -> Option<Nic> {
    Some(pinned(Ipv4Addr::new(192, 0, 2, last)))
}

fn list(l: &Layout) -> String {
    fs::read_to_string(l.read_factories()).unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn a_factory_gets_its_first_record_once() {
    let (_dir, l) = host();
    assert_eq!(first(&l, &["acme", "beta"]), Vec::<String>::new());
    assert_eq!(
        (road(&l, "acme"), road(&l, "beta")),
        (Ok(Road::Mcp), Ok(Road::Mcp))
    );
    assert_eq!(fs::read_to_string(l.read_known()).unwrap(), "acme\nbeta\n");
    assert_eq!(mode(&l.read_records()), 0o755);
    assert_eq!(mode(l.read_records().parent().unwrap()), 0o755);
    assert_eq!(mode(&l.read_known()), 0o644);

    // One that is read over HTTPS stays so, and a new one gets its own.
    to_https(&l, "acme", 1);
    assert_eq!(first(&l, &["acme", "beta", "gamma"]), Vec::<String>::new());
    assert!(matches!(road(&l, "acme"), Ok(Road::Https(_))));
    assert_eq!(road(&l, "gamma"), Ok(Road::Mcp));
}

/// The settings and the reader of the interface are crates that do not know each
/// other, and each names it.
#[test]
fn the_interface_has_one_name() {
    assert_eq!(factory_read::FEATURE, settings::READ_WORD);
    assert_eq!(factory_read::SETTING, settings::READ_SERVER);
    assert_eq!(factory_read::UNIT, settings::READ_UNIT);
}

/// A lost record, a lost folder and lost names are each a stop, never a new
/// record of MCP.
#[test]
fn what_was_lost_is_not_made_anew() {
    let (_dir, l) = host();
    first(&l, &["acme", "beta"]);
    to_https(&l, "acme", 1);
    let acme = l.read_records().join("acme.json");
    let whole = fs::read(&acme).unwrap();
    fs::remove_file(&acme).unwrap();
    first(&l, &["acme", "beta"]);
    assert_eq!(road(&l, "acme"), Err(RecordError::Missing));

    // The names are lost, and a factory is read over HTTPS.
    fs::write(&acme, whole).unwrap();
    fs::remove_file(l.read_records().join("beta.json")).unwrap();
    fs::remove_file(l.read_known()).unwrap();
    let said = first(&l, &["acme", "beta", "gamma"]);
    assert!(said.len() == 1 && said[0].contains("was lost"), "{said:?}");
    for name in ["beta", "gamma"] {
        assert_eq!(road(&l, name), Err(RecordError::Missing), "{name}");
    }
    assert!(!l.read_known().exists());

    // The names are there, and the folder is not.
    fs::write(l.read_known(), "acme\nbeta\n").unwrap();
    fs::remove_dir_all(l.read_records()).unwrap();
    let said = first(&l, &["acme", "beta", "gamma"]);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(!l.read_records().exists());

    fs::write(l.read_known(), "acme\nbe").unwrap();
    assert!(first(&l, &["acme"])[0].contains("damaged"));
}

/// The list alone says that a factory was read over HTTPS.
#[test]
fn a_line_of_the_list_is_a_trace_too() {
    let (_dir, l) = host();
    fs::create_dir_all(l.read_records()).unwrap();
    fs::write(l.read_factories(), "acme.incus 192.0.2.21:8083\n").unwrap();
    assert_eq!(first(&l, &["acme"]).len(), 1);
    assert_eq!(road(&l, "acme"), Err(RecordError::Missing));
}

/// Each place where a run can end: after the folders, and after a record and
/// before its name.
#[test]
fn a_run_that_was_cut_off_is_ended_by_the_next() {
    let (_dir, l) = host();
    fs::create_dir_all(l.read_records()).unwrap();
    assert_eq!(first(&l, &["acme"]), Vec::<String>::new());
    fs::write(l.read_known(), "").unwrap();
    assert_eq!(first(&l, &["acme"]), Vec::<String>::new());
    assert_eq!(fs::read_to_string(l.read_known()).unwrap(), "acme\n");
    // Before the names were ever written.
    fs::remove_file(l.read_known()).unwrap();
    assert_eq!(first(&l, &["acme"]), Vec::<String>::new());
    assert_eq!(road(&l, "acme"), Ok(Road::Mcp));
}

/// A damaged record is no first one, and holds up no other factory.
#[test]
fn a_damaged_record_stops_its_own_factory_alone() {
    let (_dir, l) = host();
    first(&l, &[]);
    fs::write(l.read_records().join("acme.json"), "{").unwrap();
    let said = first(&l, &["acme", "beta"]);
    assert!(
        said.len() == 1 && said[0].starts_with("factory acme: "),
        "{said:?}"
    );
    assert_eq!(fs::read(l.read_records().join("acme.json")).unwrap(), b"{");
    assert_eq!(road(&l, "beta"), Ok(Road::Mcp));
    assert_eq!(fs::read_to_string(l.read_known()).unwrap(), "beta\n");
}

#[test]
fn the_list_has_the_factories_of_https_at_their_pinned_addresses() {
    let (_dir, l) = host();
    let m = FakeMachines::new();
    first(&l, &["acme", "beta", "gamma"]);
    for (name, last) in [("acme", 21), ("beta", 22), ("gamma", 23)] {
        machine(&m, name, pin_at(last));
    }
    to_https(&l, "acme", 1);
    to_https(&l, "beta", 2);
    let write = |but| write_list(&l, &m, but, now()).unwrap();
    let (acme, beta, gamma) = (
        "acme.incus 192.0.2.21:8083\n",
        "beta.incus 192.0.2.22:8083\n",
        "gamma.incus 192.0.2.23:8083\n",
    );
    assert_eq!(write(But::None), Vec::<String>::new());
    assert_eq!(list(&l), format!("{acme}{beta}"));
    assert_eq!(mode(&l.read_factories()), 0o644);
    write(But::With("gamma"));
    assert_eq!(list(&l), format!("{acme}{beta}{gamma}"));
    write(But::Without("acme"));
    assert_eq!(list(&l), beta);
    // What was left by a run that ended in between goes with the next.
    write(But::None);
    assert_eq!(list(&l), format!("{acme}{beta}"));

    // A damaged record, and what is no list, spoil no other line.
    fs::write(l.read_records().join("beta.json"), "{").unwrap();
    fs::write(l.read_factories(), [0xff, 0xfe]).unwrap();
    write(But::None);
    assert_eq!(list(&l), acme);
}

/// Of two factories one is not pinned, or not filtered, or the host does not
/// say. The other has its line in each case.
#[test]
fn one_factory_whose_address_is_not_held_changes_no_other_line() {
    let (_dir, l) = host();
    first(&l, &["acme", "beta"]);
    to_https(&l, "acme", 1);
    to_https(&l, "beta", 2);
    let beta = "beta.incus 192.0.2.22:8083\n";
    let open = Nic {
        ipv4_filtered: false,
        ..pin_at(21).unwrap()
    };
    let loose = Nic {
        ipv4: None,
        ..pin_at(21).unwrap()
    };
    for nic in [None, Some(open), Some(loose)] {
        let m = FakeMachines::new();
        machine(&m, "acme", nic);
        machine(&m, "beta", pin_at(22));
        let said = write_list(&l, &m, But::None, now()).unwrap();
        assert!(said.len() == 1 && said[0].contains("acme"), "{said:?}");
        assert_eq!(list(&l), beta, "{nic:?}");
    }
    let had = format!("acme.incus 192.0.2.21:8083\n{beta}");
    for (before, after) in [(had.as_str(), had.as_str()), ("acme.incus 192.0", beta)] {
        fs::write(l.read_factories(), before).unwrap();
        let m = FakeMachines::new();
        machine(&m, "acme", pin_at(29));
        machine(&m, "beta", pin_at(22));
        let why = Fault::NoAnswer {
            op: Op::Nic,
            bound: Duration::from_secs(1),
            sent: Sent::No,
            said: Said::new("made up"),
        };
        m.fail(Op::Nic, Times::Once, why);
        let said = write_list(&l, &m, But::None, now()).unwrap();
        assert!(said.len() == 1 && said[0].contains("not known"), "{said:?}");
        assert_eq!(list(&l), after);
    }
}
