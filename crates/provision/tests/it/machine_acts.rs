//! The step acts a service's container takes on the machine port: a
//! launch from a whole spec, a device set and probed, a file put from its
//! body and a program put in place, each on the container the step names.

use std::io;
use std::net::Ipv4Addr;
use std::path::Path;

use provision::backend::Output;
use provision::create::{MachineAct, Runner, Step, run_steps};
use provision::{
    Call, FakeMachines, Image, Kind, MachineSpec, Machines, Mode, Nic, Owner, Presence,
    ProgramName, PutFile, Secret, Service, Size, Target, UserName,
};

/// No host command runs here: every step is on the port.
struct Port(FakeMachines);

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

const ON: &str = "wizard";

fn wizard() -> Target {
    Target::Service(Service::Wizard)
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
        "make the container wizard",
        ON,
        MachineAct::Launch(spec()),
    )];
    assert_eq!(
        run(&p, &make),
        (Ok(()), vec!["make the container wizard".to_owned()])
    );
    assert_eq!(p.0.calls(), [Call::Launch(wizard(), spec())]);
    assert_eq!(
        run(&p, &make),
        (
            Ok(()),
            vec!["make the container wizard: already done".to_owned()]
        )
    );
}

#[test]
fn a_device_is_set_unless_it_has_the_settings_already() {
    let p = Port(FakeMachines::new());
    p.0.machine(&wizard(), Presence::Running);
    let steps = [
        Step::machine("own device", ON, MachineAct::SetNic(ISOLATED)).unless_nic(ON, None),
        Step::machine("isolate it", ON, MachineAct::SetNic(ISOLATED))
            .unless_nic(ON, Some(ISOLATED)),
        Step::machine("pin it", ON, MachineAct::SetNic(PINNED)).unless_nic(ON, Some(PINNED)),
    ];
    let (done, said) = run(&p, &steps);
    assert_eq!(done, Ok(()));
    assert_eq!(said, ["own device", "isolate it: already done", "pin it"]);
    assert!(p.0.calls().contains(&Call::SetNic(wizard(), PINNED)));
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
    p.0.machine(&wizard(), Presence::Running);
    let to = PutFile {
        path: provision::GuestPath::new("/etc/industry-wizard/key.env").unwrap(),
        owner: Owner::Group(UserName::new("wizard").unwrap()),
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
    assert_eq!(p.0.calls(), [Call::Put(wizard(), to.clone(), 13)]);
    assert_eq!(
        p.0.bodies(),
        [(wizard(), to.path, b"KEY=a-secret\n".to_vec())]
    );
}

#[test]
fn a_program_is_put_in_place_and_said_as_two_steps() {
    let dir = testing::TestDir::new("provision-machine-acts");
    let from = dir.join("industry-wizard");
    std::fs::write(&from, "the program").unwrap();
    let p = Port(FakeMachines::new());
    p.0.machine(&wizard(), Presence::Running);
    let from = provision::HostPath::new(Path::new(&from)).unwrap();
    let name = ProgramName::new("industry-wizard").unwrap();
    let step = Step::machine(
        "push industry-wizard",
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
                "push industry-wizard".to_owned(),
                "put industry-wizard in place".to_owned()
            ]
        )
    );
    assert_eq!(p.0.calls(), [Call::InstallProgram(wizard(), from, name)]);
}

#[test]
fn a_put_on_a_container_that_is_not_there_fails_in_the_step_s_words() {
    let p = Port(FakeMachines::new());
    let step = Step::machine(
        "write the key",
        ON,
        MachineAct::Put {
            to: PutFile {
                path: provision::GuestPath::new("/k").unwrap(),
                owner: Owner::Root,
                mode: Mode::new(0o600).unwrap(),
            },
            body: Secret::new("k"),
        },
    );
    let (done, _) = run(&p, &[step]);
    assert_eq!(done, Err("write the key: wizard: not found".to_owned()));
}
