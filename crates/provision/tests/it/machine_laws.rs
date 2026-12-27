//! The laws of the machine port, one suite that every implementation keeps:
//! the fake world here, and the Incus adapter over recorded samples in
//! `incus::laws`. A scene arms each implementation's world the same way.

use std::time::Duration;

use provision::{
    BootStep, Call, Ended, FakeMachines, Fault, Force, GuestCommand, GuestPath, Image, Kind,
    LostAs, MachineName, MachineSpec, MachineState, Machines, Mode, Nic, Note, Op, OwnNic, Owner,
    Presence, PutFile, Ran, Refusal, Run, Said, Secret, Sent, Service, Size, Status, Target, Times,
    UserName, Who, odd, refuses, times_out,
};

/// What a law needs the world to hold before it asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// No machine `a`.
    Unknown,
    /// `a` runs.
    Running,
    /// `a` is stopped.
    Stopped,
    /// `a` runs, and a write of its hold note gets no answer.
    NoteWriteTimesOut,
    /// The host's machine tools cannot be reached.
    Unreachable,
    /// The state query answers `Error: Project not found`: a "not found"
    /// that is not the machine's own absence.
    ProjectNotFound,
}

/// An implementation of the port, armed for a scene.
pub trait Arm: Machines + Sized {
    fn arm(scene: Scene) -> Self;
    /// Nothing reached the machine: no write was carried out.
    fn untouched(&self) -> bool;
    /// No record of the calls holds `needle`.
    fn never_holds(&self, needle: &[u8]) -> bool;
    /// Fails the law when it asked anything its world could not answer, so
    /// a law cannot pass on an answer that was never there.
    fn settle(&self);
}

/// `law` on a world armed for `scene`, settled after.
fn on<A: Arm>(scene: Scene, law: impl FnOnce(&A)) {
    let m = A::arm(scene);
    law(&m);
    m.settle();
}

pub fn a() -> Target {
    Target::Factory(name())
}

fn name() -> MachineName {
    MachineName::new("a").unwrap()
}

pub fn spec() -> MachineSpec {
    MachineSpec {
        image: Image::new("images:debian/13").unwrap(),
        size: Size::new(4, 8192).unwrap(),
        apparmor: None,
        nic: Nic {
            port_isolated: true,
            ipv4: None,
            ipv4_filtered: false,
        },
        kind: Kind::Factory,
    }
}

pub fn cmd(program: &str, args: &[&str]) -> GuestCommand {
    GuestCommand::new(program, args).unwrap()
}

pub fn root(c: GuestCommand) -> Run {
    Run::new(Who::Root, c, Duration::from_secs(25))
}

pub const BODY: &str = "a secret line\n";

pub fn secret_file() -> PutFile {
    PutFile {
        alone: false,
        path: GuestPath::new("/home/tehas/.config/x").unwrap(),
        owner: Owner::User(UserName::new("tehas").unwrap()),
        mode: Mode::new(0o600).unwrap(),
    }
}

/// Every law, on one implementation.
pub fn keeps_the_laws<A: Arm>() {
    an_unknown_machine_is_missing::<A>();
    exists_says_there_or_fails::<A>();
    a_foreign_not_found_faults_the_state_reads::<A>();
    a_second_launch_is_refused_and_changes_nothing::<A>();
    exec_needs_a_running_machine::<A>();
    put_then_read_gives_the_bytes_and_hides_them::<A>();
    a_note_round_trips::<A>();
    a_note_of_a_missing_machine_is_not_found::<A>();
    resize_then_size_gives_the_new_size::<A>();
    a_running_machine_is_not_deleted_without_force::<A>();
    a_write_that_timed_out_may_have_happened::<A>();
    nothing_changes_while_unreachable::<A>();
    a_guest_s_exit_is_an_answer::<A>();
}

