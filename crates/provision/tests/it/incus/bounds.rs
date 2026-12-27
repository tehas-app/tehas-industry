//! Each Incus write that ran on the runner's flat bound has a bound of its
//! own, and its fault names that bound by the write it is for, so two
//! bounds of the same length still read apart. The transport here never
//! answers the line under test: it ends it at the bound it was given, as
//! `Local` does, so no test waits. Every other line answers at once. Where
//! an operation has one such write, the fake world's `times_out` says the
//! same fault, so a test on the fake sees what the adapter says.

use std::io;
use std::sync::Mutex;
use std::time::Duration;

use provision::Output;
use provision::{
    BridgeProbe, FakeMachines, Fault, Force, GuestCommand, GuestFile, GuestPath, HostName,
    HostPath, How, IncusMachines, Keep, Kind, Line, LostAs, MachineName, MachineSpec, Machines,
    Mode, Nic, Op, Owner, Presence, ProgramName, PutFile, Reach, Run, Secret, Sent, Service, Size,
    Target, Times, Transport, UserName, Who, times_out,
};

/// Never answers a line that holds `wedge`; answers every other one, a
/// question with `asks`'s status and a write with 0.
struct Wedged {
    wedge: &'static str,
    asks: i32,
    hows: Mutex<Vec<(String, How)>>,
}

impl Wedged {
    fn new(wedge: &'static str, asks: i32) -> IncusMachines<Wedged> {
        IncusMachines::new(Wedged {
            wedge,
            asks,
            hows: Mutex::new(Vec::new()),
        })
    }
}

impl Transport for Wedged {
    fn call(&self, line: &Line, _stdin: Option<&[u8]>, how: How) -> io::Result<Output> {
        let argv = line.argv();
        let text = argv.join(" ");
        self.hows.lock().unwrap().push((text.clone(), how));
        if text.contains(self.wedge) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{}: no answer in {:?}", argv[0], how.bound()),
            ));
        }
        let status = if how == How::Ask { self.asks } else { 0 };
        Ok(Output {
            status: Some(status),
            stdout: Vec::new(),
            stderr: String::new(),
            stderr_bytes: 0,
        })
    }
}

/// What a change of the network device's bound is named by.
const NIC: &str = "a change of the network device";

fn beta() -> Target {
    Target::Factory(MachineName::new("beta").unwrap())
}

fn nic() -> Nic {
    Nic {
        port_isolated: true,
        ipv4: None,
        ipv4_filtered: false,
    }
}

/// The fault of a write cut at its own bound: it names the operation, the
/// bound and the write the bound is for, and says the write may have
/// happened.
fn cut_at(e: &Fault, op: Op, secs: u64, of: &str) {
    let bound = Duration::from_secs(secs);
    assert!(
        matches!(e, Fault::NoAnswer { op: o, bound: b, sent: Sent::Maybe, .. }
            if *o == op && *b == bound),
        "{e:?}: {e}"
    );
    assert_eq!(
        e.to_string(),
        format!("incus: no answer in {bound:?}, the bound on {of}")
    );
}

/// The fake world's lack of an answer for `op` is the adapter's.
fn as_the_fake_says(e: &Fault, op: Op) {
    assert_eq!(*e, times_out(op));
}

/// The wedged line was asked within that bound, not the flat one.
fn asked_within(m: &IncusMachines<Wedged>, secs: u64) {
    let hows = m.transport().hows.lock().unwrap();
    let (line, how) = hows.last().unwrap();
    assert!(line.contains(m.transport().wedge), "{line}");
    assert_eq!(*how, How::RunWithin(Duration::from_secs(secs)), "{line}");
}

/// A run read to a bound is asked so, with its own time beside it.
#[test]
fn a_run_read_to_a_bound_is_asked_with_the_bound() {
    let m = Wedged::new("no line", 0);
    let within = Duration::from_secs(600);
    let cmd = GuestCommand::new("true", &[]).unwrap();
    let run = Run {
        keep: Keep::UpTo(1000),
        ..Run::new(Who::Root, cmd, within)
    };
    m.exec(&beta(), &run).unwrap();
    let hows = m.transport().hows.lock().unwrap();
    assert_eq!(hows.last().unwrap().1, How::AskUpTo(within, 1000));
}

