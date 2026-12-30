//! The JSON samples of Obeya's answers in `tests/samples/obeya/`: what the
//! routes answer now, written by the tests that call them. tehas-obeya
//! copies them and parses each through its own client, so the two sides
//! cannot drift apart unseen. `UPDATE_OBEYA_SAMPLES=1 cargo test` writes
//! them again; without it a sample that differs fails its test.

use std::path::PathBuf;

use serde_json::Value;

pub const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/samples/obeya");

/// Every sample, by name. A test writes each one, and the directory holds
/// these and its README alone, so a sample no test writes any more fails
/// [`the_directory_holds_every_sample_and_no_other`] and is not left for
/// tehas-obeya to read as current. `config.json` and `install.json` are
/// written by service-containers' tests (`crates/service-containers/tests/it/obeya.rs`).
pub const ALL: &[&str] = &[
    "act.answer.not-allowed.json",
    "act.answer.not-yours.json",
    "act.answer.nothing-waits.json",
    "act.answer.recorded.json",
    "act.answer.words.json",
    "act.close.json",
    "act.close.refused.json",
    "act.json",
    "act.pending.refused.json",
    "act.refused.json",
    "act.reply.json",
    "activity.json",
    "activity.unread.json",
    "apply.json",
    "apply.stale.json",
    "change.json",
    "comment.ask.json",
    "comment.json",
    "config.json",
    "debug.json",
    "error.key.json",
    "error.not-on.json",
    "error.reader.json",
    "error.session.json",
    "events.envelopes.sse",
    "events.sse",
    "file.json",
    "file.problem.json",
    "fragment.json",
    "install.json",
    "move.json",
    "plan.json",
    "prepare.json",
    "prepare.refused.json",
    "queue.json",
    "queue.unsure.json",
    "release.gained.json",
    "release.json",
    "release.refused.json",
    "releases.json",
    "releases.left-out.json",
    "releases.prepared.json",
    "releases.rolling.json",
    "releases.unplanned.json",
    "releases.unread.json",
    "report.can.false.json",
    "report.can.json",
    "report.json",
    "report.refused.json",
    "serves.json",
    "session.json",
    "signout.json",
    "skills.json",
    "skills.missing.json",
    "take.json",
    "take.refused.json",
    "text.frozen.json",
    "text.json",
    "ticket.changes-unread.json",
    "ticket.json",
    "ticket.missing.json",
    "ticket.ready.json",
    "ticket.running.json",
    "ticket.phase.json",
    "ticket.stopped.json",
    "tickets.json",
    "tickets.left-out.json",
    "tickets.phase.json",
    "tickets.unread.json",
    "who.factory.json",
    "who.json",
    "who.not-on.json",
    "withdraw.json",
];

/// The time every sample says it was read: the answers carry the clock.
pub const READ_AT: &str = "2026-11-18T12:00:00Z";

fn updating() -> bool {
    std::env::var("UPDATE_OBEYA_SAMPLES").is_ok_and(|v| v == "1")
}

/// `v` with what changes from run to run made fixed: the read times and
/// ages, the frame session, and the times of the person's own chat rows.
/// The board's basis stays: it is a digest of the board alone.
pub fn steady(mut v: Value) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    match (k.as_str(), &*x) {
                        ("generatedAt", Value::String(_)) => *x = Value::from(READ_AT),
                        ("age", Value::Number(_)) => *x = Value::from(0),
                        ("session", Value::String(_)) => *x = Value::from("a-frame-session"),
                        // A press waiting on the factory, timed by the clock.
                        ("pending", Value::Object(_)) => x["at"] = Value::from(0),
                        // The person's own chat on the ticket page, timed
                        // by the clock when the press was made.
                        ("chat", Value::Array(rows)) => {
                            let mut rows = rows.clone();
                            for r in &mut rows {
                                if r["at"].is_number() {
                                    r["at"] = Value::from(0);
                                }
                            }
                            *x = Value::Array(rows);
                        }
                        _ => walk(x),
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut v);
    v
}

fn path(name: &str) -> PathBuf {
    PathBuf::from(DIR).join(name)
}

/// Text sample `name` is `text`, or is written as it when updating.
pub fn check_text(name: &str, text: &str) {
    assert!(
        ALL.contains(&name),
        "{name} is no sample: add it to samples::ALL, so the directory check knows it"
    );
    let p = path(name);
    if updating() {
        std::fs::create_dir_all(DIR).unwrap();
        std::fs::write(&p, text).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(&p).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Run the test with UPDATE_OBEYA_SAMPLES=1 to write it.",
            p.display()
        )
    });
    assert!(
        kept == text,
        "{} drifted from what the route answers. If the change is meant, run the test \
         with UPDATE_OBEYA_SAMPLES=1 and copy the samples into tehas-obeya.\n--- kept\n{kept}\n--- now\n{text}",
        p.display()
    );
}

/// JSON sample `name` is `v` with [`steady`] applied.
pub fn check(name: &str, v: Value) {
    let mut text = serde_json::to_string_pretty(&steady(v)).unwrap();
    text.push('\n');
    check_text(name, &text);
}

#[test]
fn the_directory_holds_every_sample_and_no_other() {
    let mut there: Vec<String> = std::fs::read_dir(DIR)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != "README.md")
        .collect();
    there.sort();
    let mut named: Vec<String> = ALL.iter().map(|n| (*n).to_owned()).collect();
    named.sort();
    assert_eq!(
        there, named,
        "the samples in {DIR} and samples::ALL differ: write the missing ones with \
         UPDATE_OBEYA_SAMPLES=1, and remove a file no test writes"
    );
}
