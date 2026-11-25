//! The floor of contract samples: answers lifted from today's string-fake
//! tests (create, disk, archive, lifecycle, host_init, host_settings and
//! fleet's report), each read through the adapter as today's caller reads
//! it. Slice 2 adds the live recordings beside them.

use std::time::Duration;

use provision::{
    Boot, Fault, IncusMachines, MachineHost, MachineName, MachineState, Machines, Presence,
    Refusal, Replay, Target, UserName, Version,
};

fn floor() -> IncusMachines<Replay> {
    IncusMachines::new(Replay::new(&super::samples("floor.json")))
}

fn factory(n: &str) -> Target {
    Target::Factory(MachineName::new(n).unwrap())
}

fn no_misses(m: &IncusMachines<Replay>) {
    assert!(
        m.transport().missed().is_empty(),
        "{:?}",
        m.transport().missed()
    );
}

#[test]
fn a_state_reads_as_lifecycle_and_fleet_read_it() {
    let m = floor();
    assert_eq!(m.state(&factory("acme-web")), Ok(Presence::Running));
    assert_eq!(m.state(&factory("beta")), Ok(Presence::Stopped));
    let e = m.state(&factory("odd")).unwrap_err();
    assert!(matches!(e, Fault::Unread { .. }));
    assert_eq!(
        e.to_string(),
        "Some(\"Frozen\") is neither running nor stopped"
    );
    no_misses(&m);
}

#[test]
fn the_root_disk_reads_as_the_disk_guard_reads_it() {
    let m = floor();
    let acme = MachineName::new("acme-web").unwrap();
    assert_eq!(m.root_disk_used(&acme), Ok(7_340_032));
    no_misses(&m);
}

#[test]
fn ids_read_as_create_reads_them() {
    let m = floor();
    let tehas = UserName::new("tehas").unwrap();
    let ids = m.ids(&factory("acme-web"), &tehas).unwrap();
    assert_eq!((ids.uid, ids.gid), (1000, 1000));
    let e = m.ids(&factory("gone"), &tehas).unwrap_err();
    assert!(matches!(e, Fault::Refused(Refusal::Invalid, _)));
    assert_eq!(
        e.to_string(),
        "id -u tehas: exit 1: incus: Instance not found"
    );
    no_misses(&m);
}

#[test]
fn the_host_reads_as_init_reads_it() {
    let m = floor();
    assert_eq!(m.version(), Ok(Some(Version { major: 7, minor: 2 })));
    let b = m.bridge().unwrap().unwrap();
    assert_eq!((b.at.to_string(), b.prefix), ("192.0.2.1".to_owned(), 24));
    assert_eq!(b.names, "");
    assert_eq!(m.profile_on_bridge(), Ok(false));
    no_misses(&m);
}

#[test]
fn a_degraded_boot_has_booted() {
    let m = floor();
    assert_eq!(
        m.wait_booted(&factory("acme-web"), Duration::from_secs(300)),
        Ok(Boot::Degraded)
    );
    no_misses(&m);
}