/// The disk and its snapshots go with the machine, which takes minutes. Its
/// words are kept, so it is asked and not run.
#[test]
fn a_delete_is_cut_at_its_own_bound() {
    let m = Wedged::new(" delete ", 0);
    let e = m.delete(&beta(), Force::No).unwrap_err();
    cut_at(&e, Op::Delete, 1800, "a delete");
    as_the_fake_says(&e, Op::Delete);
    let hows = m.transport().hows.lock().unwrap();
    let within = Duration::from_secs(1800);
    assert_eq!(hows.last().unwrap().1, How::AskWithin(within));
}

#[test]
fn a_launch_is_cut_at_its_own_bound() {
    let m = Wedged::new(" launch ", 1);
    let spec = MachineSpec {
        image: provision::Image::new("images:debian/13").unwrap(),
        size: Size::new(4, 8192).unwrap(),
        apparmor: None,
        nic: nic(),
        kind: Kind::Factory,
    };
    let e = m.launch(&beta(), &spec).unwrap_err();
    // LAUNCH_BOUND is the 30 min the runner's flat bound gave it.
    cut_at(&e, Op::Launch, 30 * 60, "a launch");
    asked_within(&m, 30 * 60);
    as_the_fake_says(&e, Op::Launch);
}

#[test]
fn a_resize_is_cut_at_its_own_bound() {
    let m = Wedged::new("limits.cpu=", 0);
    let e = m.resize(&beta(), Size::new(2, 4096).unwrap()).unwrap_err();
    cut_at(&e, Op::Resize, 2 * 60, "a resize");
    asked_within(&m, 2 * 60);
    as_the_fake_says(&e, Op::Resize);
}

#[test]
fn a_device_override_is_cut_at_its_own_bound() {
    // The machine has no device of its own, so it is overridden first.
    let m = Wedged::new(" device override ", 1);
    let e = m.set_nic(&beta(), &nic()).unwrap_err();
    cut_at(&e, Op::SetNic, 2 * 60, NIC);
    asked_within(&m, 2 * 60);
    as_the_fake_says(&e, Op::SetNic);
}

/// The device's override and a resize have bounds of the same length, so
/// only the name tells which bound the override was carried within.
#[test]
fn a_device_override_is_carried_within_the_device_s_bound_not_a_resize_s() {
    let device = Wedged::new(" device override ", 1);
    let over = device.set_nic(&beta(), &nic()).unwrap_err();
    let sized = Wedged::new("limits.cpu=", 0);
    let resized = sized
        .resize(&beta(), Size::new(2, 4096).unwrap())
        .unwrap_err();
    let bound = |e: &Fault| match e {
        Fault::NoAnswer { bound, .. } => *bound,
        _ => panic!("{e:?}"),
    };
    assert_eq!(bound(&over), bound(&resized), "the two lengths are one");
    assert!(
        over.to_string().ends_with(&format!("the bound on {NIC}")),
        "{over}"
    );
    assert!(!over.to_string().contains("a resize"), "{over}");
}

#[test]
fn a_device_setting_is_cut_at_its_own_bound() {
    let m = Wedged::new(" device set ", 0);
    let e = m.set_nic(&beta(), &nic()).unwrap_err();
    cut_at(&e, Op::SetNic, 2 * 60, NIC);
    asked_within(&m, 2 * 60);
    as_the_fake_says(&e, Op::SetNic);
}

#[test]
fn a_push_is_cut_at_its_own_bound() {
    let m = Wedged::new(" file push ", 0);
    let from = HostPath::new(std::path::Path::new("/tmp/release")).unwrap();
    let to = GuestFile {
        alone: false,
        after_setup: false,
        path: GuestPath::new("/var/tmp/").unwrap(),
        owner: None,
        mode: None,
    };
    let e = m.push(&beta(), &from, &to, true).unwrap_err();
    // PUSH_BOUND is the 30 min the runner's flat bound gave it.
    cut_at(&e, Op::Push, 30 * 60, "a push");
    asked_within(&m, 30 * 60);
    as_the_fake_says(&e, Op::Push);
}

