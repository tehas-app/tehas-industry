//! The floor of contract samples: answers lifted from today's string-fake
//! tests (create, disk, archive, lifecycle, host_init, host_settings and
//! fleet's report), each read through the adapter as today's caller reads
//! it, and some written in Incus's words, each marked in its `from`. Slice 2
//! replaces the written ones with recordings.

use std::time::Duration;

use provision::{
    Boot, Bridge, Ended, Fault, GuestCommand, GuestPath, HostPath, How, IncusMachines, Keep, Kind,
    Line, MachineHost, MachineName, MachineSpec, MachineState, Machines, Nic, Output, Presence,
    Refusal, Replay, RootUsage, Run, Sample, Size, Target, Transport, UserName, Version, Who,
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
    assert_eq!(
        m.root_disk(&acme).map(|d| d.used),
        Ok(RootUsage::Known(7_340_032))
    );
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
    assert_eq!(m.version(), Ok(Some(Version { major: 7, minor: 7 })));
    let at = "192.0.2.1".parse().unwrap();
    assert_eq!(m.bridge(), Ok(Some(Bridge::At(at, 24))));
    assert_eq!(m.bridge_names(at), Ok(None));
    assert_eq!(m.profile_on_bridge(), Ok(false));
    assert_eq!(m.project(), Ok(Some("default".to_owned())));
    no_misses(&m);
}

