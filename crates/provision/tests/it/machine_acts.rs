//! The step acts a service's container takes on the machine port: a
//! launch from a whole spec, a device set and probed, a file put from its
//! body and a program put in place, each on the container the step names.

use std::io;
use std::net::Ipv4Addr;
use std::path::Path;

use provision::Output;
use provision::create::{MachineAct, Runner, Step, run_steps};
use provision::{
    Call, FakeMachines, Image, Kind, MachineSpec, MachineState, Machines, Mode, Nic, Owner,
    Presence, ProgramName, PutFile, Secret, Service, Size, Target, UserName,
};

/// No host command runs here: every step is on the port.
pub(crate) struct Port(pub(crate) FakeMachines);

impl Runner for Port {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.0
    }

    fn ask(&self, program: &str, _: &[String]) -> io::Result<Output> {
        panic!("{program} asked on the host")
    }

    fn run(&self, program: &str, _: &[String]) -> io::Result<Output> {
        panic!("{program} run on the host")
    }
}

const ON: &str = "obeya";

fn obeya() -> Target {
    Target::Service(Service::Obeya)
}

const ISOLATED: Nic = Nic {
    port_isolated: true,
    ipv4: None,
    ipv4_filtered: false,
};

const PINNED: Nic = Nic {
    port_isolated: true,
    ipv4: Some(Ipv4Addr::new(192, 0, 2, 5)),
    ipv4_filtered: true,
};

fn run(p: &Port, steps: &[Step]) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let done = run_steps(p, steps, &mut |l: &str| said.push(l.to_owned()));
    (done, said)
}

fn spec() -> MachineSpec {
    MachineSpec {
        image: Image::new("images:ubuntu/24.04").unwrap(),
        size: Size::new(1, 1024).unwrap(),
        apparmor: Some("signal (send) peer=**,".to_owned()),
        nic: PINNED,
        kind: Kind::Service,
    }
}

#[test]
fn a_service_container_is_launched_from_its_spec_once() {
    let p = Port(FakeMachines::new());
    let make = [Step::machine(
        "make the container obeya",
        ON,
        MachineAct::Launch(spec()),
    )];
    assert_eq!(
        run(&p, &make),
        (Ok(()), vec!["make the container obeya".to_owned()])
    );
    assert_eq!(p.0.calls(), [Call::Launch(obeya(), spec())]);
    assert_eq!(
        run(&p, &make),
        (
            Ok(()),
            vec!["make the container obeya: already done".to_owned()]
        )
    );
}

#[test]
fn a_device_is_set_unless_it_has_the_settings_already() {
    let p = Port(FakeMachines::new());
    p.0.machine(&obeya(), Presence::Running);
    let steps = [
        Step::machine("own device", ON, MachineAct::SetNic(ISOLATED)).unless_nic(ON, None),
        Step::machine("isolate it", ON, MachineAct::SetNic(ISOLATED))
            .unless_nic(ON, Some(ISOLATED)),
        Step::machine("pin it", ON, MachineAct::SetNic(PINNED)).unless_nic(ON, Some(PINNED)),
    ];
    let (done, said) = run(&p, &steps);
    assert_eq!(done, Ok(()));
    assert_eq!(said, ["own device", "isolate it: already done", "pin it"]);
    assert!(p.0.calls().contains(&Call::SetNic(obeya(), PINNED)));
    let (_, said) = run(&p, &steps);
    assert_eq!(
        said,
        [
            "own device: already done",
            "isolate it: already done",
            "pin it: already done"
        ]
    );
}

#[test]
fn a_file_is_put_from_its_body_which_no_step_shows() {
    let p = Port(FakeMachines::new());
    p.0.machine(&obeya(), Presence::Running);
    let to = PutFile {
        alone: false,
        path: provision::GuestPath::new("/etc/tehas-obeya/key.env").unwrap(),
        owner: Owner::Group(UserName::new("obeya").unwrap()),
        mode: Mode::new(0o640).unwrap(),
    };
    let step = Step::machine(
        "write the key",
        ON,
        MachineAct::Put {
            to: to.clone(),
            body: Secret::new("KEY=a-secret\n"),
        },
    );
    assert!(!format!("{step:?}").contains("a-secret"), "{step:?}");
    assert_eq!(run(&p, &[step]), (Ok(()), vec!["write the key".to_owned()]));
    assert_eq!(p.0.calls(), [Call::Put(obeya(), to.clone(), 13)]);
    assert_eq!(
        p.0.bodies(),
        [(obeya(), to.path, b"KEY=a-secret\n".to_vec())]
    );
}

