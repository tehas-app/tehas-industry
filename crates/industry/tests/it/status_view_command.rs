//! `industry status --json` prints the view: a state of the sample's
//! snapshot prints the sample, valid under the schema in `api/`.

use std::path::{Path, PathBuf};
use std::process;

use industry_loop::status::{SkillRepo, Snapshot};
use serde_json::Value;
use testing::TestDir;
use testing::check;

const SCHEMA: &str = include_str!("../../../../api/status.schema.json");
const SAMPLE: &str = include_str!("../../../../api/status.sample.json");
/// The same document as the status command answers it with `--records`.
const RECORDS: &str = include_str!("../../../../api/status.records.json");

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
    o.remove("apis");
    let repos = serde_json::from_value(o.remove("skill_repos").unwrap()).unwrap();
    o.remove("view_lists");
    o.remove("annexes");
    (serde_json::from_value(v).expect("a snapshot"), repos)
}

/// The example settings, which name no workshop: the command asks nothing
/// of any container with them, as on a machine that is no host.
fn example_repo() -> PathBuf {
    // A copy, not the example itself: it names the gateway's listener
    // certificate at a host path no test host has, and the command whose
    // `--repo` this is loads the settings. The copy carries a certificate
    // that reads beside it.
    let d = testing::TestDir::new("industry-status-view-example");
    testing::copy_example(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &d,
        settings::adapter_cert_set,
    );
    let repo = PathBuf::from(d.path());
    std::mem::forget(d);
    repo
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
    // The annexes come from the settings beside the lists: the example
    // registers none.
    assert_eq!(
        printed["annexes"],
        serde_json::json!([]),
        "settings with no annex listed one"
    );
    // The served APIs are industry's one table (#2226), which the sample
    // shows as it stands.
    let served: serde_json::Map<String, Value> = industry::SERVED_APIS
        .iter()
        .map(|(api, v)| ((*api).to_owned(), Value::from(*v)))
        .collect();
    assert_eq!(printed["apis"], Value::Object(served));
    for field in ["skill_repos", "view_lists", "annexes"] {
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

/// `industry status --json` carries each factory's adapter row (#2506):
/// the row the factory named, its absence said as none, and a read that
/// did not answer said with its reason. A factory the loop never asked
/// carries the not_asked word, and the document stays valid under the
/// schema through all of it.
#[test]
fn the_json_status_carries_each_factory_s_adapter_row() {
    let d = TestDir::new("industry-status-adapter");
    let (snapshot, _) = snapshot_of_sample();
    let mut v = serde_json::to_value(&snapshot).unwrap();
    let rows = [
        serde_json::json!({
            "read": "row",
            "tag": "v0.9.0",
            "commit": "0123456789abcdef0123456789abcdef01234567",
            "asset_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "component_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
            "state": "ready",
            "why": null,
        }),
        serde_json::json!({
            "read": "unreadable",
            "tag": null,
            "commit": null,
            "asset_sha256": null,
            "component_sha256": null,
            "state": null,
            "why": "tehas plugin: exit 78",
        }),
    ];
    {
        let factories = v["pools"][0]["factories"].as_array_mut().unwrap();
        for (f, row) in factories.iter_mut().zip(rows.iter()) {
            f["adapter"] = row.clone();
        }
    }
    let snapshot: Snapshot = serde_json::from_value(v).expect("the snapshot reads");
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
    let factories = printed["pools"][0]["factories"].as_array().unwrap();
    assert_eq!(factories[0]["adapter"], rows[0]);
    assert_eq!(factories[1]["adapter"], rows[1]);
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
    o.remove("apis");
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

/// The records sample goes through the handler too: from a state of its
/// snapshot and a gateway's file of its own making, the command prints the
/// sample back under `usage`, valid, with the sample's every number: the
/// requests, the tokens, the timed lines and the rate sum. The one field
/// the file read cannot say is the sample's `issue`: the file's read
/// groups each line by factory, pool and model alone and leaves `issue`
/// empty. The row with an issue number is the usage database's answer,
/// which the sample also speaks; the document says so at the status
/// command, and this test is the word kept.
#[test]
fn the_records_sample_prints_through_the_command() {
    let whole = json(RECORDS);
    let row = whole["usage"]["day_totals"][0].clone();
    let requests = row["requests"].as_u64().expect("the sample's requests");
    let timed = row["timed"].as_u64().expect("the sample's timed");
    let input = row["input"].as_u64().expect("the sample's input");
    let output = row["output"].as_u64().expect("the sample's output");
    let cached = row["cached"].as_u64().expect("the sample's cached");
    let rate_sum = row["rate_sum"].as_u64().expect("the sample's rate_sum");
    assert!(timed > 0 && requests >= timed, "the sample's row of lines");
    let (per_in, per_out, per_cached) = (input / timed, output / timed, cached / timed);
    assert_eq!(
        (per_in * timed, per_out * timed, per_cached * timed),
        (input, output, cached),
        "the sample's tokens do not split over its timed lines: change the lines here with it"
    );
    let rate = rate_sum / timed;
    assert_eq!(
        rate * timed,
        rate_sum,
        "the sample's rate_sum does not split over its timed lines"
    );
    // The rate of a timed line is its output over the run from the answer's
    // headers to its end, in tokens per second times a thousand: the run
    // that says the sample's rate is the sample's output over it.
    let ms = per_out * 1_000_000 / rate;
    assert_eq!(
        rate * ms,
        per_out * 1_000_000,
        "the sample's rate stands on no whole run of the clock"
    );

    let d = TestDir::new("industry-status-records-sample");
    let mut v = whole.clone();
    let o = v.as_object_mut().unwrap();
    o.remove("usage");
    o.remove("api");
    o.remove("apis");
    o.remove("skill_repos");
    o.remove("view_lists");
    let snapshot: Snapshot = serde_json::from_value(v).expect("the records sample's snapshot");
    industry_loop::save_status(&d, &snapshot).unwrap();

    let began = chrono::Utc::now();
    let stamp = began.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let ended = (chrono::DateTime::parse_from_rfc3339(&stamp).unwrap()
        + chrono::TimeDelta::milliseconds(i64::try_from(ms).expect("a run of the clock")))
    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let head = format!(
        "\"time\":\"{stamp}\",\"caller\":{},\"pool\":{},\"model\":{},\"status\":200,",
        row["factory"], row["pool"], row["model"]
    );
    let mut lines = String::new();
    for _ in 0..timed {
        lines.push_str(&format!(
            "{{{head}\"stream\":true,\"usage\":\"counted\",\"input\":{per_in},\"output\":{per_out},\"cached\":{per_cached},\"ended\":\"{ended}\"}}\n"
        ));
    }
    for _ in timed..requests {
        lines.push_str(&format!("{{{head}\"stream\":false,\"usage\":\"none\"}}\n"));
    }
    let records = d.join("records.jsonl");
    std::fs::write(&records, lines).unwrap();
    let state = d.to_path_buf();
    let repo = example_repo();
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
    let mut printed = json(&out);
    valid(&printed);

    let day = began.format("%Y-%m-%d").to_string();
    let hour = began.format("%Y-%m-%dT%H").to_string();
    assert_eq!(printed["usage"]["day"], serde_json::json!(day));
    assert_eq!(printed["usage"]["hour"], serde_json::json!(hour));
    assert_eq!(printed["usage"]["unreadable"], serde_json::json!(0));
    assert_eq!(printed["usage"]["first_error"], Value::Null);
    let mut want = row.clone();
    want["issue"] = Value::Null; // the file's read knows no issue: see above
    want["at"] = Value::from(day);
    assert_eq!(
        printed["usage"]["day_totals"],
        serde_json::json!([want.clone()])
    );
    want["at"] = Value::from(hour);
    assert_eq!(printed["usage"]["hour_totals"], serde_json::json!([want]));

    // The snapshot part: the sample's own fields printed back, the machine
    // port's two owned by no state, and the totals checked above gone.
    printed.as_object_mut().unwrap().remove("usage");
    for field in ["skill_repos", "view_lists"] {
        printed.as_object_mut().unwrap().remove(field);
    }
    let mut want = whole;
    let w = want.as_object_mut().unwrap();
    w.remove("usage");
    w.remove("skill_repos");
    w.remove("view_lists");
    assert_eq!(printed, want);
}
