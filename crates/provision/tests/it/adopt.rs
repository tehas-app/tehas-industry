//! `industry factory adopt`: which commands it runs, on the host and through
//! the machine port's fake, in what order, and what it refuses before it
//! runs any.

use crate::common::{OnPort, step_line, words};

use std::process;

use provision::adopt::{
    adopt, adopt_steps, after_steps, enabled_units, store_report, valid_source,
};
use provision::create::{Act, Ids, Machine, MachineAct, Step};
use provision::{Call, Ended, MachineName, Presence, Ran, Target, UserName};
use testing::write_exe;

fn machine() -> Machine<'static> {
    Machine {
        name: "acme-web",
        user: "tehas",
        image: "images:ubuntu/24.04",
        cpus: 4,
        memory_gib: 8,
    }
}

const IDS: Ids = Ids {
    uid: 1001,
    gid: 1001,
};

const API: &str =
    r#"{"api":1,"tehas":"v0.18.0","repo":"acme/web","features":["status","state-move"]}"#;
const API_OLD: &str = r#"{"api":1,"tehas":"v0.17.0","repo":"acme/web","features":["status"]}"#;

/// What a step runs: its command on the host, or its run on the machine.
fn line(step: &Step) -> String {
    match &step.act {
        Act::Host(l) => format!("{} {}", l.program, l.args.join(" ")),
        Act::Machine {
            act: MachineAct::Exec(run),
            ..
        } => words(run),
        other => panic!("not a command: {other:?}"),
    }
}

fn target() -> Target {
    Target::Factory(MachineName::new("acme-web").unwrap())
}

/// The machine, running with its user, whose tehas answers `tehas api` with
/// `api`; and a source that lists its units and checks its store.
fn host(api: &'static str) -> OnPort {
    let h = OnPort::default();
    h.port.machine(&target(), Presence::Running).user(
        &target(),
        &UserName::new("tehas").unwrap(),
        IDS,
    );
    h.port.guest(move |_, run, _, _| {
        let asked = run.cmd.program() == "tehas"
            && run.cmd.args() == factory_api::factory::api_args().as_slice();
        asked.then(|| Ran {
            ended: Ended::Exit(0),
            stdout: api.as_bytes().to_vec(),
            said: String::new(),
        })
    });
    h.answer_containing("list-unit-files", 0, UNITS);
    h.answer_containing("libexec/store check", 0, STORE);
    h
}

/// Whether the port ran a command with `text` in it.
fn ran_in(h: &OnPort, text: &str) -> bool {
    h.runs().iter().any(|r| r.contains(text))
}

const TREE: &str = "/home/tehas/tehas/current";
const UNITS: &str = "tehas-dispatch.path enabled enabled\n\
                     tehas-dispatch.timer enabled enabled\n\
                     tehas-refresh.timer enabled enabled\n\
                     tehas-mcp.service enabled disabled\n";
const STORE: &str = r#"{"api":1,"verb":"check","ok":true,"schema":9,"integrity":"ok","rows":{"issues":3,"meta":6}}"#;

fn run(h: &OnPort, rehearse: bool) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let r = adopt(
        h,
        &machine(),
        TREE,
        "boss@192.0.2.7",
        rehearse,
        &mut |l: &str| said.push(l.to_owned()),
    );
    (r, said)
}

#[test]
fn a_bad_source_is_not_a_valid_source() {
    for bad in [
        "boss@host;rm",
        "boss@",
        "@host",
        "host",
        "-oProxyCommand=x@h",
        "-o@host",
        "boss@-host",
        "boss@-oProxyCommand=x",
        "boss@host name",
        "boss@$(id)",
        "",
    ] {
        assert!(!valid_source(bad), "{bad:?}");
    }
    for good in ["boss@192.0.2.8", "boss@tehas-tehas", "a_b.c@h-1.example"] {
        assert!(valid_source(good), "{good:?}");
    }
}

#[test]
fn a_factory_without_state_move_is_refused() {
    let h = host(API_OLD);
    let err = run(&h, false).0.unwrap_err();
    assert!(err.contains("state-move"), "{err}");
    assert!(!h.ran("bash"), "nothing is copied");
    assert!(!h.ran("ssh"));
    assert!(!ran_in(&h, "systemctl"));
}

