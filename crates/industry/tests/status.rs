//! `industry status --records` at the command's own boundary: a records
//! file that cannot be read stops the command, and a snapshot that is not
//! there says so, so a script can tell the two apart by the exit code alone.

use std::env::current_exe;
use std::path::{Path, PathBuf};
use std::process;
use testing::TestDir;

/// The command. `cargo test` puts a test harness beside the bins of its own
/// package in the profile directory, one level above this executable.
fn industry() -> Result<PathBuf, String> {
    let exe = current_exe().map_err(|e| e.to_string())?;
    let deps = exe.parent().ok_or("the test binary has no directory")?;
    let bin = deps
        .parent()
        .map(|profile| profile.join("industry"))
        .ok_or("no profile directory beside the test binary")?;
    if bin.is_file() {
        Ok(bin)
    } else {
        Err(format!("{} is not there; is the bin built?", bin.display()))
    }
}

/// Run the command and report its exit code, its output and its error.
fn run(args: &[&Path]) -> (i32, String, String) {
    let bin = industry().expect("the industry binary beside the test binary");
    let out = process::Command::new(&bin)
        .args(args)
        .output()
        .expect("the command runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

const SNAPSHOT: &str = r#"{"at":1763000000,"pools":[]}"#;

#[test]
fn a_records_file_that_is_not_there_exits_78_and_prints_nothing() {
    let d = dir();
    write(d.path(), "status.json", SNAPSHOT);
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--records"),
        &d.path().join("nope.jsonl"),
    ]);

    assert_eq!(code, 78, "{err}");
    assert!(out.is_empty(), "no snapshot without its totals: {out}");
    assert!(err.contains("nope.jsonl"), "{err}");
}

/// The snapshot and the records fail for different reasons, and a script
/// reads them apart: 1 for the loop's own file, 78 for the gateway's.
#[test]
fn a_missing_snapshot_and_a_missing_records_file_differ_by_exit_code() {
    let d = dir();
    let (_, _, err) = run(&[Path::new("status"), Path::new("--state"), d.path()]);
    assert!(err.contains("status.json"), "{err}");

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    write(
        d.path(),
        "status.json",
        &format!("{{\"at\":{now},\"pools\":[]}}"),
    );
    let (no_records, out, _) = run(&[Path::new("status"), Path::new("--state"), d.path()]);
    assert_eq!(no_records, 0, "the snapshot alone is a good report");
    assert!(out.contains("last turn"), "{out}");

    let (code, _, _) = run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--records"),
        &d.path().join("nope.jsonl"),
    ]);
    assert_eq!(code, 78, "the records are the part that did not read");
}

/// `status --json --records` carries the totals as `usage` beside the
/// snapshot; without `--records` it is the snapshot as the loop wrote it.
#[test]
fn the_json_carries_usage_only_with_the_records() {
    let d = dir();
    write(d.path(), "status.json", SNAPSHOT);

    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let plain: serde_json::Value = serde_json::from_str(&out).expect(&out);
    assert_eq!(plain["at"], 1763000000);
    assert!(
        plain.get("usage").is_none(),
        "no records, no usage: {plain}"
    );

    // A file of one record of this hour, so the totals are not empty.
    let stamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let record = format!(
        "{{\"time\":\"{stamp}\",\"caller\":\"acme-web\",\"pool\":\"main\",\"model\":\"gpt\",\"status\":200,\"stream\":false,\"usage\":\"counted\",\"input\":7,\"output\":8,\"cached\":1}}\n"
    );
    let records = write(d.path(), "records.jsonl", &record);
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--records"),
        &records,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let with: serde_json::Value = serde_json::from_str(&out).expect(&out);
    assert_eq!(with["at"], plain["at"], "the snapshot unchanged");
    assert_eq!(with["pools"], plain["pools"]);
    assert_eq!(with["usage"]["day_totals"][0]["factory"], "acme-web");
    assert_eq!(with["usage"]["day_totals"][0]["input"], 7);
}

