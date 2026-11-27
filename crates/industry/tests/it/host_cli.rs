//! The host's commands as the binary keeps them (`host::cli`): who is root,
//! and the factory commands a host runs, which must be the one list of
//! `ops`. The commands themselves have tests of their own, and the two
//! gates in front of `industry upgrade` run here on a fake machine.

use std::io;
use std::path::Path;
use std::process::ExitCode;

use industry::host::cli::{factory_ops, host_secrets_refused_on, is_root, upgrade_gated};
use industry_host::ops::Op;
use provision::backend::Output;
use provision::create::Runner;
use provision::layout::Layout;
use provision::layout::answers::{self, Answers};
use provision::{FakeMachines, Machines, Presence, Target};
use testing::TestDir;
use testing::fake_host::{self, Reply};

#[test]
fn not_root_is_seen_in_proc_status() {
    assert!(is_root("Name:\tindustry\nUid:\t0\t0\t0\t0\n"));
    assert!(!is_root("Name:\tx\nUid:\t1000\t1000\t1000\t1000\n"));
    assert!(!is_root("garbage"));
}

#[test]
fn the_host_runs_exactly_the_commands_the_command_parses() {
    // The host's set is the list, not a copy of it: a name added to Op is a
    // command the host runs, and one dropped from it is a command the host
    // refuses.
    assert_eq!(factory_ops().to_vec(), Op::NAMES.to_vec());
    for name in factory_ops() {
        assert!(
            Op::parse(name).is_some(),
            "the host runs {name}, which is not a command"
        );
    }
}

#[test]
fn archive_is_a_command_of_the_host() {
    assert_eq!(Op::parse("archive"), Some(Op::Archive));
    assert!(factory_ops().contains(&"archive"));
}

/// The real machine, faked: the concierge gate asks the machine port's
/// fake world one question, and the host's commands are kept.
#[derive(Default)]
struct Fake(fake_host::Host, FakeMachines);

impl Fake {
    /// The 1.x concierge's container there, stopped, or gone.
    fn concierge(&self, there: bool) {
        let p = if there {
            Presence::Stopped
        } else {
            Presence::Missing
        };
        self.1.machine(&Target::of("concierge").unwrap(), p);
    }

    fn ran(&self, starts: &str) -> bool {
        self.0.ran(starts)
    }
}

fn out(reply: Reply) -> Output {
    let ok = reply.ok();
    Output {
        status: Some(reply.status),
        stdout: reply.stdout,
        stderr: if ok {
            String::new()
        } else {
            "failed".to_owned()
        },
    }
}

impl Runner for Fake {
    fn machines(&self) -> impl Machines + '_ {
        &self.1
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.1
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(out(self.0.call(program, args)))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(out(self.0.call(program, args)))
    }
}

impl industry_host::HostRunner for Fake {
    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        provision::over_runner(self)
    }
}

#[test]
fn the_upgrade_refuses_beside_the_concierge_before_it_runs() {
    let f = Fake::default();
    f.concierge(true);
    assert_eq!(upgrade_gated(&f, None, false), Some(ExitCode::from(78)));
    // None of the run's own asking happened: the gate stopped it.
    assert!(!f.ran("uname"), "upgrade::run was reached");
}

#[test]
fn a_concierge_question_not_answered_refuses_both_gates() {
    // A host whose machine tools do not answer is not a host without the
    // container: both gates refuse, as they do beside it.
    let f = Fake::default();
    f.1.unreachable();
    assert_eq!(upgrade_gated(&f, None, false), Some(ExitCode::from(78)));
    assert!(!f.ran("uname"), "upgrade::run was reached");
    let d = TestDir::new("industry-concierge-unanswered");
    let l = Layout::under(&d);
    answers::save(
        &l,
        &Answers {
            settings_url: "git@github.com:acme/settings.git".into(),
            settings_dir: None,
            names: None,
        },
    )
    .unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let s = settings::load(&example).unwrap();
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l);
    assert!(
        refused.iter().any(|line| line
            == "cannot tell whether the container concierge is on this host: \
                cannot reach the machine host; nothing was changed"),
        "{refused:?}"
    );
}

#[test]
fn the_root_settings_check_refuses_with_the_concierge_container() {
    let d = TestDir::new("industry-concierge-check");
    let l = Layout::under(&d);
    answers::save(
        &l,
        &Answers {
            settings_url: "git@github.com:acme/settings.git".into(),
            settings_dir: None,
            names: None,
        },
    )
    .unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let s = settings::load(&example).unwrap();
    let f = Fake::default();
    f.concierge(true);
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l);
    assert!(
        refused
            .iter()
            .any(|line| line.contains("stop and delete it first")),
        "{refused:?}"
    );
    // The container gone: the same check no longer names it.
    let f = Fake::default();
    f.concierge(false);
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l);
    assert!(
        !refused.iter().any(|line| line.contains("concierge")),
        "{refused:?}"
    );
}
