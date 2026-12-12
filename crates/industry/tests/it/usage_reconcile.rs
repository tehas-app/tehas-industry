//! `industry usage reconcile`, run as the command: a person's account of
//! the tokens a gap in the gateway's records cost, recorded with who and
//! when, and what it refuses before anything is written (#2170). Each exit
//! status has a test of its own: 0, 64, 75, 78 and 1.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use testing::TestDir;

const FROM: &str = "2026-10-17T12:00:00Z";

/// The loop's state directory under `d`, and beside it the gateway's, with
/// one gap the gateway closed.
fn setup(d: &TestDir) -> (PathBuf, PathBuf) {
    let state = d.path().join("state/loop");
    let gateway = d.path().join("state/gateway");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&gateway).unwrap();
    std::fs::write(
        gateway.join("gaps.jsonl"),
        format!(
            "{{\"event\":\"opened\",\"from\":\"{FROM}\",\"lost\":1}}\n\
             {{\"event\":\"closed\",\"from\":\"{FROM}\",\"to\":\"2026-10-17T12:20:00Z\",\"lost\":7}}\n"
        ),
    )
    .unwrap();
    // The lock file, as the gateway makes it when it starts.
    gateway::records::prepare_gaps(&gateway.join("records.jsonl")).unwrap();
    (state, gateway.join("records.jsonl"))
}

fn reconcile(state: &Path, from: &str, tokens: &str) -> Output {
    let dir = testing::TestDir::new("usage-reconcile-example");
    // A copy with a listener certificate that reads: the command whose
    // `--repo` this is loads the settings, and the example names its
    // certificate at a host path no test host has.
    testing::copy_example(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &dir,
        settings::adapter_cert_set,
    );
    let example = std::path::PathBuf::from(dir.path());
    std::mem::forget(dir);
    reconcile_in(&example, state, from, tokens)
}

fn reconcile_in(repo: &Path, state: &Path, from: &str, tokens: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["usage", "reconcile", "--from", from, "--tokens", tokens])
        .arg("--repo")
        .arg(repo)
        .arg("--state")
        .arg(state)
        .env_remove("INDUSTRY_BY")
        .env_remove("SUDO_USER")
        .env("USER", "ann")
        .output()
        .expect("the command runs")
}

