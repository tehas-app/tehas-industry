//! `industry factory adopt`: which commands it runs, in what order, and what
//! it refuses before it runs any.

mod common;

use std::path::{Path, PathBuf};
use std::process;

use common::Host;
use industry::adopt::{
    STATE_CHECK, adopt, adopt_steps, after_steps, enabled_units, read_store_schema, schema_of,
    store_report, store_schema, valid_source,
};
use industry::backend::{Backend, Output};
use industry::create::{Ids, Machine, Step};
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

fn line(step: &Step) -> String {
    format!("{} {}", step.program, step.args.join(" "))
}

fn host(api: &str) -> Host {
    let h = Host::default();
    h.answer("incus exec acme-web -- id -u tehas", 0, "1001\n");
    h.answer("incus exec acme-web -- id -g tehas", 0, "1001\n");
    h.answer_containing("tehas api --json", 0, api);
    h.answer_containing("list-unit-files", 0, UNITS);
    h.answer_containing("libexec/store check", 0, STORE);
    h
}

const TREE: &str = "/home/tehas/tehas/current";
const UNITS: &str = "tehas-dispatch.path enabled enabled\n\
                     tehas-dispatch.timer enabled enabled\n\
                     tehas-refresh.timer enabled enabled\n\
                     tehas-mcp.service enabled disabled\n";
const STORE: &str = r#"{"api":1,"verb":"check","ok":true,"schema":9,"integrity":"ok","rows":{"issues":3,"meta":6}}"#;

fn run(h: &Host, rehearse: bool) -> (Result<(), String>, Vec<String>) {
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
fn bad_source_exits_78() {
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

    let root = std::env::temp_dir().join(format!("industry-adopt-test-{}", process::id()));
    let repo = root.join("repo");
    let _ = std::fs::remove_dir_all(&root);
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    let run = |from: &str, factory: &str| {
        process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["factory", "adopt", factory, "--repo"])
            .arg(&repo)
            .args(["--from", from])
            .env("PATH", "")
            .output()
            .unwrap()
    };
    let out = run("boss@host;rm", "acme-web");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("boss@host;rm"), "{err}");
    let out = run("boss@192.0.2.7", "no-such-factory");
    assert_eq!(out.status.code(), Some(78), "a factory not in the settings");
    let _ = std::fs::remove_dir_all(&root);
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target: PathBuf = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

#[test]
fn a_factory_without_state_move_is_refused() {
    let h = host(API_OLD);
    let err = run(&h, false).0.unwrap_err();
    assert!(err.contains("state-move"), "{err}");
    assert!(!h.ran("bash"), "nothing is copied");
    assert!(!h.ran("ssh"));
    assert!(!h.calls.borrow().iter().any(|c| c.contains("systemctl")));
}

#[test]
fn adopt_runs_the_steps_when_the_machine_has_state_move() {
    let h = host(API);
    run(&h, false).0.unwrap();
    let calls = h.calls.borrow();
    let stop = calls.iter().position(|c| c.contains("systemctl")).unwrap();
    let pipe = calls.iter().position(|c| c.starts_with("bash -c")).unwrap();
    assert!(stop < pipe);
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
    let steps = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false);
    assert_eq!(steps.len(), 2);
    let stop = line(&steps[0]);
    assert!(stop.starts_with("incus exec acme-web"), "{stop}");
    assert!(
        stop.ends_with(
            "runuser -u tehas -- systemctl --user stop tehas-*.timer tehas-*.path \
             tehas-energy.service tehas-mcp.service"
        ),
        "{stop}"
    );
    assert_eq!(steps[1].program, "bash");
    assert_eq!(steps[1].args[0], "-c");
    let script = &steps[1].args[1];
    let (pack, unpack) = script.split_once(" | ").expect("one pipe");
    assert!(
        pack.contains("ssh -o BatchMode=yes -- 'boss@192.0.2.7' '. ~/tehas/env.sh && ~/tehas/bin/tehas state pack -'"),
        "{pack}"
    );
    assert!(unpack.starts_with("incus 'exec' 'acme-web'"), "{unpack}");
    assert!(
        unpack.contains("'runuser' '-u' 'tehas' '--' 'tehas' 'state' 'unpack' '-'"),
        "{unpack}"
    );
}

