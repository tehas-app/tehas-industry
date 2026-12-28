//! The project of the run (#1869, slice 4b): when the settings or a
//! `--project` flag name one, every machine line the adapter asks carries
//! Incus's project flag, or a `query` the project in its address, written
//! by the argv owner alone; when it names
//! none, the lines are the ones of today, and the host's own questions
//! (version, the selected project, storage, the bridge, first `init`) ask
//! no project either way.

use std::time::Duration;

use provision::{
    GuestCommand, IncusMachines, MachineHost, MachineName, MachineState, Machines, Replay, Run,
    Sample, Target, Who,
};

fn factory(n: &str) -> Target {
    Target::Factory(MachineName::new(n).unwrap())
}

fn sh(question: &str) -> Run {
    Run::new(
        Who::Root,
        GuestCommand::new("sh", &[question]).unwrap(),
        Duration::from_secs(25),
    )
}

/// A recorded answer: exit 0 and `stdout`.
fn said(argv: &[&str], stdout: &str) -> Sample {
    Sample {
        from: "written; a host whose client selected another project".to_owned(),
        argv: argv.iter().map(|s| (*s).to_owned()).collect(),
        stdin_len: None,
        status: Some(0),
        stdout: stdout.to_owned(),
        stderr: String::new(),
        ms: 0,
        timeout: false,
        spawn: None,
    }
}

fn asked(m: &IncusMachines<Replay>) -> Vec<Vec<String>> {
    let out = m.transport().asked().into_iter().map(|(a, _)| a).collect();
    assert!(
        m.transport().missed().is_empty(),
        "{:?}",
        m.transport().missed()
    );
    out
}

/// A run named by a project reads and runs its machines even when the
/// host's client selected another: every machine line names the project.
#[test]
fn a_run_on_a_project_names_it_on_every_machine_line() {
    let m = IncusMachines::new(Replay::new(&[
        said(
            &[
                "incus",
                "--project=tehas-lab",
                "list",
                "--format",
                "csv",
                "-c",
                "n",
                "^beta$",
            ],
            "beta\n",
        ),
        said(
            &[
                "incus",
                "--project=tehas-lab",
                "exec",
                "beta",
                "--",
                "sh",
                "echo hi",
            ],
            "hi\n",
        ),
    ]))
    .with_project(Some("tehas-lab".to_owned()));
    assert_eq!(m.exists(&factory("beta")), Ok(true));
    let ran = m
        .exec(&factory("beta"), &sh("echo hi"))
        .expect("the flagged line answers");
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "hi\n",
        "the run went to the project's machine"
    );
    let asked = asked(&m);
    assert!(asked[0].iter().any(|a| a == "--project=tehas-lab"));
    assert!(asked[1].iter().any(|a| a == "--project=tehas-lab"));
}

/// No project: the lines are the ones of today, so the samples of the
/// floor still pin them and the client's own selection answers.
#[test]
fn a_run_without_a_project_asks_the_lines_of_today() {
    let m = IncusMachines::new(Replay::new(&[said(
        &["incus", "list", "--format", "csv", "-c", "n", "^beta$"],
        "beta\n",
    )]));
    assert_eq!(m.exists(&factory("beta")), Ok(true));
    for line in asked(&m) {
        assert!(
            !line.iter().any(|a| a.starts_with("--project")),
            "{line:?} names a project"
        );
    }
}

/// The host's own questions read the client and the server, not a
/// project's machines: they ask no project even when the run names one.
#[test]
fn the_host_questions_ask_no_project() {
    let table = super::samples("floor.json");
    let table = table
        .iter()
        .find(|s| s.argv == ["incus", "project", "list"]);
    let m = IncusMachines::new(Replay::new(&[
        said(
            &["incus", "--version"],
            "Client version: 7.2\nServer version: 7.2\n",
        ),
        table.expect("the floor has the table").clone(),
    ]))
    .with_project(Some("tehas-lab".to_owned()));
    assert!(m.version().unwrap().is_some());
    // Today none reads from the table that Incus 7.8 prints.
    assert_eq!(m.project(), Ok(None));
    let asked = asked(&m);
    assert_eq!(asked[0], ["incus", "--version"]);
    assert_eq!(asked[1], ["incus", "project", "list"]);
}