fn an_unknown_machine_is_missing<A: Arm>() {
    on(Scene::Unknown, |m: &A| {
        assert_eq!(m.state(&a()), Ok(Presence::Missing));
    });
}

/// The strict presence read: an unknown machine is not there, one in any
/// state is, and a host that does not answer is a fault, never "not there".
fn exists_says_there_or_fails<A: Arm>() {
    on(Scene::Unknown, |m: &A| {
        assert_eq!(m.exists(&a()), Ok(false))
    });
    on(Scene::Stopped, |m: &A| assert_eq!(m.exists(&a()), Ok(true)));
    on(Scene::Running, |m: &A| assert_eq!(m.exists(&a()), Ok(true)));
    on(Scene::Unreachable, |m: &A| {
        assert!(matches!(m.exists(&a()), Err(Fault::Unreachable(_))));
    });
}

/// Only the machine's own absence reads as gone: a "not found" that is
/// another thing's, such as a project that is not there, faults both
/// reads and never says Missing.
fn a_foreign_not_found_faults_the_state_reads<A: Arm>() {
    on(Scene::ProjectNotFound, |m: &A| {
        assert!(
            !matches!(m.state(&a()), Ok(Presence::Missing)),
            "a foreign not found is never Missing"
        );
        assert!(matches!(
            m.state(&a()),
            Err(Fault::Refused(Refusal::Invalid, _))
        ));
        assert!(
            !matches!(m.status(&a()), Ok(Status::Missing)),
            "a foreign not found is never Missing"
        );
        assert!(matches!(
            m.status(&a()),
            Err(Fault::Refused(Refusal::Invalid, _))
        ));
    });
}

fn a_second_launch_is_refused_and_changes_nothing<A: Arm>() {
    on(Scene::Running, |m: &A| {
        assert!(matches!(
            m.launch(&a(), &spec()),
            Err(Fault::Refused(Refusal::Exists, _))
        ));
        assert_eq!(m.state(&a()), Ok(Presence::Running));
    });
}

fn exec_needs_a_running_machine<A: Arm>() {
    let run = root(cmd("true", &[]));
    on(Scene::Stopped, |m: &A| {
        assert!(matches!(m.exec(&a(), &run), Err(Fault::NotRunning(_))));
    });
    on(Scene::Unknown, |m: &A| {
        assert!(matches!(m.exec(&a(), &run), Err(Fault::NotFound(_))));
    });
}

fn put_then_read_gives_the_bytes_and_hides_them<A: Arm>() {
    on(Scene::Running, |m: &A| {
        let file = secret_file();
        m.put(&a(), &file, &Secret::new(BODY)).unwrap();
        assert_eq!(m.read(&a(), &file.path), Ok(Some(BODY.as_bytes().to_vec())));
        assert!(m.never_holds(b"a secret line"));
    });
}

fn a_note_round_trips<A: Arm>() {
    on(Scene::Running, |m: &A| {
        assert_eq!(m.note(&name(), Note::Hold), Ok(None));
        m.set_note(&name(), Note::Hold, "x").unwrap();
        assert_eq!(m.note(&name(), Note::Hold), Ok(Some("x".to_owned())));
        m.clear_note(&name(), Note::Hold).unwrap();
        assert_eq!(m.note(&name(), Note::Hold), Ok(None));
    });
}

fn a_note_of_a_missing_machine_is_not_found<A: Arm>() {
    on(Scene::Unknown, |m: &A| {
        assert!(matches!(
            m.note(&name(), Note::Hold),
            Err(Fault::NotFound(_))
        ));
    });
}

fn resize_then_size_gives_the_new_size<A: Arm>() {
    on(Scene::Running, |m: &A| {
        let to = Size::new(4, 8192).unwrap();
        m.resize(&a(), to).unwrap();
        assert_eq!(m.limits(&a()), Ok(provision::Limits::of(to)));
    });
}