/// A factory held at its token budget says the spec's reason (`limits,
/// later`), and the command prints it: the snapshot the loop wrote is what
/// the report shows, so the words are the loop's own.
#[test]
fn the_status_says_a_factory_has_spent_its_token_budget() {
    let d = dir();
    write(
        d.path(),
        "status.json",
        r#"{"at":1763000000,"pools":[{"name":"main","ceiling":4,"max_wait":86400,
            "factories":[{"name":"acme-web","priority":"normal","tag":"v0.1.0","running":2,
              "cycles":2,"plan":true,"why":"token budget spent","held":0,
              "problem":null,"limit_at":1763000000}]}]}"#,
    );
    let (code, out, err) = run(&[Path::new("status"), Path::new("--state"), d.path()]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.contains("allowed 2, plan on: token budget spent"),
        "{out}"
    );

    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).expect(&out);
    assert_eq!(v["pools"][0]["factories"][0]["why"], "token budget spent");
    assert_eq!(v["pools"][0]["factories"][0]["cycles"], 2, "what runs");
}

fn dir() -> TestDir {
    TestDir::new("industry-status")
}

/// `--line` prints the line's records alone, one column per factory, so the
/// table of a measurement comes from one command.
#[test]
fn the_line_table_comes_from_one_command() {
    let d = dir();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let record = serde_json::json!({
        "factory": "tehas",
        "at": now,
        "fresh_for": 900,
        "queue": {
            "read_at": now,
            "slots": { "lanes": 3, "allowed": null, "busy": 0 },
            "counts": { "can_start": 0, "needs_approval": 74, "waits": 0, "stuck": 11, "running": 0, "reserved": 0 },
            "oldest_approval": null,
        },
        "shift": null,
        "feed": { "on": true, "from": "TEHAS_MILLWRIGHT_FEED=\"1\" in factories/tehas/instance.env" },
    });
    let snapshot = serde_json::json!({
        "at": now,
        "pools": [],
        "lines": [
            { "factory": "tehas", "record": record, "problem": null },
            { "factory": "lab", "record": null, "problem": "no line record read" },
        ],
    });
    write(d.path(), "status.json", &snapshot.to_string());
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--line"),
    ]);
    assert_eq!(code, 0, "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "| | tehas | lab |", "{out}");
    assert!(
        out.contains("| NeedsApproval | 74 | no record: no line record read |"),
        "{out}"
    );
    assert!(out.contains("| Stuck | 11 |"), "{out}");
    assert!(out.contains("| Slots allowed | not decided |"), "{out}");

    // The table is the records alone: with --json it is a usage error.
    let (code, _, _) = run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--line"),
        Path::new("--json"),
    ]);
    assert_eq!(code, 64);
}

#[test]
fn a_status_without_line_records_has_no_table() {
    let d = dir();
    write(d.path(), "status.json", SNAPSHOT);
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--line"),
    ]);
    assert_eq!(code, 1, "{out}");
    assert!(err.contains("no line records"), "{err}");
}

#[test]
fn the_status_lists_each_skills_repository_with_its_commit() {
    let d = testing::TestDir::new("industry-status-skills");
    let commit = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";
    std::fs::write(
        d.join("REPOS"),
        format!("# a comment\nacme/skills {commit} v1.0.0 deploy review\nbroken line\n"),
    )
    .unwrap();
    let mut s: industry::status::Snapshot =
        serde_json::from_str(r#"{"at": 100, "pools": []}"#).unwrap();
    let plain = serde_json::to_value(&s).unwrap();
    assert!(plain.get("skill_repos").is_none(), "none, none written");
    industry::status::set_skill_repos(&mut s, &d);
    let text = industry::status::render(&s, 100, None);
    assert!(
        text.contains(&format!(
            "skills of acme/skills at {commit} (v1.0.0): deploy, review"
        )),
        "{text}"
    );
    assert_eq!(text.matches("skills of").count(), 1, "{text}");
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["skill_repos"][0]["commit"], commit);
    assert_eq!(json["skill_repos"][0]["ref"], "v1.0.0");
}

/// A store of the engineer in `dir` with three cycles of `tehas`: one
/// queued, one too old, one that waits on the factory, and one score of
/// the queued one's neighbour.
fn engineer_store(dir: &Path) {
    use engineer::decide::{Pull, TOO_OLD_REASON};
    let path = dir.join(engineer::STORE);
    let mut s = engineer::store::Store::open(&path).unwrap();
    let pull = |n: u64| {
        (
            Pull {
                number: n,
                url: format!("https://github.com/acme/web/pull/{n}"),
                head: format!("tehas/issue-{n}"),
                author: "tehas-bot[bot]".to_owned(),
                merged_at: 1_793_577_600 + n as i64,
            },
            n,
        )
    };
    let kept: Vec<_> = (1..=4).map(pull).collect();
    s.record_read("tehas", &kept, 1_793_577_700, 1_793_577_700)
        .unwrap();
    s.queue("tehas", 1, "s-1").unwrap();
    s.unscored("tehas", 2, TOO_OLD_REASON).unwrap();
    s.wait(
        "tehas",
        3,
        "the factory did not answer: refused",
        1_793_577_600,
    )
    .unwrap();
    s.queue("tehas", 4, "s-4").unwrap();
    drop(s);
    // The scoring writes scores; until it lands, the test writes one.
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "UPDATE cycles SET state = 'scored' WHERE pr = 4;
         INSERT INTO scores (factory, pr, rubric, rubric_commit, label, score, passed, state,
                             reason, context, scored_at)
         VALUES ('tehas', 4, 'Efficiency', 'abc123', 'efficient', 1, 1, 'checked', 'r',
                 '{\"tehas\":\"v0.25.5\"}', 1793577800);",
    )
    .unwrap();
}