fn said(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn a_gap_is_reconciled_with_who_and_when() {
    let d = TestDir::new("industry-reconcile");
    let (state, records) = setup(&d);
    let out = reconcile(&state, FROM, "5000");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let [(gap, Some(tokens))] = &gateway::records::read_gaps(&records)
        .unwrap()
        .unwrap_or_default()[..]
    else {
        panic!("one reconciled gap: {}", said(&out))
    };
    assert_eq!((gap.from.as_str(), gap.lost, *tokens), (FROM, 7, 5000));
    let text = std::fs::read_to_string(records.with_file_name("gaps.jsonl")).unwrap();
    let last: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(last["event"], "reconciled", "{text}");
    assert_eq!(last["by"], "ann", "{text}");
    assert!(last["at"].as_str().is_some_and(|at| at > FROM), "{text}");

    // Once reconciled it is no gap to reconcile again: the caller's mistake.
    let again = reconcile(&state, FROM, "5000");
    assert_eq!(again.status.code(), Some(64), "{}", said(&again));
}

/// A gap the loop holds in its own state that `gaps.jsonl` lacks, as one
/// the gateway never wrote, is written with its reconcile: the loop then
/// finds it reconciled and lets the budgets go (#2211).
#[test]
fn a_gap_only_the_loop_holds_is_written_with_its_reconcile() {
    let d = TestDir::new("industry-reconcile-latch");
    let (state, records) = setup(&d);
    let latched = "2026-10-17T13:00:00Z";
    let (lost_from, lost_to) = ("2026-10-16T09:00:00Z", "2026-10-16T09:30:00Z");
    std::fs::write(
        state.join("loop.json"),
        format!(
            r#"{{"pools":{{}},"running":{{}},"gaps":[{{"from":"{latched}","lost":0}},{{"from":"{lost_from}","to":"{lost_to}","lost":4}}]}}"#
        ),
    )
    .unwrap();

    let out = reconcile(&state, latched, "300");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let out = reconcile(&state, lost_from, "40");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let gaps = gateway::records::read_gaps(&records)
        .unwrap()
        .unwrap_or_default();
    let of = |from: &str| {
        gaps.iter()
            .find(|(g, _)| g.from == from)
            .cloned()
            .unwrap_or_else(|| panic!("{from} in {gaps:?}"))
    };
    let (gap, tokens) = of(latched);
    assert_eq!(tokens, Some(300), "{gap:?}");
    assert!(
        gap.stopped && gap.to.as_deref().is_some_and(|to| to > latched),
        "{gap:?}"
    );
    let (gap, tokens) = of(lost_from);
    assert_eq!(tokens, Some(40), "{gap:?}");
    assert_eq!((gap.to.as_deref(), gap.lost), (Some(lost_to), 4), "{gap:?}");

    // Written once: a second reconcile finds it reconciled.
    let again = reconcile(&state, latched, "300");
    assert_eq!(again.status.code(), Some(64), "{}", said(&again));
}

/// The loop's latch is not closed while `live.json` says the records fail,
/// or is stale: the gateway may still write that gap itself, and the tokens
/// would count twice. It exits 75 and writes nothing, and reconciles once
/// the gateway writes its records again (#2211).
#[test]
fn a_latch_is_not_reconciled_while_the_records_fail_or_live_json_is_stale() {
    let d = TestDir::new("industry-reconcile-latch-untrusted");
    let (state, records) = setup(&d);
    let latched = "2026-10-17T13:00:00Z";
    std::fs::write(
        state.join("loop.json"),
        format!(r#"{{"pools":{{}},"running":{{}},"gaps":[{{"from":"{latched}","lost":0}}]}}"#),
    )
    .unwrap();
    let gaps = records.with_file_name("gaps.jsonl");
    let before = std::fs::read_to_string(&gaps).unwrap();
    let live = |at: &str, records: &str| {
        std::fs::write(
            records_live(&state),
            format!(r#"{{"at":"{at}","in_flight":[],"records":{records}}}"#),
        )
        .unwrap();
    };
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    live(
        &now,
        &format!(
            r#"{{"failing":"cannot write records.jsonl: No space left on device","since":"{latched}","held":3,"lost":0}}"#
        ),
    );
    let out = reconcile(&state, latched, "300");
    assert_eq!(out.status.code(), Some(75), "{}", said(&out));
    assert!(
        said(&out).contains("cannot write its records"),
        "{}",
        said(&out)
    );
    assert_eq!(std::fs::read_to_string(&gaps).unwrap(), before);

    live("2026-10-17T13:30:00Z", r#"{"lost":0}"#);
    let out = reconcile(&state, latched, "300");
    assert_eq!(out.status.code(), Some(75), "{}", said(&out));
    assert_eq!(std::fs::read_to_string(&gaps).unwrap(), before);

    live(&now, r#"{"lost":0}"#);
    let out = reconcile(&state, latched, "300");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
}

/// `live.json` beside the gateway's records under the loop's `state`.
fn records_live(state: &Path) -> PathBuf {
    state.join("../gateway/live.json")
}

#[test]
fn a_time_that_begins_no_gap_exits_64() {
    let d = TestDir::new("industry-reconcile-unknown");
    let (state, records) = setup(&d);
    let gaps = records.with_file_name("gaps.jsonl");
    let before = std::fs::read_to_string(&gaps).unwrap();
    let out = reconcile(&state, "2026-10-17T12:00:01Z", "5000");
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(
        said(&out).contains("2026-10-17T12:00:01Z"),
        "{}",
        said(&out)
    );
    assert_eq!(std::fs::read_to_string(&gaps).unwrap(), before);
}

#[test]
fn tokens_or_a_time_that_do_not_read_exit_64() {
    let d = TestDir::new("industry-reconcile-tokens");
    let (state, records) = setup(&d);
    let gaps = records.with_file_name("gaps.jsonl");
    let before = std::fs::read_to_string(&gaps).unwrap();
    for tokens in ["-5", "many", ""] {
        let out = reconcile(&state, FROM, tokens);
        assert_eq!(out.status.code(), Some(64), "{tokens}: {}", said(&out));
    }
    let out = reconcile(&state, "yesterday", "5");
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert_eq!(std::fs::read_to_string(&gaps).unwrap(), before);
}

#[test]
fn a_gap_still_open_exits_75() {
    let d = TestDir::new("industry-reconcile-open");
    let (state, records) = setup(&d);
    let gaps = records.with_file_name("gaps.jsonl");
    let open = "2026-10-18T09:00:00Z";
    let mut text = std::fs::read_to_string(&gaps).unwrap();
    text.push_str(&format!(
        "{{\"event\":\"opened\",\"from\":\"{open}\",\"lost\":1}}\n"
    ));
    std::fs::write(&gaps, &text).unwrap();
    let out = reconcile(&state, open, "5000");
    assert_eq!(out.status.code(), Some(75), "{}", said(&out));
    assert!(said(&out).contains("still open"), "{}", said(&out));
    assert_eq!(std::fs::read_to_string(&gaps).unwrap(), text);
}

#[test]
fn malformed_settings_exit_78() {
    let d = TestDir::new("industry-reconcile-settings");
    let (state, records) = setup(&d);
    let gaps = records.with_file_name("gaps.jsonl");
    let before = std::fs::read_to_string(&gaps).unwrap();
    let repo = d.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("industry.toml"), "this is [not toml\n").unwrap();
    let out = reconcile_in(&repo, &state, FROM, "5000");
    assert_eq!(out.status.code(), Some(78), "{}", said(&out));
    assert_eq!(std::fs::read_to_string(&gaps).unwrap(), before);
}

#[test]
fn a_gaps_file_that_cannot_be_read_exits_1() {
    let d = TestDir::new("industry-reconcile-unreadable");
    let (state, records) = setup(&d);
    let gaps = records.with_file_name("gaps.jsonl");
    std::fs::remove_file(&gaps).unwrap();
    // A directory where the file should be: every read fails.
    std::fs::create_dir(&gaps).unwrap();
    let out = reconcile(&state, FROM, "5000");
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("gaps.jsonl"), "{}", said(&out));
}

#[test]
fn a_gaps_file_locked_past_the_bound_exits_1() {
    let d = TestDir::new("industry-reconcile-locked");
    let (state, records) = setup(&d);
    let gaps = records.with_file_name("gaps.jsonl");
    let before = std::fs::read_to_string(&gaps).unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(records.with_file_name("gaps.jsonl.lock"))
        .unwrap();
    lock.lock().unwrap();
    let out = reconcile(&state, FROM, "5000");
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("lock"), "{}", said(&out));
    assert_eq!(std::fs::read_to_string(&gaps).unwrap(), before);
}