fn a_running_machine_is_not_deleted_without_force<A: Arm>() {
    on(Scene::Running, |m: &A| {
        assert!(matches!(
            m.delete(&a(), Force::No),
            Err(Fault::Refused(Refusal::Running, _))
        ));
        assert_eq!(m.state(&a()), Ok(Presence::Running));
    });
}

fn a_write_that_timed_out_may_have_happened<A: Arm>() {
    on(Scene::NoteWriteTimesOut, |m: &A| {
        match m.set_note(&name(), Note::Hold, "x") {
            Err(Fault::NoAnswer { op, sent, .. }) => {
                assert_eq!(op, Op::SetNote);
                assert_eq!(sent, Sent::Maybe);
            }
            other => panic!("{other:?}"),
        }
    });
}

fn nothing_changes_while_unreachable<A: Arm>() {
    on(Scene::Unreachable, |m: &A| {
        assert!(matches!(m.state(&a()), Err(Fault::Unreachable(_))));
        assert!(matches!(
            m.launch(&a(), &spec()),
            Err(Fault::Unreachable(_))
        ));
        assert!(matches!(m.state(&a()), Err(Fault::Unreachable(_))));
        assert!(m.untouched());
    });
}

fn a_guest_s_exit_is_an_answer<A: Arm>() {
    on(Scene::Running, |m: &A| {
        let ran = m.exec(&a(), &root(cmd("sh", &["-c", "exit 3"]))).unwrap();
        assert_eq!(ran.ended, Ended::Exit(3));
        // A guest's own `Error:` line is the guest's, not Incus refusing.
        let ran = m.exec(&a(), &root(cmd("false", &[]))).unwrap();
        assert_eq!(ran.ended, Ended::Exit(1));
    });
}

impl Arm for FakeMachines {
    fn arm(scene: Scene) -> FakeMachines {
        let f = FakeMachines::new();
        match scene {
            Scene::Unknown => {}
            Scene::Running => {
                f.machine(&a(), Presence::Running);
            }
            Scene::Stopped => {
                f.machine(&a(), Presence::Stopped);
            }
            Scene::NoteWriteTimesOut => {
                f.machine(&a(), Presence::Running).fail(
                    Op::SetNote,
                    Times::Always,
                    times_out(Op::SetNote),
                );
            }
            Scene::Unreachable => {
                f.unreachable();
            }
            Scene::ProjectNotFound => {
                // The state query's own words, as the adapter words its
                // fault: a project that is not there, not a machine.
                f.fail(
                    Op::State,
                    Times::Always,
                    Fault::Refused(
                        Refusal::Invalid,
                        Said::about(
                            Some("the machine's state"),
                            "exit 1: Error: Project not found",
                        ),
                    ),
                );
            }
        }
        let exit = |c| Ran {
            ended: Ended::Exit(c),
            stdout: Vec::new(),
            said: String::new(),
        };
        f.answer(&a(), &Who::Root, &cmd("sh", &["-c", "exit 3"]), &[exit(3)]);
        f.answer(&a(), &Who::Root, &cmd("false", &[]), &[exit(1)]);
        f
    }

    fn untouched(&self) -> bool {
        self.presence(&a()) == Presence::Missing
    }

    fn settle(&self) {}

    fn never_holds(&self, needle: &[u8]) -> bool {
        let needle = String::from_utf8_lossy(needle).into_owned();
        !format!("{:?}", self.calls()).contains(&needle)
    }
}

#[test]
fn the_fake_keeps_the_laws() {
    keeps_the_laws::<FakeMachines>();
}

#[test]
fn the_fake_keeps_bodies_apart_from_its_calls() {
    let f = FakeMachines::arm(Scene::Running);
    let body = Secret::new(BODY);
    f.put(&a(), &secret_file(), &body).unwrap();
    assert!(
        f.calls()
            .iter()
            .any(|c| matches!(c, Call::Put(_, _, n) if *n == body.expose().len()))
    );
    assert_eq!(
        f.bodies(),
        [(a(), secret_file().path, BODY.as_bytes().to_vec())]
    );
}

