//! What `doctor` says of each factory's machine against its size, on the
//! example settings: acme-web, size small, 4 CPUs and 16 GiB, with the
//! machines in the machine port's fake world.

use std::cell::RefCell;
use std::io;
use std::path::Path;

use industry_host::{extra_milestones, sizes};
use provision::Output;
use provision::create::{Runner, SLICE_MEMORY_MAX};
use provision::{
    Call, CpuLimit, Ended, FakeMachines, Fault, GuestCommand, GuestPath, Limits, MachineName,
    Machines, MemoryLimit, Op, Presence, Ran, Said, Service, Size, Target, Times, Who, odd,
    times_out,
};

/// The machines in a fake world; a command on the host is kept, and
/// answered with exit 0 and nothing printed.
#[derive(Default)]
struct Fake {
    port: FakeMachines,
    host: RefCell<Vec<String>>,
}

fn acme() -> Target {
    Target::Factory(MachineName::new("acme-web").unwrap())
}

fn workshop() -> Target {
    Target::Service(Service::Workshop)
}

fn slice() -> GuestCommand {
    GuestCommand::new("systemctl", &SLICE_MEMORY_MAX).unwrap()
}

/// `stdout` from the slice's question.
fn slice_says(f: &Fake, stdout: &str) {
    f.port.answer(
        &acme(),
        &Who::Root,
        &slice(),
        &[Ran {
            ended: Ended::Exit(0),
            stdout: stdout.as_bytes().to_vec(),
            said: String::new(),
        }],
    );
}

impl Fake {
    /// A running machine at its size whose systemd sees it.
    fn sized() -> Fake {
        let f = Fake::default();
        f.port
            .machine(&acme(), Presence::Running)
            .sized(&acme(), Size::new(4, 16 * 1024).unwrap());
        slice_says(&f, "12884901888\n");
        f
    }
}

impl Runner for Fake {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.port
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.host
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

fn example() -> settings::Settings {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = testing::TestDir::new("host-check-example");
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::copy_example(&root, &dir, settings::adapter_cert_set);
    let s = settings::load(&dir).unwrap();
    std::mem::forget(dir);
    s
}

fn check(f: &Fake) -> (Vec<String>, Vec<String>) {
    let mut said = Vec::new();
    let failed = sizes(f, &example(), &mut |l: &str| said.push(l.to_owned()));
    (failed, said)
}

#[test]
fn a_machine_at_its_size_passes() {
    let f = Fake::sized();
    let (failed, _) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    // The doctor changes nothing: it reads, and asks the slice.
    let calls = f.port.calls();
    assert!(
        calls
            .iter()
            .all(|c| c.is_read() || matches!(c, Call::Exec(_, run, _) if run.cmd == slice())),
        "{calls:?}"
    );
    assert!(f.host.borrow().is_empty(), "{:?}", f.host.borrow());
}

#[test]
fn limits_behind_the_size_are_reported_with_the_fix() {
    let f = Fake::sized();
    f.port.limited(
        &acme(),
        Limits {
            cpu: CpuLimit::Count(2),
            memory: MemoryLimit::Bytes(8 << 30),
        },
    );
    let (failed, _) = check(&f);
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert!(failed[0].contains("limits.cpu is \"2\""), "{failed:?}");
    assert!(
        failed[1].contains("limits.memory is \"8GiB\""),
        "{failed:?}"
    );
    assert!(
        failed
            .iter()
            .all(|l| l.starts_with("acme-web: ")
                && l.ends_with("sudo industry factory create acme-web")),
        "{failed:?}"
    );
}

/// The cycles the machine's copy of instance.env runs, below its size's,
/// are named: they follow at the next create.
#[test]
fn cycles_behind_the_size_are_reported() {
    let f = Fake::sized();
    let size = example().factories["acme-web"].limits.concurrency;
    let path = GuestPath::new(&format!(
        "{}/instance.env",
        provision::create::instance_on_machine("tehas")
    ))
    .unwrap();
    f.port.file(
        &acme(),
        &path,
        format!("TEHAS_MAX_CYCLES={}\n", size - 1).as_bytes(),
    );
    let (failed, _) = check(&f);
    if size > 1 {
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(failed[0].contains("cycles at once"), "{failed:?}");
    }
    f.port.file(
        &acme(),
        &path,
        format!("TEHAS_MAX_CYCLES={size}\n").as_bytes(),
    );
    assert!(check(&f).0.is_empty());
}

/// The factories' sizes against the host, less its 2 CPUs and 8 GiB: a note
/// for each that does not fit.
#[test]
fn sizes_beyond_the_host_are_noted() {
    let s = example();
    let cycles: u32 = s.factories.values().map(|f| f.limits.concurrency).sum();
    let memory: u32 = s.factories.values().map(|f| f.limits.memory_gib).sum();
    assert!(industry_host::fits(&s, cycles + 2, memory + 8).is_empty());
    let notes = industry_host::fits(&s, cycles + 1, memory + 7);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes[0].contains(&format!("up to {cycles} cycles")),
        "{notes:?}"
    );
    assert!(
        notes[1].contains(&format!("{memory} GiB together")),
        "{notes:?}"
    );
}

