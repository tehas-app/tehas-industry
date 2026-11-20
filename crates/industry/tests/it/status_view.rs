//! The view `industry status --json` prints, held to its schema and sample in
//! `api/`: the samples are valid, the command prints the sample of a
//! snapshot made from it, and a reader refuses a version it does not know.

use std::path::{Path, PathBuf};
use std::process;

use industry::status::{API, SkillRepo, Snapshot, View};
use serde_json::Value;
use testing::TestDir;
use testing::schema::check;

const SCHEMA: &str = include_str!("../../../../api/status.schema.json");
const SAMPLE: &str = include_str!("../../../../api/status.sample.json");
const RECORDS: &str = include_str!("../../../../api/status.records.json");

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("JSON")
}

fn valid(v: &Value) {
    let errors = check(&json(SCHEMA), v);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The sample less what the loop does not keep: the version, which the view
/// adds, and the skills repositories, which come from the host's record.
fn snapshot_of_sample() -> (Snapshot, Vec<SkillRepo>) {
    let mut v = json(SAMPLE);
    let o = v.as_object_mut().unwrap();
    o.remove("api");
    let repos = serde_json::from_value(o.remove("skill_repos").unwrap()).unwrap();
    (serde_json::from_value(v).expect("a snapshot"), repos)
}

#[test]
fn the_samples_are_valid() {
    valid(&json(SAMPLE));
    valid(&json(RECORDS));
    assert_eq!(json(SAMPLE)["api"], API);
}

/// The check is not one that passes everything: a field the schema does
/// not name, another version and a missing field each fail it.
#[test]
fn the_schema_refuses_what_is_not_the_view() {
    let schema = json(SCHEMA);
    let mut extra = json(SAMPLE);
    extra["pools"][0]["factories"][0]["new"] = Value::Bool(true);
    let mut two = json(SAMPLE);
    two["api"] = 2.into();
    let mut lacks = json(SAMPLE);
    lacks["pools"][0]["factories"][1]
        .as_object_mut()
        .unwrap()
        .remove("why");
    for (what, v) in [("extra", extra), ("two", two), ("lacks", lacks)] {
        assert!(!check(&schema, &v).is_empty(), "{what} passed");
    }
}

/// Every field of the sample goes through the loop's snapshot and comes out
/// of the view as it went in, and the view prints nothing the sample lacks.
#[test]
fn the_view_of_the_sample_s_snapshot_is_the_sample() {
    let (snapshot, repos) = snapshot_of_sample();
    let view = View::new(snapshot, repos);
    assert_eq!(serde_json::to_value(&view).unwrap(), json(SAMPLE));
}

/// A reader of the view, the workshop's or the millwright's, reads the
/// sample, and refuses another version or none rather than guess.
#[test]
fn a_reader_takes_only_its_version() {
    let read = |v: Value| serde_json::from_value::<View>(v);
    assert!(read(json(SAMPLE)).is_ok());
    let mut two = json(SAMPLE);
    two["api"] = 2.into();
    let e = read(two).unwrap_err().to_string();
    assert!(e.contains("status api 2"), "{e}");
    let mut none = json(SAMPLE);
    none.as_object_mut().unwrap().remove("api");
    assert!(read(none).is_err(), "no api, no view");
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
    let (snapshot, _) = snapshot_of_sample();
    industry::save_status(&d, &snapshot).unwrap();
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