fn status_with(features: &str, d: &TestDir) -> (i32, String, String) {
    write(
        d.path(),
        "status.json",
        &format!(r#"{{"at":1763000000,"pools":[],"features":{features}}}"#),
    );
    run(&[
        Path::new("status"),
        Path::new("--state"),
        d.path(),
        Path::new("--engineer"),
        d.path(),
    ])
}

#[test]
fn the_status_says_scoring_is_not_set_up_without_engineer() {
    let d = dir();
    let (code, out, err) = status_with(r#"["workshop"]"#, &d);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.contains("scoring: not set up: no [engineer] in industry.toml"),
        "{out}"
    );
    // A snapshot from before the loop named its features says nothing.
    let (_, out, _) = status_with("[]", &d);
    assert!(!out.contains("scoring"), "{out}");
}

#[test]
fn the_status_says_when_the_engineer_has_no_store_yet() {
    let d = dir();
    let (code, out, err) = status_with(r#"["engineer"]"#, &d);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("has industry-engineer run?"), "{out}");
    assert!(
        !d.path().join(engineer::STORE).exists(),
        "status made a store"
    );
}

#[test]
fn the_status_counts_the_cycles_and_names_a_factory_that_does_not_answer() {
    let d = dir();
    engineer_store(d.path());
    let (code, out, err) = status_with(r#"["engineer"]"#, &d);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.contains(
            "scoring: 2 waiting (1 for their factory, 1 to be scored), 1 scored, 0 unscored, 1 too old"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "  tehas: 1 waiting since 2026-11-02T00:00:00Z: the factory did not answer: refused"
        ),
        "{out}"
    );
}

#[test]
fn the_scores_command_prints_each_week_of_a_rubric() {
    let d = dir();
    let (code, _, err) = run(&[
        Path::new("engineer"),
        Path::new("scores"),
        Path::new("--engineer"),
        d.path(),
    ]);
    assert_eq!(code, 1, "no store, no scores of zero");
    assert!(err.contains("has industry-engineer run here?"), "{err}");

    engineer_store(d.path());
    let (code, out, err) = run(&[
        Path::new("engineer"),
        Path::new("scores"),
        Path::new("--factory"),
        Path::new("tehas"),
        Path::new("--rubric"),
        Path::new("efficiency"),
        Path::new("--engineer"),
        d.path(),
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("tehas  Efficiency  (rubric abc123)"), "{out}");
    assert!(
        out.contains("2026-11-02        1       100%  1.00"),
        "{out}"
    );

    let (code, out, _) = run(&[
        Path::new("engineer"),
        Path::new("scores"),
        Path::new("--rubric"),
        Path::new("Verbosity"),
        Path::new("--engineer"),
        d.path(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(out, "no scores yet\n");
}

#[test]
fn the_status_gives_each_factory_s_last_findings_pass() {
    let d = dir();
    engineer_store(d.path());
    let mut s = engineer::store::Store::open(&d.path().join(engineer::STORE)).unwrap();
    let held = engineer::findings::Done {
        held: Some("the factory's limit allows planning, so its own loop may run".to_owned()),
        ..engineer::findings::Done::default()
    };
    s.record_findings("tehas", &held, None, 1_793_577_600)
        .unwrap();
    drop(s);
    let (code, out, err) = status_with(r#"["engineer"]"#, &d);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.contains(
            "findings: tehas held at 2026-11-02T00:00:00Z: the factory's limit allows planning"
        ),
        "{out}"
    );
    let (_, out, _) = status_with(r#"["workshop"]"#, &d);
    assert!(out.contains("findings: not set up"), "{out}");
}
