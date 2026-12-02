//! `industry status --json` prints the view: a state of the sample's
//! snapshot prints the sample, valid under the schema in `api/`.

use std::path::{Path, PathBuf};
use std::process;

use industry_loop::status::{SkillRepo, Snapshot};
use serde_json::Value;
use testing::TestDir;
use testing::schema::check;

const SCHEMA: &str = include_str!("../../../../api/status.schema.json");
const SAMPLE: &str = include_str!("../../../../api/status.sample.json");

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("JSON")
}

fn valid(v: &Value) {
    let errors = check(&json(SCHEMA), v);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The sample less what the loop does not keep: the version, which the view
/// adds, the skills repositories, which come from the host's record, and
/// the view lists, which the command reads from the poll's file under the
/// state.
fn snapshot_of_sample() -> (Snapshot, Vec<SkillRepo>, Vec<wire::view_list::Entry>) {
    let mut v = json(SAMPLE);
    let o = v.as_object_mut().unwrap();
    o.remove("api");
    let repos = serde_json::from_value(o.remove("skill_repos").unwrap()).unwrap();
    let lists = serde_json::from_value(o.remove("view_lists").unwrap()).unwrap();
    (serde_json::from_value(v).expect("a snapshot"), repos, lists)
}

fn run(args: &[&Path]) -> (i32, String, String) {
    let out = process::Command::new(PathBuf::from(env!("CARGO_BIN_EXE_industry")))
        .args(args)
        .output()
        .expect("the command runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The command prints the view: a state of the sample's snapshot prints the
/// sample, valid under the schema, with the skills this machine's record
/// names in place of the sample's. With `--records` the totals come under
/// `usage`, valid too.
#[test]
fn the_command_prints_the_sample() {
    let d = TestDir::new("industry-status-view");
    let (snapshot, _, lists) = snapshot_of_sample();
    industry_loop::save_status(&d, &snapshot).unwrap();
    std::fs::write(
        d.join(wire::view_list::FILE),
        serde_json::to_vec(&lists).unwrap(),
    )
    .unwrap();
    let state = d.to_path_buf();
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let mut printed = json(&out);
    valid(&printed);
    let sample = json(SAMPLE);
    printed["skill_repos"] = sample["skill_repos"].clone();
    assert_eq!(printed, sample);

    let stamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let records = d.join("records.jsonl");
    std::fs::write(
        &records,
        format!(
            "{{\"time\":\"{stamp}\",\"caller\":\"acme-web\",\"pool\":\"main\",\"model\":\"gpt\",\"status\":200,\"stream\":false,\"usage\":\"counted\",\"input\":7,\"output\":8,\"cached\":1}}\n"
        ),
    )
    .unwrap();
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--records"),
        &records,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let with = json(&out);
    valid(&with);
    assert_eq!(with["usage"]["day_totals"][0]["input"], 7);
}

/// A snapshot whose events hold one that does not read and one of an event
/// this copy does not know still prints, with neither: one bad envelope
/// never stops the view.
#[test]
fn a_snapshot_with_a_bad_event_prints_without_it() {
    let d = TestDir::new("industry-status-bad-event");
    let mut snap = json(SAMPLE);
    let o = snap.as_object_mut().unwrap();
    o.remove("api");
    o.remove("skill_repos");
    let good = snap["events"][0].clone();
    snap["events"] = serde_json::json!([
        {"api": 1, "source": "acme-web", "when": "after", "key": "a b", "at": "now",
         "event": "cycle.ended", "data": {}},
        good,
        {"api": 1, "source": "acme-web", "when": "after", "key": "7",
         "at": "2026-10-29T13:10:00Z", "event": "thing.happened", "data": {}},
    ]);
    std::fs::write(
        d.join(industry_loop::status::STATUS),
        serde_json::to_vec(&snap).unwrap(),
    )
    .unwrap();
    let state = d.to_path_buf();
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let printed = json(&out);
    valid(&printed);
    assert_eq!(printed["events"], serde_json::json!([good]));
}

/// The view lists come from the poll's file under the state: no file is
/// no views and no words, and a file that is there and does not read is
/// neither a failure nor silent: the one entry says `unreadable` and the
/// command prints.
#[test]
fn the_view_lists_file_is_said_as_it_reads() {
    let d = TestDir::new("industry-status-view-lists");
    let (snapshot, _, _) = snapshot_of_sample();
    industry_loop::save_status(&d, &snapshot).unwrap();
    let state = d.to_path_buf();
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let printed = json(&out);
    valid(&printed);
    assert_eq!(
        printed["view_lists"],
        serde_json::json!([]),
        "no file printed words"
    );

    std::fs::write(
        d.join(wire::view_list::FILE),
        b"{ the poll promised an array",
    )
    .unwrap();
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "an unreadable file stopped the command: {err}");
    let printed = json(&out);
    valid(&printed);
    assert_eq!(
        printed["view_lists"],
        serde_json::json!([{"part": wire::view_list::unreadable().part, "views": [], "at": null, "fault": "unreadable"}]),
        "the unreadable file did not say itself"
    );
}