#[test]
fn adopt_runs_the_steps_when_the_machine_has_state_move() {
    let h = host(API);
    run(&h, false).0.unwrap();
    let calls = h.all();
    let stop = calls
        .iter()
        .position(|c| c.contains("systemctl --user stop"))
        .unwrap();
    let pipe = calls.iter().position(|c| c.starts_with("bash -c")).unwrap();
    assert!(stop < pipe);
    assert!(calls[stop].starts_with("port exec acme-web in /home/tehas: "));
}

#[test]
fn a_failed_pipe_fails_the_adopt() {
    let h = host(API);
    h.answer("bash -c", 3, "");
    let err = run(&h, false).0.unwrap_err();
    assert!(err.contains("192.0.2.7"), "{err}");
}

#[test]
fn steps_stop_the_units_then_pipe() {
    let steps = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false, None).unwrap();
    assert_eq!(steps.len(), 2);
    assert!(matches!(&steps[0].act, Act::Machine { on, .. } if on == "acme-web"));
    assert_eq!(
        line(&steps[0]),
        "systemctl --user stop tehas-*.timer tehas-*.path tehas-mcp.service"
    );
    assert_eq!(step_line(&steps[1]).program, "bash");
    assert_eq!(step_line(&steps[1]).args[0], "-c");
    let script = &step_line(&steps[1]).args[1];
    let (pack, unpack) = script.split_once(" | ").expect("one pipe");
    assert!(
        pack.contains("ssh -o BatchMode=yes -- 'boss@192.0.2.7' '. ~/tehas/env.sh && ~/tehas/bin/tehas state pack -'"),
        "{pack}"
    );
    assert!(unpack.contains(" 'exec' 'acme-web' "), "{unpack}");
    assert!(
        unpack.contains("'runuser' '-u' 'tehas' '--' 'tehas' 'state' 'unpack' '-'"),
        "{unpack}"
    );
}

#[test]
fn the_pipe_fails_when_pack_fails() {
    let dir = testing::TestDir::new("industry-adopt-pipe");
    let steps = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false, None).unwrap();
    let script = &step_line(&steps[1]).args[1];
    // The program the machine's side of the pipe runs, whatever its name.
    let (_, unpack) = script.split_once(" | ").expect("one pipe");
    let machine = unpack.split_whitespace().next().unwrap();
    let run = |ssh: i32, unpack: i32| {
        for (name, code) in [("ssh", ssh), (machine, unpack)] {
            // Replacing the name each round: `install` puts a new inode there,
            // so the shell that runs next cannot see the round before.
            let path = dir.join(name);
            write_exe(&path, &format!("#!/bin/sh\ncat >/dev/null\nexit {code}\n"));
        }
        process::Command::new("/bin/bash")
            .args(["-c", script])
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .stdin(process::Stdio::null())
            .status()
            .unwrap()
            .code()
    };
    assert_eq!(run(1, 0), Some(1), "pack fails");
    assert_eq!(run(0, 1), Some(1), "unpack fails");
    assert_eq!(run(0, 0), Some(0));
}

#[test]
fn rehearse_passes_the_flag() {
    let plain = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false, None).unwrap();
    let rehearsal = adopt_steps(&machine(), IDS, "boss@192.0.2.7", true, None).unwrap();
    assert_eq!(rehearsal[0], plain[0]);
    let (a, b) = (
        &step_line(&plain[1]).args[1],
        &step_line(&rehearsal[1]).args[1],
    );
    assert!(b.contains("state pack --rehearse -'"), "{b}");
    assert!(b.contains("'unpack' '--rehearse' '-'"), "{b}");
    assert!(!a.contains("--rehearse"), "{a}");
    assert_eq!(
        a.replace("state pack -", "state pack --rehearse -")
            .replace("'unpack' '-'", "'unpack' '--rehearse' '-'"),
        *b,
        "nothing else changes"
    );
}