#[test]
fn a_degraded_boot_has_booted() {
    let m = floor();
    assert_eq!(
        m.wait_booted(&factory("acme-web"), Duration::from_secs(300), &mut |_| {}),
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

/// A pull ends at its own `timeout` on the host: the run is carried within
/// the bound behind it, `within` plus `timeout`'s kill-after (30 s) and the
/// margin a run's answer is given to come back (60 s), the figures
/// `provision::bounds` keeps. The sample answers the pull line as one that
/// never answers, and the fault names the backstop's bound, not the flat
/// one a run without one would carry.
#[test]
fn a_pull_is_bounded_behind_its_own_timeout() {
    let m = IncusMachines::new(Replay::new(&[provision::Sample {
        from: "written in the port's words; a recording of a wedged timeout".to_owned(),
        argv: vec![
            "timeout".to_owned(),
            "--kill-after=30s".to_owned(),
            "1m".to_owned(),
            "incus".to_owned(),
            "file".to_owned(),
            "pull".to_owned(),
            "beta/var/tmp/x".to_owned(),
            "/tmp/x".to_owned(),
        ],
        stdin_len: None,
        status: None,
        stdout: String::new(),
        stderr: String::new(),
        ms: 0,
        timeout: true,
        spawn: None,
    }]));
    let from = GuestPath::new("/var/tmp/x").unwrap();
    let to = HostPath::new(std::path::Path::new("/tmp/x")).unwrap();
    let e = m
        .pull(&factory("beta"), &from, &to, false, Duration::from_secs(60))
        .unwrap_err();
    assert!(
        matches!(
            &e,
            Fault::NoAnswer { bound, sent: provision::Sent::Maybe, .. }
                if *bound == Duration::from_secs(60 + 30 + 60)
        ),
        "{e:?}: {e}"
    );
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

/// A project list that fails, or says no marked row, is no project and no
/// fault: the preflight warns of nothing it cannot read.
#[test]
fn a_project_that_does_not_answer_is_none_as_the_preflight_reads_it() {
    let failed = provision::Sample {
        from: "written in Incus's words; a host whose project list fails".to_owned(),
        argv: vec!["incus".to_owned(), "project".to_owned(), "list".to_owned()],
        stdin_len: None,
        status: Some(1),
        stdout: String::new(),
        stderr: "Error: something ended the list".to_owned(),
        ms: 0,
        timeout: false,
        spawn: None,
    };
    let unmarked = provision::Sample {
        status: Some(0),
        stdout: "+----------+---------+\n|   NAME   | USED BY |\n+----------+---------+\n\
                 | default  |    10   |\n+----------+---------+\n"
            .to_owned(),
        stderr: String::new(),
        ..failed.clone()
    };
    let m = IncusMachines::new(Replay::new(&[failed]));
    assert_eq!(m.project(), Ok(None));
    let m = IncusMachines::new(Replay::new(&[unmarked]));
    assert_eq!(m.project(), Ok(None));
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

/// The byte cap on a guest read: the files read this way are written by
/// the factory's own parts at 64 KiB or less, so a cat that answers a
/// megabyte and a byte is refused as an answer that does not read, and
/// what fits comes back whole.
#[test]
fn a_read_past_the_byte_cap_is_refused_and_a_whole_one_kept() {
    let sample = |path: &str, stdout: String| Sample {
        from: "written for the read cap".to_owned(),
        argv: vec![
            "incus".into(),
            "exec".into(),
            "own".into(),
            "--".into(),
            "cat".into(),
            path.into(),
        ],
        stdin_len: None,
        status: Some(0),
        stdout,
        stderr: String::new(),
        ms: 0,
        timeout: false,
        spawn: None,
    };
    let whole = "y".repeat(64 * 1024);
    let m = IncusMachines::new(Replay::new(&[
        sample("/etc/over", "x".repeat(1024 * 1024 + 1)),
        sample("/etc/whole", whole.clone()),
    ]));
    let e = m
        .read(&factory("own"), &GuestPath::new("/etc/over").unwrap())
        .expect_err("a megabyte and a byte was kept");
    assert!(
        matches!(e, Fault::Unread { .. }) && e.to_string().contains("more than"),
        "{e:?}"
    );
    let got = m
        .read(&factory("own"), &GuestPath::new("/etc/whole").unwrap())
        .expect("a file of 64 KiB is a file");
    assert_eq!(got, Some(whole.into_bytes()));
    no_misses(&m);
}

/// The byte cap holds the error stream too: a cat that answers a megabyte
/// and a byte on standard error and nothing on standard out is stopped at
/// the cap, which ends it with a signal, and is refused as a run that does
/// not read, with the end that ran past named.
#[test]
fn a_read_whose_error_goes_past_the_byte_cap_is_refused() {
    let m = IncusMachines::new(Replay::new(&[Sample {
        from: "written for the error cap".to_owned(),
        argv: vec![
            "incus".into(),
            "exec".into(),
            "own".into(),
            "--".into(),
            "cat".into(),
            "/etc/noisy".into(),
        ],
        stdin_len: None,
        status: None,
        stdout: String::new(),
        stderr: "e".repeat(1024 * 1024 + 1),
        ms: 0,
        timeout: false,
        spawn: None,
    }]));
    let e = m
        .read(&factory("own"), &GuestPath::new("/etc/noisy").unwrap())
        .expect_err("a megabyte and a byte of error is no file");
    assert!(
        matches!(e, Fault::Unread { .. }) && e.to_string().contains("standard error"),
        "{e:?}"
    );
    no_misses(&m);
}

/// The end that ran past is named however the error reads: a guest stopped
/// with a short first line and a megabyte behind it says standard error,
/// as one with a long first line does.
#[test]
fn a_read_whose_error_runs_past_the_cap_behind_a_short_first_line_is_refused() {
    let m = IncusMachines::new(Replay::new(&[Sample {
        from: "written for the error end name".to_owned(),
        argv: vec![
            "incus".into(),
            "exec".into(),
            "own".into(),
            "--".into(),
            "cat".into(),
            "/etc/two-faced".into(),
        ],
        stdin_len: None,
        status: None,
        stdout: String::new(),
        stderr: format!("{}\n{}", "a word", "e".repeat(1024 * 1024 + 1)),
        ms: 0,
        timeout: false,
        spawn: None,
    }]));
    let e = m
        .read(&factory("own"), &GuestPath::new("/etc/two-faced").unwrap())
        .expect_err("a megabyte of error behind a short line is no file");
    assert!(
        matches!(e, Fault::Unread { .. }) && e.to_string().contains("standard error"),
        "{e:?}"
    );
    no_misses(&m);
}

/// A way of running that kept the error whole and counted none of it
/// still faces the cap: what it kept is the floor the refusal measures.
#[test]
fn a_capped_answer_that_counted_no_error_still_faces_the_cap() {
    struct Countless;

    impl Transport for Countless {
        fn call(&self, _line: &Line, _stdin: Option<&[u8]>, _how: How) -> std::io::Result<Output> {
            Ok(Output {
                status: None,
                stdout: Vec::new(),
                stderr: "e".repeat(1024 * 1024 + 1),
                stderr_bytes: 0,
            })
        }
    }

    let m = IncusMachines::new(Countless);
    let e = m
        .read(&factory("own"), &GuestPath::new("/etc/uncounted").unwrap())
        .expect_err("a megabyte of error is no file, counted or not");
    assert!(
        matches!(e, Fault::Unread { .. }) && e.to_string().contains("standard error"),
        "{e:?}"
    );
}

/// A removal goes through Incus's file interface, which reaches a stopped
/// machine's files too (#2528): one line, the whole path under the
/// instance's name, forced so a folder goes with what it holds. Incus's own
/// line for a path not there is no failure; any other failure is one.
#[test]
fn a_removal_is_one_file_delete_and_a_path_not_there_is_no_failure() {
    use std::cell::RefCell;
    struct Says(RefCell<Vec<Vec<String>>>, i32, &'static str);

    impl Transport for Says {
        fn call(&self, line: &Line, _stdin: Option<&[u8]>, _how: How) -> std::io::Result<Output> {
            self.0.borrow_mut().push(line.argv());
            Ok(Output {
                status: Some(self.1),
                stdout: Vec::new(),
                stderr: self.2.to_owned(),
                stderr_bytes: self.2.len(),
            })
        }
    }

    let at = GuestPath::new("/var/lib/views/obeya").unwrap();
    let m = IncusMachines::new(Says(RefCell::default(), 0, ""));
    assert_eq!(m.remove(&factory("own"), &at), Ok(()));
    assert_eq!(
        *m.transport().0.borrow(),
        [[
            "incus",
            "file",
            "delete",
            "--force",
            "own/var/lib/views/obeya"
        ]]
    );
    let gone = IncusMachines::new(Says(RefCell::default(), 1, "Error: file does not exist\n"));
    assert_eq!(gone.remove(&factory("own"), &at), Ok(()));
    let refused = IncusMachines::new(Says(RefCell::default(), 1, "Error: permission denied"));
    let e = refused.remove(&factory("own"), &at).unwrap_err();
    assert!(e.to_string().contains("permission denied"), "{e:?}");
}

/// One file goes with no `--force`, so a link a user of the machine put there
/// is taken away and not followed, and a folder is refused. Whether the file
/// was there is told apart from a failure by the client's whole line for this
/// path alone.
#[test]
fn one_file_is_removed_unforced_and_told_from_one_not_there() {
    use std::cell::RefCell;
    struct Says(RefCell<Vec<Vec<String>>>, i32, &'static str);

    impl Transport for Says {
        fn call(&self, line: &Line, _stdin: Option<&[u8]>, _how: How) -> std::io::Result<Output> {
            self.0.borrow_mut().push(line.argv());
            Ok(Output {
                status: Some(self.1),
                stdout: Vec::new(),
                stderr: self.2.to_owned(),
                stderr_bytes: self.2.len(),
            })
        }
    }

    let at = GuestPath::new("/var/lib/keys/A").unwrap();
    let says = |status, said| IncusMachines::new(Says(RefCell::default(), status, said));
    let m = says(0, "");
    assert_eq!(m.remove_file(&factory("own"), &at), Ok(true));
    assert_eq!(
        *m.transport().0.borrow(),
        [["incus", "file", "delete", "own/var/lib/keys/A"]]
    );
    for gone in [
        "Error: file does not exist\n",
        "Error: remove /var/lib/keys/A: file does not exist\n",
        "Error: remove var/lib/keys/A: file does not exist\n",
    ] {
        assert_eq!(
            says(1, gone).remove_file(&factory("own"), &at),
            Ok(false),
            "{gone}"
        );
    }
    for failed in [
        "Error: remove /var/lib/keys/A: directory not empty",
        "Error: remove /var/lib/keys/B: file does not exist",
        "Error: Instance not found",
    ] {
        says(1, failed)
            .remove_file(&factory("own"), &at)
            .expect_err(failed);
    }
    // The file's own refusal is not a daemon that does not answer.
    let refused = says(1, "Error: remove /var/lib/keys/A: permission denied")
        .remove_file(&factory("own"), &at)
        .unwrap_err();
    assert!(matches!(refused, Fault::Refused(..)), "{refused:?}");
    for down in [
        "Error: Get \"http://unix.socket/1.0\": dial unix /var/lib/incus/unix.socket: connect: permission denied",
        "Error: Failed to connect to local daemon: permission denied",
    ] {
        let e = says(1, down).remove_file(&factory("own"), &at).unwrap_err();
        assert!(matches!(e, Fault::Unreachable(_)), "{e:?}");
    }
}

/// A size that does not hold names the key that is wrong.
#[test]
fn a_zero_memory_names_limits_memory() {
    let m = floor();
    let e = m.limits(&factory("zero")).unwrap_err();
    assert!(
        e.to_string().starts_with("read limits.memory of zero: "),
        "{e}"
    );
    no_misses(&m);
}

// --- The live samples beside the floor ---------------------------------------
//
// Each floor case above whose answer was recorded live on Incus 7.6
// (`live/recorded.json`, IND-G1 slice 2) and reads the same in the words the
// adapter reads, replayed from the recording. The live instance is alpine,
// so its names and values are the recorder's, not the floor's.

/// The live samples recorded under each step named in `froms`, in the
/// order they were recorded.
fn live(froms: &[&str]) -> IncusMachines<Replay> {
    live_of("live/recorded.json", froms)
}

/// [`live`], of the recording in `file`.
fn live_of(file: &str, froms: &[&str]) -> IncusMachines<Replay> {
    let all = super::samples(file);
    let picked: Vec<_> = all
        .into_iter()
        .filter(|s| froms.contains(&s.from.as_str()))
        .collect();
    assert!(!picked.is_empty(), "no live sample for {froms:?}");
    IncusMachines::new(Replay::new(&picked))
}

fn recorded() -> Target {
    factory("industry-record-x")
}

fn sh(script: &str) -> Run {
    Run::new(
        Who::Root,
        GuestCommand::new("sh", &["-c", script]).unwrap(),
        Duration::from_secs(25),
    )
}

#[test]
fn a_live_state_reads_as_the_floor_s() {
    let m = live(&["the state JSON of a running instance"]);
    assert_eq!(m.state(&recorded()), Ok(Presence::Running));
    no_misses(&m);
    let m = live(&["the state JSON of a stopped instance"]);
    assert_eq!(m.state(&recorded()), Ok(Presence::Stopped));
    no_misses(&m);
    let m = live(&["query of an instance that is not there: not found"]);
    assert_eq!(
        m.state(&factory("industry-record-x-gone")),
        Ok(Presence::Missing)
    );
    no_misses(&m);
}

#[test]
fn live_ids_read_as_the_floor_s() {
    let m = live(&["id of a user"]);
    let ids = m.ids(&recorded(), &UserName::new("root").unwrap()).unwrap();
    assert_eq!((ids.uid, ids.gid), (0, 0));
    no_misses(&m);
}

#[test]
fn the_live_version_reads_as_the_floor_s() {
    let m = live(&["--version"]);
    assert_eq!(m.version(), Ok(Some(Version { major: 7, minor: 6 })));
    no_misses(&m);
}

/// The instance's own device, with no address and no filtering set: Incus
/// answers an empty line for each, which reads as not set.
#[test]
fn a_live_own_device_reads_as_the_floor_s() {
    let m = live(&["config device get of the instance's own nic"]);
    assert_eq!(
        m.nic(&recorded()),
        Ok(Some(Nic {
            port_isolated: false,
            ipv4: None,
            ipv4_filtered: false,
        }))
    );
    no_misses(&m);
}

#[test]
fn a_live_launch_asks_first_as_the_floor_s() {
    let m = live(&["info of an instance not there yet, then its launch"]);
    let spec = MachineSpec {
        image: provision::Image::new("images:alpine/3.22").unwrap(),
        size: Size::new(1, 512).unwrap(),
        apparmor: None,
        nic: Nic {
            port_isolated: false,
            ipv4: None,
            ipv4_filtered: false,
        },
        kind: Kind::Service,
    };
    assert_eq!(m.launch(&recorded(), &spec), Ok(()));
    no_misses(&m);
}

/// Streamed, a run in a stopped machine is its exit 1, as the floor's; kept
/// as a question, Incus's own refusal reads as not running.
#[test]
fn a_live_run_in_a_stopped_machine_reads_as_the_floor_s() {
    let stopped = ["exec in a stopped instance: not running"];
    let m = live(&stopped);
    let run = Run {
        keep: Keep::Stream,
        ..sh("true")
    };
    assert_eq!(m.exec(&recorded(), &run).unwrap().ended, Ended::Exit(1));
    no_misses(&m);
    let m = live(&stopped);
    assert!(matches!(
        m.exec(&recorded(), &sh("true")),
        Err(Fault::NotRunning(_))
    ));
    no_misses(&m);
}

#[test]
fn a_live_read_reads_as_the_floor_s() {
    let m = live(&["cat of a file there", "cat of a file not there"]);
    let there = GuestPath::new("/root/recorded").unwrap();
    assert_eq!(
        m.read(&recorded(), &there),
        Ok(Some(b"recorded\n".to_vec()))
    );
    let gone = GuestPath::new("/root/not-there").unwrap();
    assert_eq!(m.read(&recorded(), &gone), Ok(None));
    no_misses(&m);
}

#[test]
fn a_live_size_reads_as_the_floor_s() {
    let m = live(&["config get of the limits"]);
    assert_eq!(
        m.limits(&recorded()),
        Ok(provision::Limits::of(Size::new(1, 512).unwrap()))
    );
    no_misses(&m);
}

// --- Live answers the floor had wrong ------------------------------------------

fn excerpt() -> IncusMachines<Replay> {
    IncusMachines::new(Replay::new(&super::samples("live/not-found-and-disk.json")))
}

/// Incus 7.6 names the instance and its project when it is not there: an
/// exec in it is not found, never the guest's exit 1.
#[test]
fn a_live_exec_in_a_missing_machine_is_not_found() {
    let m = excerpt();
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

/// Incus 7.8 ends an exec with 255 where the machine is stopped or not
/// there, and says a missing one in the short words: each reads as with
/// exit 1. Streamed, a run is its exit alone.
#[test]
fn a_live_exec_that_incus_7_8_refuses_is_no_answer_of_the_guest() {
    let of = |froms: &[&str]| live_of("live/recorded-7.8.json", froms);
    let m = of(&["--version"]);
    assert_eq!(m.version(), Ok(Some(Version { major: 7, minor: 8 })));
    no_misses(&m);

    let stopped = ["exec in a stopped instance: not running"];
    let m = of(&stopped);
    let e = m.exec(&recorded(), &sh("true")).unwrap_err();
    assert!(matches!(e, Fault::NotRunning(_)), "{e:?}");
    assert_eq!(e.to_string(), "exit 255: Error: Instance is not running");
    no_misses(&m);
    let m = of(&stopped);
    let run = Run {
        keep: Keep::Stream,
        ..sh("true")
    };
    assert_eq!(m.exec(&recorded(), &run).unwrap().ended, Ended::Exit(255));
    no_misses(&m);

    let m = of(&[
        "exec in an instance that is not there: not found",
        "query of an instance that is not there: not found",
    ]);
    let gone = factory("industry-record-x-gone");
    let e = m.exec(&gone, &sh("true")).unwrap_err();
    assert!(matches!(e, Fault::NotFound(_)), "{e:?}");
    assert_eq!(e.to_string(), "exit 255: Error: Instance not found");
    assert_eq!(m.state(&gone), Ok(Presence::Missing));
    no_misses(&m);
}

/// A pool that does not count its usage answers -1: not known, never 0 and
/// never a failure.
#[test]
fn a_live_root_usage_of_minus_one_is_not_known() {
    let m = excerpt();
    let x = MachineName::new("industry-record-x").unwrap();
    assert_eq!(m.root_disk(&x).map(|d| d.used), Ok(RootUsage::NotKnown));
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
    assert_eq!(empty.root_disk(&e).map(|d| d.used), Ok(RootUsage::Known(0)));
}

/// A device that is the machine's own already is set and said so.
#[test]
fn a_live_own_device_is_set_and_had_already() {
    let m = live(&["config device get, then set, of the instance's own nic"]);
    let nic = Nic {
        port_isolated: false,
        ipv4: None,
        ipv4_filtered: false,
    };
    assert_eq!(m.set_nic(&recorded(), &nic), Ok(provision::OwnNic::Had));
    no_misses(&m);
}