#[test]
fn the_pipe_fails_when_pack_fails() {
    let dir = std::env::temp_dir().join(format!("industry-adopt-pipe-{}", process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let script = &adopt_steps(&machine(), IDS, "boss@192.0.2.7", false)[1].args[1];
    let run = |ssh: i32, incus: i32| {
        for (name, code) in [("ssh", ssh), ("incus", incus)] {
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
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rehearse_passes_the_flag() {
    let plain = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false);
    let rehearsal = adopt_steps(&machine(), IDS, "boss@192.0.2.7", true);
    assert_eq!(rehearsal[0], plain[0]);
    let (a, b) = (&plain[1].args[1], &rehearsal[1].args[1]);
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
        for step in adopt_steps(&machine(), IDS, "boss@192.0.2.7", rehearse) {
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
    let steps = adopt_steps(&machine(), IDS, "o'brien@host", false);
    assert!(steps[1].args[1].contains(r"'o'\''brien@host'"));
}

#[test]
fn the_stop_step_names_no_glob_that_matches_a_cycle() {
    let steps = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false);
    let stop = line(&steps[0]);
    assert!(
        !stop
            .split_whitespace()
            .any(|w| w == "tehas-*" || w == "'tehas-*'")
    );
    for unit in industry::adopt::STOPPED {
        assert!(!unit.contains('*') || unit.ends_with(".timer") || unit.ends_with(".path"));
        assert!(stop.contains(unit), "{unit} in {stop}");
    }
    assert!(!stop.contains("tehas-cycle"));
}

#[test]
fn the_host_form_parses_and_reaches_adopt() {
    let root = std::env::temp_dir().join(format!("industry-adopt-form-{}", process::id()));
    let repo = root.join("repo");
    let _ = std::fs::remove_dir_all(&root);
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // Root's form: explicit --repo, no --secrets. A bad source exits 78 from
    // adopt's own check, which a parse failure (usage) would not.
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["factory", "adopt", "acme-web", "--repo"])
        .arg(&repo)
        .args(["--from", "no-at-sign"])
        .env("PATH", "")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("no-at-sign"), "{err}");
    let _ = std::fs::remove_dir_all(&root);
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
        assert!(
            !h.calls
                .borrow()
                .iter()
                .any(|c| c.contains("systemctl --user stop")),
            "nothing is stopped"
        );
    }
}

#[test]
fn the_units_are_the_names_of_tehas_alone() {
    assert_eq!(
        enabled_units("tehas-clean.timer enabled enabled\ntehas-top.service enabled -\n").unwrap(),
        ["tehas-clean.timer", "tehas-top.service"]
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
    let calls = h.calls.borrow();
    let at = |text: &str| {
        calls
            .iter()
            .position(|c| c.contains(text))
            .unwrap_or_else(|| panic!("{text} in {calls:#?}"))
    };
    assert!(at("'unpack'") < at("bootstrap.sh"));
    assert!(calls[at("bootstrap.sh")].contains("--cwd /home/tehas/tehas/current"));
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
            .any(|l| l.contains("tehas-mcp.service") && l.contains("[concierge]")),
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
        let steps = after_steps(&machine(), IDS, TREE, &units);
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
    for step in after_steps(&machine(), IDS, TREE, &units) {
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
    let calls = h.calls.borrow();
    for text in [
        "bootstrap.sh",
        "docs.compose.yaml",
        "systemctl --user enable",
    ] {
        assert!(!calls.iter().any(|c| c.contains(text)), "{text}");
    }
    assert!(said.iter().any(|l| l.contains("integrity ok")), "{said:?}");
    assert!(
        !said.iter().any(|l| l.contains("same as the source")),
        "{said:?}"
    );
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
    assert!(!h.calls.borrow().iter().any(|c| c.contains("bootstrap.sh")));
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

fn answered(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

/// A factory that answers every command with one output, or with an error
/// when it gives none, and keeps the commands it was asked.
struct Factory {
    out: Option<Output>,
    asked: std::sync::Mutex<Vec<String>>,
}

impl Factory {
    fn answering(out: Option<Output>) -> Self {
        Factory {
            out,
            asked: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Backend for Factory {
    async fn run(&self, factory: &str, args: &[String]) -> std::io::Result<Output> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("tehas@{factory} {}", args.join(" ")));
        self.out
            .clone()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::TimedOut, "no answer in time"))
    }
}

#[test]
fn a_store_check_answer_gives_its_schema() {
    assert_eq!(store_schema(&answered(0, STORE, "")), Ok(Some(9)));
    assert_eq!(schema_of(STORE), Ok(9));
    let zero = STORE.replace(r#""schema":9"#, r#""schema":0"#);
    assert_eq!(store_schema(&answered(0, &zero, "")), Ok(Some(0)));
}

#[test]
fn the_schema_is_the_one_the_store_report_gives() {
    let line = store_report(None, STORE).unwrap();
    let schema = store_schema(&answered(0, STORE, "")).unwrap().unwrap();
    assert!(line.contains(&format!("schema {schema},")), "{line}");
}

#[test]
fn a_negative_absent_or_unreadable_schema_is_none() {
    let negative = STORE.replace(r#""schema":9"#, r#""schema":-1"#);
    let absent = STORE.replace(r#""schema":9,"#, "");
    let text = STORE.replace(r#""schema":9"#, r#""schema":"9""#);
    let fraction = STORE.replace(r#""schema":9"#, r#""schema":9.5"#);
    for answer in [
        negative.as_str(),
        absent.as_str(),
        text.as_str(),
        fraction.as_str(),
        "",
        "not json",
        "[]",
    ] {
        assert_eq!(
            store_schema(&answered(0, answer, "")),
            Ok(None),
            "{answer:?}"
        );
    }
    assert_eq!(
        store_schema(&Output {
            status: Some(0),
            stdout: vec![0xff, 0xfe],
            stderr: String::new(),
        }),
        Ok(None)
    );
    let why = schema_of(&negative).unwrap_err();
    assert!(why.contains("schema -1"), "{why}");
    let why = schema_of(&absent).unwrap_err();
    assert!(why.contains("schema"), "{why}");
}

#[test]
fn a_refusal_is_told_apart_from_a_malformed_schema() {
    let refused = store_schema(&answered(1, "", "integrity check failed")).unwrap_err();
    assert_eq!(refused, "tehas state check: exit 1: integrity check failed");
    // The same bad answer is a refusal when the exit says so, never a schema.
    let negative = STORE.replace(r#""schema":9"#, r#""schema":-1"#);
    assert!(store_schema(&answered(78, &negative, "")).is_err());
    assert_eq!(store_schema(&answered(0, &negative, "")), Ok(None));
    let malformed = schema_of(&negative).unwrap_err();
    assert_ne!(refused, malformed);
    assert!(
        !malformed.starts_with("tehas state check: exit"),
        "{malformed}"
    );
}

#[test]
fn an_analytics_answer_is_no_store_schema() {
    // `tehas analytics export` carries a schema too, of another database.
    let analytics = r#"{"api":1,"schema":3,"from":1792022400,"to":1792800000,"runs":42}"#;
    assert_eq!(store_schema(&answered(0, analytics, "")), Ok(None));
    assert!(STATE_CHECK.iter().all(|a| !a.contains("analytics")));
}

#[tokio::test]
async fn the_reader_asks_the_factory_for_its_state_check_only() {
    let f = Factory::answering(Some(answered(0, STORE, "")));
    assert_eq!(read_store_schema(&f, "acme-web").await, Ok(Some(9)));
    assert_eq!(f.asked(), ["tehas@acme-web state check --json"]);
}

#[tokio::test]
async fn a_factory_that_does_not_answer_is_an_error_not_none() {
    let f = Factory::answering(None);
    assert_eq!(
        read_store_schema(&f, "acme-web").await,
        Err("tehas state check: no answer in time".to_owned())
    );
    let f = Factory::answering(Some(answered(64, "", "unknown verb")));
    assert_eq!(
        read_store_schema(&f, "acme-web").await,
        Err("tehas state check: exit 64: unknown verb".to_owned())
    );
}
