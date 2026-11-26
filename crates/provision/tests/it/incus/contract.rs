//! The floor of contract samples: answers lifted from today's string-fake
//! tests (create, disk, archive, lifecycle, host_init, host_settings and
//! fleet's report), each read through the adapter as today's caller reads
//! it, and some written in Incus's words, each marked in its `from`. Slice 2
//! replaces the written ones with recordings.

use std::time::Duration;

use provision::{
    Boot, Bound, Ended, Fault, GuestCommand, GuestPath, HostPath, IncusMachines, Keep, Kind,
    MachineHost, MachineName, MachineSpec, MachineState, Machines, Nic, Presence, Refusal, Replay,
    RootUsage, Run, Size, Target, UserName, Version, Who,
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
        "the machine's state: Some(\"Frozen\") is neither running nor stopped"
    );
    no_misses(&m);
}

#[test]
fn the_root_disk_reads_as_the_disk_guard_reads_it() {
    let m = floor();
    let acme = MachineName::new("acme-web").unwrap();
    assert_eq!(m.root_disk_used(&acme), Ok(RootUsage::Known(7_340_032)));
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
    assert_eq!(b.names, None);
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

#[test]
fn a_device_not_its_own_is_none_and_an_unknown_answer_a_fault() {
    let m = floor();
    assert_eq!(m.nic(&factory("prof")), Ok(None));
    assert_eq!(m.nic(&factory("bare")), Ok(None));
    // Never "not filtered" from an answer that does not say so.
    assert!(matches!(
        m.nic(&factory("own")),
        Err(Fault::Refused(Refusal::Invalid, _))
    ));
    no_misses(&m);
}

/// A launch streams its output, as today's step does, so its failure keeps
/// no standard error and reads as the exit alone.
#[test]
fn a_streamed_write_reads_as_today_s_step() {
    let m = floor();
    let spec = MachineSpec {
        image: provision::Image::new("images:debian/13").unwrap(),
        size: Size::new(4, 8192).unwrap(),
        apparmor: None,
        nic: Nic {
            port_isolated: true,
            ipv4: None,
            ipv4_filtered: false,
        },
        kind: Kind::Factory,
    };
    let e = m.launch(&factory("b"), &spec).unwrap_err();
    assert!(matches!(e, Fault::Refused(Refusal::Invalid, _)));
    assert_eq!(e.to_string(), "exit 1");
    no_misses(&m);
}

/// A streamed run in a stopped machine reads as the command's exit 1:
/// Incus's refusal went to the terminal.
#[test]
fn a_streamed_run_in_a_stopped_machine_reads_as_exit_1() {
    let m = floor();
    let run = Run {
        keep: Keep::Stream,
        within: Bound::Unbounded,
        ..Run::new(
            Who::Root,
            GuestCommand::new("true", &[]).unwrap(),
            Duration::from_secs(25),
        )
    };
    assert_eq!(
        m.exec(&factory("beta"), &run).unwrap().ended,
        Ended::Exit(1)
    );
    no_misses(&m);
}

#[test]
fn a_limit_under_a_second_is_refused_not_disabled() {
    let m = floor();
    let run = Run {
        guest_limit: Some(Duration::from_millis(500)),
        ..Run::new(
            Who::Root,
            GuestCommand::new("true", &[]).unwrap(),
            Duration::from_secs(25),
        )
    };
    assert!(matches!(
        m.exec(&factory("beta"), &run),
        Err(Fault::Refused(Refusal::Invalid, _))
    ));
    let from = GuestPath::new("/var/tmp/x").unwrap();
    let to = HostPath::new(std::path::Path::new("/tmp/x")).unwrap();
    assert!(matches!(
        m.pull(
            &factory("beta"),
            &from,
            &to,
            false,
            Duration::from_millis(999)
        ),
        Err(Fault::Refused(Refusal::Invalid, _))
    ));
    assert!(m.transport().asked().is_empty(), "nothing is run");
}

#[test]
fn a_note_that_reads_as_a_flag_is_refused() {
    let m = floor();
    let a = MachineName::new("a").unwrap();
    assert!(m.set_note(&a, provision::Note::Hold, "--force").is_err());
    assert!(m.transport().asked().is_empty());
}

#[test]
fn a_host_path_is_absolute() {
    assert!(HostPath::new(std::path::Path::new("-rf")).is_err());
    assert!(HostPath::new(std::path::Path::new("rel/x")).is_err());
    assert!(HostPath::new(std::path::Path::new("/tmp/x")).is_ok());
}

#[test]
fn a_version_that_does_not_answer_is_none_as_the_preflight_reads_it() {
    let m = IncusMachines::new(Replay::new(&[provision::Sample {
        from: "written in Incus's words; slice 2 replaces it with a recording".to_owned(),
        argv: vec!["incus".to_owned(), "--version".to_owned()],
        stdin_len: None,
        status: None,
        stdout: String::new(),
        stderr: String::new(),
        ms: 0,
        timeout: true,
        spawn: None,
    }]));
    assert_eq!(m.version(), Ok(None));
}

/// A guest's own `permission denied` is the guest's failure, never Incus
/// unreachable.
#[test]
fn a_failed_read_in_the_guest_is_the_guest_s() {
    let m = floor();
    let e = m
        .read(&factory("own"), &GuestPath::new("/etc/x").unwrap())
        .unwrap_err();
    assert!(matches!(e, Fault::Refused(Refusal::Invalid, _)), "{e:?}");
    no_misses(&m);
}

/// A size that does not hold names the key that is wrong.
#[test]
fn a_zero_memory_names_limits_memory() {
    let m = floor();
    let e = m.size(&factory("zero")).unwrap_err();
    assert!(
        e.to_string().starts_with("read limits.memory of zero: "),
        "{e}"
    );
    no_misses(&m);
}

// --- Live answers the floor had wrong ------------------------------------------

fn live() -> IncusMachines<Replay> {
    IncusMachines::new(Replay::new(&super::samples("live/not-found-and-disk.json")))
}

/// Incus 7.6 names the instance and its project when it is not there: an
/// exec in it is not found, never the guest's exit 1.
#[test]
fn a_live_exec_in_a_missing_machine_is_not_found() {
    let m = live();
    let run = Run::new(
        Who::Root,
        GuestCommand::new("sh", &["-c", "true"]).unwrap(),
        Duration::from_secs(25),
    );
    let e = m
        .exec(&factory("industry-record-x-gone"), &run)
        .unwrap_err();
    assert!(matches!(e, Fault::NotFound(_)), "{e:?}");
    assert_eq!(
        m.state(&factory("industry-record-x-gone")),
        Ok(Presence::Missing)
    );
    no_misses(&m);
}

/// A pool that does not count its usage answers -1: not known, never 0 and
/// never a failure.
#[test]
fn a_live_root_usage_of_minus_one_is_not_known() {
    let m = live();
    let x = MachineName::new("industry-record-x").unwrap();
    assert_eq!(m.root_disk_used(&x), Ok(RootUsage::NotKnown));
    no_misses(&m);
    let empty = IncusMachines::new(Replay::new(&[provision::Sample {
        from: "written: an empty root disk".to_owned(),
        argv: ["incus", "query", "/1.0/instances/e/state"]
            .map(str::to_owned)
            .to_vec(),
        stdin_len: None,
        status: Some(0),
        stdout: r#"{"status":"Running","disk":{"root":{"usage":0}}}"#.to_owned(),
        stderr: String::new(),
        ms: 0,
        timeout: false,
        spawn: None,
    }]));
    let e = MachineName::new("e").unwrap();
    assert_eq!(empty.root_disk_used(&e), Ok(RootUsage::Known(0)));
}