#[test]
fn a_slice_behind_the_size_is_reported() {
    // The slice still at 75% of the 8 GiB the machine was made with.
    let f = Fake::sized();
    slice_says(&f, "6442450944\n");
    let (failed, _) = check(&f);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(
        failed[0].contains("tehas.slice") && failed[0].contains("6.0 GiB"),
        "{failed:?}"
    );
}

#[test]
fn a_machine_not_made_or_stopped_is_said_not_failed() {
    let no_machine = ["acme-web: no machine yet; its size is not checked"];
    let f = Fake::sized();
    f.port.machine(&acme(), Presence::Missing);
    let (failed, said) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(said, no_machine, "{said:?}");
    // A host that cannot be asked fails the doctor: whether a machine is
    // there is the strict read's answer, never a machine not made.
    let f = Fake::sized();
    f.port.fail(Op::State, Times::Always, times_out(Op::State));
    let (failed, said) = check(&f);
    assert_eq!(failed, ["acme-web: incus: no answer in 25s"], "{failed:?}");
    assert!(said.is_empty(), "{said:?}");

    // Stopped, or in a state that does not read: its limits are checked,
    // its slice is not.
    let stopped = ["acme-web: the machine is stopped; its slice is not checked"];
    let f = Fake::sized();
    f.port.machine(&acme(), Presence::Stopped);
    let (failed, said) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(said, stopped, "{said:?}");
    // In a status that is neither: said by its word.
    let f = Fake::sized();
    f.port.in_status(&acme(), "Frozen");
    let (failed, said) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(
        said,
        ["acme-web: the machine is not running (Frozen); its slice is not checked"],
        "{said:?}"
    );
    assert!(f.port.calls().contains(&Call::Limits(acme())));
    assert!(f.port.never(|c| matches!(c, Call::Exec(..))));
}

/// A state that does not read is the host's answer, not a machine not made:
/// the doctor fails.
#[test]
fn a_state_that_does_not_read_fails() {
    let f = Fake::sized();
    f.port.fail(Op::State, Times::Always, odd(Op::State, "{"));
    let (failed, said) = check(&f);
    assert_eq!(failed, ["acme-web: \"{\" does not read"], "{failed:?}");
    assert!(said.is_empty(), "{said:?}");
}

/// The state says the machine is not there and the host's list says it is:
/// nothing is guessed from the pair, and the doctor fails.
#[test]
fn a_state_and_a_list_that_disagree_fail() {
    let f = Fake::sized();
    f.port
        .machine(&acme(), Presence::Missing)
        .exists_as(&acme(), Ok(true));
    let (failed, said) = check(&f);
    assert_eq!(
        failed,
        ["acme-web: its state says it is not there and the host's list says it is"],
        "{failed:?}"
    );
    assert!(said.is_empty(), "{said:?}");
}