/// A user's file and a file of root's in a factory's machine have two minutes,
/// the time of a short step for the factory's user, and the fake says the same;
/// root's in a service's container keeps the bound on a question.
#[test]
fn a_put_of_a_user_s_file_and_one_into_a_factory_have_two_minutes() {
    let user = Owner::User(UserName::new("tehas").unwrap());
    let service = Target::Service(Service::Workshop);
    for (on, owner, how, says) in [
        (
            beta(),
            Owner::Root,
            How::InputWithin(provision::create::USER_BOUND),
            "incus: no answer in 120s, the bound on a put of a file of root's",
        ),
        (
            beta(),
            user,
            How::InputWithin(provision::create::USER_BOUND),
            "incus: no answer in 120s, the bound on a put of a user's file",
        ),
        (service, Owner::Root, How::Input, "incus: no answer in 25s"),
    ] {
        let to = PutFile {
            alone: false,
            path: GuestPath::new("/etc/key").unwrap(),
            owner,
            mode: Mode::new(0o600).unwrap(),
        };
        let m = Wedged::new("/etc/key", 0);
        let e = m.put(&on, &to, &Secret::new("k")).unwrap_err();
        assert_eq!(e.to_string(), says);
        assert_eq!(m.transport().hows.lock().unwrap()[0].1, how);
        let fake = FakeMachines::new();
        fake.machine(&on, Presence::Running);
        fake.lose_answer(Op::Put, Times::Once, LostAs::NoAnswer);
        assert_eq!(fake.put(&on, &to, &Secret::new("k")), Err(e));
    }
}

#[test]
fn a_program_s_push_is_cut_at_its_own_bound() {
    let m = Wedged::new(" file push ", 0);
    let from = HostPath::new(std::path::Path::new("/tmp/bin/gateway")).unwrap();
    let name = ProgramName::new("gateway").unwrap();
    let e = m.install_program(&beta(), &from, &name).unwrap_err();
    cut_at(&e, Op::InstallProgram, 5 * 60, "a program's push");
    asked_within(&m, 5 * 60);
    // The fake names the push's bound, the first of the two.
    as_the_fake_says(&e, Op::InstallProgram);
}

#[test]
fn a_program_s_move_is_cut_at_its_own_bound() {
    let m = Wedged::new(" mv -f ", 0);
    let from = HostPath::new(std::path::Path::new("/tmp/bin/gateway")).unwrap();
    let name = ProgramName::new("gateway").unwrap();
    let e = m.install_program(&beta(), &from, &name).unwrap_err();
    cut_at(&e, Op::InstallProgram, 2 * 60, "a program's move");
    asked_within(&m, 2 * 60);
}

fn git() -> Reach {
    Reach::CodeHost(HostName::new("git.example").unwrap())
}

/// The probe's launch keeps its last line, so it is carried that way within
/// its bound; the probe is removed after, as when it fails.
#[test]
fn the_bridge_probe_s_launch_is_cut_at_its_own_bound() {
    let m = Wedged::new(" launch ", 1);
    let e = m.reach(&[git()]).unwrap_err();
    let bound = Duration::from_secs(5 * 60);
    assert!(
        matches!(&e, Fault::NoAnswer { op: Op::Reach, bound: b, sent: Sent::Maybe, .. }
            if *b == bound),
        "{e:?}: {e}"
    );
    assert_eq!(
        e.to_string(),
        format!(
            "cannot start a container from images:alpine/3.22 on the bridge: \
             incus: no answer in {bound:?}, the bound on the bridge probe's launch"
        )
    );
    let hows = m.transport().hows.lock().unwrap();
    let launch = hows.iter().find(|(l, _)| l.contains(" launch ")).unwrap();
    assert_eq!(launch.1, How::RunLastErrorWithin(bound), "{}", launch.0);
    assert!(hows.last().unwrap().0.contains(" delete "), "{hows:?}");
}

/// The adapter's probe gets no answer only at its launch, so the fake
/// world's `Reach` names the launch's bound, as the adapter does, in place
/// of the bound on a question. The words in front are the adapter's own,
/// which the fake does not know.
#[test]
fn the_fake_s_reach_names_the_bridge_probe_s_bound() {
    let m = Wedged::new(" launch ", 1);
    let e = m.reach(&[git()]).unwrap_err();
    let parts = |f: &Fault| match f {
        Fault::NoAnswer {
            op,
            bound,
            sent,
            said,
        } => (*op, *bound, *sent, said.text().to_owned()),
        _ => panic!("{f:?}"),
    };
    assert_eq!(parts(&times_out(Op::Reach)), parts(&e));
}