#[test]
fn a_read_only_pass_asks_only_reads() {
    let f = FakeMachines::arm(Scene::Running);
    f.state(&a()).unwrap();
    f.limits(&a()).unwrap();
    f.note(&name(), Note::Drain).unwrap();
    assert!(f.calls().iter().all(Call::is_read));
    f.start(&a()).unwrap();
    assert!(!f.calls().iter().all(Call::is_read));
    assert!(f.never(|c| matches!(c, Call::Delete(..))));
}

#[test]
fn a_failure_is_armed_once_or_after_some_calls() {
    let f = FakeMachines::arm(Scene::Running);
    f.fail(Op::Start, Times::Once, refuses(Refusal::InUse));
    assert!(matches!(
        f.start(&a()),
        Err(Fault::Refused(Refusal::InUse, _))
    ));
    assert_eq!(f.start(&a()), Ok(()));

    let f = FakeMachines::arm(Scene::Running);
    f.fail(Op::State, Times::After(1), odd(Op::State, "Thawing"));
    assert_eq!(f.state(&a()), Ok(Presence::Running));
    assert!(matches!(
        f.state(&a()),
        Err(Fault::Unread { op: Op::State, .. })
    ));
}

#[test]
fn a_launch_that_timed_out_may_have_happened() {
    let f = FakeMachines::new();
    f.fail(Op::Launch, Times::Once, times_out(Op::Launch));
    assert!(matches!(
        f.launch(&a(), &spec()),
        Err(Fault::NoAnswer {
            sent: Sent::Maybe,
            ..
        })
    ));
    assert_eq!(f.presence(&a()), Presence::Missing);
}

#[test]
fn a_write_can_happen_and_lose_its_answer() {
    let f = FakeMachines::arm(Scene::Running);
    f.lose_answer(Op::SetNote, Times::Once, LostAs::NoAnswer);
    assert!(matches!(
        f.set_note(&name(), Note::Hold, "x"),
        Err(Fault::NoAnswer {
            sent: Sent::Maybe,
            ..
        })
    ));
    assert_eq!(f.note(&name(), Note::Hold), Ok(Some("x".to_owned())));

    f.lose_answer(Op::ClearNote, Times::Once, LostAs::Lost);
    assert!(matches!(
        f.clear_note(&name(), Note::Hold),
        Err(Fault::Lost {
            sent: Sent::Maybe,
            ..
        })
    ));
    assert_eq!(f.note(&name(), Note::Hold), Ok(None));
    // A read that loses its answer changed nothing.
    f.lose_answer(Op::State, Times::Once, LostAs::NoAnswer);
    assert!(matches!(
        f.state(&a()),
        Err(Fault::NoAnswer { sent: Sent::No, .. })
    ));
}

#[test]
fn a_boot_is_scripted() {
    let f = FakeMachines::arm(Scene::Running);
    let limit = Duration::from_secs(300);
    f.boots(&a(), &[BootStep::Waiting, BootStep::Degraded]);
    let mut seen = Vec::new();
    assert_eq!(
        f.wait_booted(&a(), limit, &mut |s| seen.push(s.to_owned())),
        Ok(provision::Boot::Degraded)
    );
    assert_eq!(seen, ["waiting"], "each state is said once");
    f.boots(&a(), &[BootStep::Waiting, BootStep::Waiting]);
    assert!(matches!(
        f.wait_booted(&a(), limit, &mut |_| {}),
        Err(Fault::NoAnswer {
            op: Op::WaitBooted,
            ..
        })
    ));
}