#[test]
fn no_step_starts_a_unit() {
    for rehearse in [false, true] {
        for step in adopt_steps(&machine(), IDS, "boss@192.0.2.7", rehearse, None).unwrap() {
            let l = line(&step);
            for word in ["start", "enable", "restart", "reload", "--now"] {
                assert!(
                    !l.split_whitespace().any(|w| w.trim_matches('\'') == word),
                    "{word} in {l}"
                );
            }
        }
    }
}

#[test]
fn the_source_is_quoted_in_the_script() {
    let steps = adopt_steps(&machine(), IDS, "o'brien@host", false, None).unwrap();
    assert!(step_line(&steps[1]).args[1].contains(r"'o'\''brien@host'"));
}

#[test]
fn the_stop_step_names_no_glob_that_matches_a_cycle() {
    let steps = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false, None).unwrap();
    let stop = line(&steps[0]);
    assert!(
        !stop
            .split_whitespace()
            .any(|w| w == "tehas-*" || w == "'tehas-*'")
    );
    for unit in provision::adopt::STOPPED {
        assert!(!unit.contains('*') || unit.ends_with(".timer") || unit.ends_with(".path"));
        assert!(stop.contains(unit), "{unit} in {stop}");
    }
    assert!(!stop.contains("tehas-cycle"));
}

#[test]
fn a_source_whose_units_cannot_be_read_stops_before_anything_moves() {
    for (status, listing, says) in [
        (255, "", "enabled units"),
        (0, "", "no enabled tehas unit"),
        (0, "evil;id enabled enabled\n", "evil;id"),
    ] {
        let h = host(API);
        h.answer_containing("list-unit-files", status, listing);
        let err = run(&h, false).0.unwrap_err();
        assert!(err.contains(says), "{err}");
        assert!(!h.ran("bash"), "nothing is copied");
        assert!(!ran_in(&h, "systemctl --user stop"), "nothing is stopped");
    }
}