#[test]
fn a_program_is_put_in_place_and_said_as_two_steps() {
    let dir = testing::TestDir::new("provision-machine-acts");
    let from = dir.join("tehas-obeya");
    std::fs::write(&from, "the program").unwrap();
    let p = Port(FakeMachines::new());
    p.0.machine(&obeya(), Presence::Running);
    let from = provision::HostPath::new(Path::new(&from)).unwrap();
    let name = ProgramName::new("tehas-obeya").unwrap();
    let step = Step::machine(
        "push tehas-obeya",
        ON,
        MachineAct::InstallProgram {
            from: from.clone(),
            name: name.clone(),
        },
    );
    assert_eq!(
        run(&p, &[step]),
        (
            Ok(()),
            vec![
                "push tehas-obeya".to_owned(),
                "put tehas-obeya in place".to_owned()
            ]
        )
    );
    assert_eq!(p.0.calls(), [Call::InstallProgram(obeya(), from, name)]);
}

#[test]
fn a_put_on_a_container_that_is_not_there_fails_in_the_step_s_words() {
    let p = Port(FakeMachines::new());
    let step = Step::machine(
        "write the key",
        ON,
        MachineAct::Put {
            to: PutFile {
                alone: false,
                path: provision::GuestPath::new("/k").unwrap(),
                owner: Owner::Root,
                mode: Mode::new(0o600).unwrap(),
            },
            body: Secret::new("k"),
        },
    );
    let (done, _) = run(&p, &[step]);
    assert_eq!(done, Err("write the key: obeya: not found".to_owned()));
}

/// A machine that lost its card and was started by hand is stopped before its
/// card is put back: running, it would get the profile's at once (#3224).
#[test]
fn a_running_machine_stops_before_its_card_is_put_back() {
    let p = Port(FakeMachines::new());
    p.0.machine(&obeya(), Presence::Running);
    p.0.unplug(&obeya()).unwrap();
    let from = p.0.calls().len();
    run(&p, &[plug_in()]).0.unwrap();
    let t = obeya();
    let changed = |from: usize| {
        let mut calls = p.0.calls().split_off(from);
        calls.retain(|c| !matches!(c, Call::Nic(_) | Call::State(_)));
        calls
    };
    assert_eq!(
        changed(from),
        [
            Call::StopHard(t.clone()),
            Call::PlugIn(t.clone()),
            Call::SetNic(t.clone(), PINNED)
        ]
    );
    assert_eq!(p.0.state(&t), Ok(Presence::Stopped));
    assert_eq!(p.0.nic(&t), Ok(Some(PINNED)));

    // One that is stopped already is not told to stop again.
    p.0.unplug(&t).unwrap();
    let from = p.0.calls().len();
    run(&p, &[plug_in()]).0.unwrap();
    assert_eq!(
        changed(from),
        [Call::PlugIn(t.clone()), Call::SetNic(t, PINNED)]
    );
}

/// One that has its card is left running, and so is one whose card can't be
/// read: a question the host did not answer stops nothing.
#[test]
fn a_machine_with_its_card_or_an_unread_one_runs_on() {
    use provision::{Op, Times, times_out};
    let p = Port(FakeMachines::new());
    let t = obeya();
    p.0.machine(&t, Presence::Running);
    p.0.set_nic(&t, &PINNED).unwrap();
    run(&p, &[plug_in()]).0.unwrap();
    assert_eq!(p.0.state(&t), Ok(Presence::Running));
    p.0.fail(Op::Nic, Times::Always, times_out(Op::Nic));
    run(&p, &[plug_in()]).0.unwrap_err();
    assert_eq!(p.0.state(&t), Ok(Presence::Running));
}

fn plug_in() -> Step {
    Step::machine("fix its address", ON, MachineAct::PlugIn(PINNED))
}