/// A running machine whose slice cannot be asked fails, never passes.
#[test]
fn a_running_machine_whose_slice_cannot_be_asked_fails() {
    let f = Fake::sized();
    f.port.fail(
        Op::Exec,
        Times::Always,
        Fault::NotRunning(Said::new("Error: Instance is not running")),
    );
    let (failed, _) = check(&f);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(
        failed[0].starts_with("acme-web: read tehas.slice: Error: Instance is not running"),
        "{failed:?}"
    );
}

/// A factory name no machine can have fails the doctor.
#[test]
fn a_name_no_machine_can_have_fails() {
    let f = Fake::sized();
    let mut s = example();
    let acme = s.factories["acme-web"].clone();
    s.factories.insert("Acme".to_owned(), acme);
    let mut said = Vec::new();
    let failed = sizes(&f, &s, &mut |l: &str| said.push(l.to_owned()));
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].starts_with("Acme: "), "{failed:?}");
    assert!(!said.iter().any(|l| l.starts_with("Acme")), "{said:?}");
}

#[test]
fn a_limit_that_cannot_be_read_fails() {
    let f = Fake::sized();
    f.port.fail(Op::Size, Times::Always, times_out(Op::Size));
    let (failed, _) = check(&f);
    assert_eq!(failed, ["acme-web: incus: no answer in 25s"], "{failed:?}");
}

/// The example's acme-web with its tickets managed, so industry keeps its
/// milestones.
fn managed() -> settings::Settings {
    let mut s = example();
    s.factories.get_mut("acme-web").unwrap().tickets = Some(settings::Tickets::Managed);
    s
}

fn extra() -> GuestPath {
    GuestPath::new("/var/lib/industry-workshop/milestones/acme-web.extra").unwrap()
}

/// The workshop's container, running, with `text` in acme-web's extra
/// milestones file.
fn with_extra(text: &str) -> Fake {
    let f = Fake::default();
    f.port
        .machine(&workshop(), Presence::Running)
        .file(&workshop(), &extra(), text.as_bytes());
    f
}

#[test]
fn doctor_names_each_extra_milestone_as_a_note() {
    let f = with_extra("0.11 Ruskea Ilves\n0.12 Ripeä Karhu\n");
    let mut said = Vec::new();
    extra_milestones(&f, &managed(), &mut |l: &str| said.push(l.to_owned()));
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].starts_with(
            "acme-web: milestone \"0.11 Ruskea Ilves\" sits between next and the backlog"
        ),
        "{said:?}"
    );
    assert!(said[1].contains("0.12 Ripeä Karhu"), "{said:?}");
    assert_eq!(f.port.calls(), [Call::Read(workshop(), extra())]);
}

#[test]
fn doctor_says_nothing_of_milestones_it_cannot_read_or_does_not_keep() {
    // None, the file is not there, the container is stopped, or the host
    // cannot be asked.
    let empty = with_extra("");
    let missing = Fake::default();
    missing.port.machine(&workshop(), Presence::Running);
    let stopped = with_extra("0.11 Ruskea Ilves\n");
    stopped.port.machine(&workshop(), Presence::Stopped);
    let broken = with_extra("0.11 Ruskea Ilves\n");
    broken
        .port
        .fail(Op::Read, Times::Always, times_out(Op::Read));
    for f in [empty, missing, stopped, broken] {
        let mut said = Vec::new();
        extra_milestones(&f, &managed(), &mut |l: &str| said.push(l.to_owned()));
        assert!(said.is_empty(), "{said:?}");
    }
    // Milestones kept by hand, or tickets by labels: nothing is asked.
    let mut by_hand = managed();
    by_hand.factories.get_mut("acme-web").unwrap().milestones = Some(settings::Milestones::Hand);
    for s in [by_hand, example()] {
        let f = with_extra("0.11 Ruskea Ilves\n");
        extra_milestones(&f, &s, &mut |_: &str| panic!("said something"));
        assert!(f.port.calls().is_empty());
    }
}