#[test]
fn the_units_are_the_names_of_tehas_alone() {
    assert_eq!(
        enabled_units("tehas-clean.timer enabled enabled\ntehas-mcp.service enabled -\n").unwrap(),
        ["tehas-clean.timer", "tehas-mcp.service"]
    );
    for bad in [
        "ssh.service enabled enabled\n",
        "tehas-.timer enabled enabled\n",
        "tehas-cycle@1.service enabled enabled\n",
        "tehas-x.socket enabled enabled\n",
        "tehas-x.timer;id enabled enabled\n",
        "--now enabled enabled\n",
    ] {
        assert!(enabled_units(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn after_the_move_the_tools_docs_and_units_follow() {
    let h = host(API);
    let (r, said) = run(&h, false);
    r.unwrap();
    let calls = h.all();
    let at = |text: &str| {
        calls
            .iter()
            .position(|c| c.contains(text))
            .unwrap_or_else(|| panic!("{text} in {calls:#?}"))
    };
    assert!(at("'unpack'") < at("bootstrap.sh"));
    assert!(calls[at("bootstrap.sh")].contains(" in /home/tehas/tehas/current: "));
    assert!(at("bootstrap.sh") < at("docs.compose.yaml"));
    assert!(at("docs.compose.yaml") < at("systemctl --user enable"));
    let enable = &calls[at("systemctl --user enable")];
    assert!(
        enable.ends_with(
            "systemctl --user enable tehas-dispatch.path tehas-dispatch.timer tehas-refresh.timer \
             tehas-clean.timer"
        ),
        "{enable}"
    );
    assert!(
        said.iter()
            .any(|l| l.contains("tehas-mcp.service") && l.contains("[workshop] decides it")),
        "{said:?}"
    );
    assert!(
        said.iter().any(|l| l.contains("integrity ok")
            && l.contains("9 rows in 2 tables")
            && l.contains("the same as the source")),
        "{said:?}"
    );
}

#[test]
fn the_cleaners_timer_is_enabled_once_whether_the_source_had_it_or_not() {
    let enable = |units: &[&str]| {
        let units: Vec<String> = units.iter().map(|u| (*u).to_owned()).collect();
        let steps = after_steps(&machine(), IDS, TREE, &units).unwrap();
        line(steps.last().unwrap())
    };
    let l = enable(&["tehas-refresh.timer"]);
    assert!(
        l.ends_with("systemctl --user enable tehas-refresh.timer tehas-clean.timer"),
        "{l}"
    );
    let l = enable(&["tehas-clean.timer", "tehas-refresh.timer"]);
    assert!(
        l.ends_with("systemctl --user enable tehas-clean.timer tehas-refresh.timer"),
        "{l}"
    );
}

#[test]
fn nothing_after_the_move_starts_a_unit() {
    let units = ["tehas-refresh.timer".to_owned()];
    for step in after_steps(&machine(), IDS, TREE, &units).unwrap() {
        let l = line(&step);
        assert!(!l.contains("--now"), "{l}");
        assert!(!l.contains("systemctl --user start"), "{l}");
    }
}

#[test]
fn a_rehearsal_reports_the_store_and_does_nothing_more() {
    let h = host(API);
    let (r, said) = run(&h, true);
    r.unwrap();
    assert!(
        !h.ran("ssh"),
        "its source is running, so nothing is compared"
    );
    for text in [
        "bootstrap.sh",
        "docs.compose.yaml",
        "systemctl --user enable",
    ] {
        assert!(!ran_in(&h, text), "{text}");
    }
    assert!(said.iter().any(|l| l.contains("integrity ok")), "{said:?}");
    assert!(
        !said.iter().any(|l| l.contains("same as the source")),
        "{said:?}"
    );
}

/// A machine that is not there stops the adopt before anything is asked
/// of the source.
#[test]
fn no_machine_stops_before_the_source_is_asked() {
    let h = host(API);
    h.port.machine(&target(), Presence::Missing);
    let err = run(&h, false).0.unwrap_err();
    assert!(
        err.starts_with("no running machine (run industry factory create first): "),
        "{err}"
    );
    assert!(h.calls.borrow().is_empty(), "{:?}", h.calls.borrow());
    assert!(h.port.never(|c| matches!(c, Call::Exec(..))));
}

#[test]
fn a_store_that_differs_stops_before_the_rest() {
    let h = host(API);
    h.answer_containing(
        "ssh -o BatchMode=yes -- boss@192.0.2.7 TEHAS_HOME",
        0,
        r#"{"schema":9,"integrity":"ok","rows":{"issues":4,"meta":6}}"#,
    );
    let err = run(&h, false).0.unwrap_err();
    assert!(err.contains("the state is on the machine"), "{err}");
    assert!(err.contains("issues 4 here 3"), "{err}");
    assert!(!ran_in(&h, "bootstrap.sh"));
}

#[test]
fn the_report_holds_the_store_to_the_source() {
    let ok = |rows: &str| format!(r#"{{"schema":9,"integrity":"ok","rows":{rows}}}"#);
    let line = store_report(Some(&ok(r#"{"a":1,"b":2}"#)), &ok(r#"{"a":1,"b":2}"#)).unwrap();
    assert_eq!(
        line,
        "the store: integrity ok, schema 9, 3 rows in 2 tables, the same as the source"
    );
    assert_eq!(
        store_report(None, &ok(r#"{"a":1}"#)).unwrap(),
        "the store: integrity ok, schema 9, 1 rows in 1 tables"
    );

    let err = store_report(Some(&ok(r#"{"a":1}"#)), &ok(r#"{"a":1,"b":2}"#)).unwrap_err();
    assert!(err.contains("b 0 here 2"), "{err}");

    let bad = r#"{"schema":9,"integrity":"page 3 is corrupt","rows":{}}"#;
    let err = store_report(None, bad).unwrap_err();
    assert!(
        err.contains("the machine") && err.contains("page 3"),
        "{err}"
    );
    let err = store_report(Some(bad), &ok("{}")).unwrap_err();
    assert!(
        err.contains("the source") && err.contains("page 3"),
        "{err}"
    );

    let other = r#"{"schema":8,"integrity":"ok","rows":{}}"#;
    assert!(
        store_report(Some(other), &ok("{}"))
            .unwrap_err()
            .contains("schema 8")
    );
    assert!(store_report(None, "").unwrap_err().contains("no report"));
}
