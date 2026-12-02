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
/// the view lists, which the command reads from the workshop's own state
/// on the machine port, so no run of the binary can fake that read.
fn snapshot_of_sample() -> (Snapshot, Vec<SkillRepo>) {
    let mut v = json(SAMPLE);
    let o = v.as_object_mut().unwrap();
    o.remove("api");
    let repos = serde_json::from_value(o.remove("skill_repos").unwrap()).unwrap();
    o.remove("view_lists");
    (serde_json::from_value(v).expect("a snapshot"), repos)
}

/// The example settings, which name no workshop: the command asks nothing
/// of any container with them, as on a machine that is no host.
fn example_repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example")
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
    industry_loop::save_status(&d, &snapshot).unwrap();
    let state = d.to_path_buf();
    let repo = example_repo();
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--repo"),
        &repo,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let mut printed = json(&out);
    valid(&printed);
    let mut sample = json(SAMPLE);
    // The skills come from this machine's record and the view lists from
    // a container no test can fake: the print keeps their shape, which
    // the schema check holds, and the snapshot is compared whole.
    assert_eq!(
        printed["view_lists"],
        serde_json::json!([]),
        "settings with no workshop printed words"
    );
    for field in ["skill_repos", "view_lists"] {
        printed.as_object_mut().unwrap().remove(field);
        sample.as_object_mut().unwrap().remove(field);
    }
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
        Path::new("--repo"),
        &repo,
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
    let repo = example_repo();
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--repo"),
        &repo,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let printed = json(&out);
    valid(&printed);
    assert_eq!(printed["events"], serde_json::json!([good]));
}

/// The no-fake truth of the read, from the command: settings that name no
/// workshop say no views with no words, and the command prints. The
/// container read itself, and what a file that does not read says, are
/// pinned in `industry-host`'s tests, on the machine port's fake.
#[test]
fn settings_with_no_workshop_say_no_views() {
    let d = TestDir::new("industry-status-view-lists");
    let (snapshot, _) = snapshot_of_sample();
    industry_loop::save_status(&d, &snapshot).unwrap();
    let state = d.to_path_buf();
    let repo = example_repo();
    let (code, out, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--repo"),
        &repo,
        Path::new("--json"),
    ]);
    assert_eq!(code, 0, "{err}");
    let printed = json(&out);
    valid(&printed);
    assert_eq!(
        printed["view_lists"],
        serde_json::json!([]),
        "settings with no workshop printed words"
    );
}

/// `--repo` whose settings do not read stops the command, 78 as any
/// malformed setting does: the lists would be said against settings that
/// are not there.
#[test]
fn malformed_settings_stop_the_command() {
    let d = TestDir::new("industry-status-bad-settings");
    let (snapshot, _) = snapshot_of_sample();
    industry_loop::save_status(&d, &snapshot).unwrap();
    let state = d.to_path_buf();
    let repo = d.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("industry.toml"), "backend = 3\n").unwrap();
    let (code, _, err) = run(&[
        Path::new("status"),
        Path::new("--state"),
        &state,
        Path::new("--repo"),
        &repo,
        Path::new("--json"),
    ]);
    assert_eq!(
        code, 78,
        "malformed settings did not stop the command: {err}"
    );
    assert!(err.contains("malformed"), "the failure said nothing: {err}");
}
