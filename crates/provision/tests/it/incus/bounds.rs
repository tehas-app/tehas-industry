//! Each Incus write that ran on the runner's flat bound has a bound of its
//! own. The transport here never answers the line under test: it ends it at
//! the bound it was given, as `Local` does, so no test waits. Every other
//! line answers at once. Where an operation has one such write, the fake
//! world's `times_out` says the same fault, so a test on the fake sees what
//! the adapter says.

use std::io;
use std::sync::Mutex;
use std::time::Duration;

use provision::backend::Output;
use provision::{
    BridgeProbe, Fault, GuestFile, GuestPath, HostPath, How, IncusMachines, Kind, Line,
    MachineName, MachineSpec, Machines, Nic, Op, ProgramName, Reach, Sent, Size, Target, Transport,
    times_out,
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
        })
    }
}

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

/// The fault of a write cut at its own bound: it names the operation and
/// the bound, and says the write may have happened.
fn cut_at(e: &Fault, op: Op, secs: u64) {
    let bound = Duration::from_secs(secs);
    assert!(
        matches!(e, Fault::NoAnswer { op: o, bound: b, sent: Sent::Maybe, .. }
            if *o == op && *b == bound),
        "{e:?}: {e}"
    );
    assert_eq!(e.to_string(), format!("incus: no answer in {bound:?}"));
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
    cut_at(&e, Op::Launch, 30 * 60);
    asked_within(&m, 30 * 60);
    as_the_fake_says(&e, Op::Launch);
}

#[test]
fn a_resize_is_cut_at_its_own_bound() {
    let m = Wedged::new("limits.cpu=", 0);
    let e = m.resize(&beta(), Size::new(2, 4096).unwrap()).unwrap_err();
    cut_at(&e, Op::Resize, 2 * 60);
    asked_within(&m, 2 * 60);
    as_the_fake_says(&e, Op::Resize);
}

#[test]
fn a_device_override_is_cut_at_its_own_bound() {
    // The machine has no device of its own, so it is overridden first.
    let m = Wedged::new(" device override ", 1);
    let e = m.set_nic(&beta(), &nic()).unwrap_err();
    cut_at(&e, Op::SetNic, 2 * 60);
    asked_within(&m, 2 * 60);
    as_the_fake_says(&e, Op::SetNic);
}

#[test]
fn a_device_setting_is_cut_at_its_own_bound() {
    let m = Wedged::new(" device set ", 0);
    let e = m.set_nic(&beta(), &nic()).unwrap_err();
    cut_at(&e, Op::SetNic, 2 * 60);
    asked_within(&m, 2 * 60);
    as_the_fake_says(&e, Op::SetNic);
}

#[test]
fn a_push_is_cut_at_its_own_bound() {
    let m = Wedged::new(" file push ", 0);
    let from = HostPath::new(std::path::Path::new("/tmp/release")).unwrap();
    let to = GuestFile {
        path: GuestPath::new("/var/tmp/").unwrap(),
        owner: None,
        mode: None,
    };
    let e = m.push(&beta(), &from, &to, true).unwrap_err();
    // PUSH_BOUND is the 30 min the runner's flat bound gave it.
    cut_at(&e, Op::Push, 30 * 60);
    asked_within(&m, 30 * 60);
    as_the_fake_says(&e, Op::Push);
}

#[test]
fn a_program_s_push_is_cut_at_its_own_bound() {
    let m = Wedged::new(" file push ", 0);
    let from = HostPath::new(std::path::Path::new("/tmp/bin/gateway")).unwrap();
    let name = ProgramName::new("gateway").unwrap();
    let e = m.install_program(&beta(), &from, &name).unwrap_err();
    cut_at(&e, Op::InstallProgram, 5 * 60);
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
    cut_at(&e, Op::InstallProgram, 2 * 60);
    asked_within(&m, 2 * 60);
}

/// The probe's launch keeps its last line, so it is carried that way within
/// its bound; the probe is removed after, as when it fails.
#[test]
fn the_bridge_probe_s_launch_is_cut_at_its_own_bound() {
    let m = Wedged::new(" launch ", 1);
    let e = m.reach(&[Reach::GitHub]).unwrap_err();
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
             incus: no answer in {bound:?}"
        )
    );
    let hows = m.transport().hows.lock().unwrap();
    let launch = hows.iter().find(|(l, _)| l.contains(" launch ")).unwrap();
    assert_eq!(launch.1, How::RunLastErrorWithin(bound), "{}", launch.0);
    assert!(hows.last().unwrap().0.contains(" delete "), "{hows:?}");
}