#[test]
fn a_machine_is_found_by_its_name() {
    // The kind too, which two targets are not compared by.
    assert!(matches!(
        Target::of(Service::Workshop.name()),
        Ok(Target::Service(Service::Workshop))
    ));
    assert!(matches!(
        Target::of(Service::Obeya.name()),
        Ok(Target::Service(Service::Obeya))
    ));
    assert!(matches!(
        Target::of("acme-web"),
        Ok(Target::Factory(m)) if m == MachineName::new("acme-web").unwrap()
    ));
    assert!(Target::of("Acme").is_err());
    assert_eq!(Service::named("concierge"), None);
    // One the settings register is found by its entry alone.
    assert_eq!(Service::named("sample"), None);
}

/// A step carries its machine's name, and a question asks the service: for an
/// annex the settings register both reach the one machine of that name
/// (#3224).
#[test]
fn an_annex_container_is_one_machine_however_it_is_named() {
    let entry = settings::view::annex::Spec {
        name: "sample",
        plant: settings::view::annex::Plant::Own,
        ..settings::view::annex::OBEYA
    };
    let asked = Target::Service(Service::annex(&entry).unwrap());
    let stepped = Target::of("sample").unwrap();
    assert_eq!(asked, stepped);
    assert_eq!(asked.cmp(&stepped), std::cmp::Ordering::Equal);
    assert_ne!(asked, Target::of("sample-two").unwrap());
    // The two containers industry's code names are no such annex's.
    for name in [Service::Workshop.name(), Service::Obeya.name()] {
        assert_eq!(
            Service::annex(&settings::view::annex::Spec { name, ..entry }),
            None
        );
    }
    let f = FakeMachines::arm(Scene::Unknown);
    f.launch(&stepped, &spec()).unwrap();
    assert_eq!(f.exists(&asked), Ok(true));
}

#[test]
fn a_device_covers_the_settings_it_has() {
    let at = Some(std::net::Ipv4Addr::new(192, 0, 2, 5));
    let isolated = Nic {
        port_isolated: true,
        ipv4: None,
        ipv4_filtered: false,
    };
    let pinned = Nic {
        ipv4: at,
        ipv4_filtered: true,
        ..isolated
    };
    assert!(pinned.covers(&isolated));
    assert!(pinned.covers(&pinned));
    assert!(!isolated.covers(&pinned), "no address, no filter");
    let open = Nic {
        port_isolated: false,
        ..pinned
    };
    assert!(!open.covers(&isolated));
    let elsewhere = Nic {
        ipv4: Some(std::net::Ipv4Addr::new(192, 0, 2, 6)),
        ..pinned
    };
    assert!(!elsewhere.covers(&pinned));
}

#[test]
fn a_service_container_is_named_by_its_owner() {
    assert_eq!(Target::Service(Service::Workshop).name(), "workshop");
    assert_eq!(
        Fault::Refused(Refusal::Invalid, Said::new("one\ntwo")).to_string(),
        "one"
    );
}

/// A device set writes isolation always, and an address and the filter
/// only when given, over what the device has: as `device set` does.
#[test]
fn a_device_set_keeps_what_it_does_not_name() {
    let f = FakeMachines::new();
    f.machine(&a(), Presence::Running);
    let at = Some(std::net::Ipv4Addr::new(192, 0, 2, 5));
    let pinned = Nic {
        port_isolated: true,
        ipv4: at,
        ipv4_filtered: true,
    };
    let isolated = Nic {
        port_isolated: true,
        ipv4: None,
        ipv4_filtered: false,
    };
    assert_eq!(f.set_nic(&a(), &pinned), Ok(OwnNic::Made));
    assert_eq!(f.set_nic(&a(), &isolated), Ok(OwnNic::Had));
    assert_eq!(f.nic(&a()), Ok(Some(pinned)), "the address and filter stay");
    let open = Nic {
        port_isolated: false,
        ..isolated
    };
    f.set_nic(&a(), &open).unwrap();
    assert_eq!(
        f.nic(&a()),
        Ok(Some(Nic {
            port_isolated: false,
            ..pinned
        })),
        "isolation is always written"
    );
}
