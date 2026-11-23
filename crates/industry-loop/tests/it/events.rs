//! The events the loop raises from its polls, push equals pull: each event
//! is raised once, from the factory it names, and the witness's next answer,
//! read through the factory API, gives the same name, key and values.

use std::sync::{Arc, Mutex};

use decision::Priority;
use factory_api::{History, LimitShow};
use industry_loop::tick::{Memory, raise_events, tick};
use serde_json::{Value, json};
use wire::events::witness::{Witness, line_events};
use wire::events::{Builder, Dispatcher, Envelope, Heard, Name, rfc3339};

use super::r#loop::{Fake, Machine, T, machine, ok, settings, shown, status};

const HISTORY: &str = include_str!("../../../../vendor/tehas/api/history.sample.json");

/// The sample's lines whose cursor ends in one of `seqs`, as tehas prints a
/// read.
fn history(seqs: &[u64]) -> Value {
    let mut v: Value = serde_json::from_str(HISTORY).unwrap();
    let runs: Vec<Value> = v["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            let cursor = r["cursor"].as_str().unwrap();
            seqs.contains(&cursor.rsplit('-').next().unwrap().parse().unwrap())
        })
        .cloned()
        .collect();
    match runs.last() {
        Some(last) => v["next"] = last["cursor"].clone(),
        None => {
            v.as_object_mut().unwrap().remove("next");
        }
    }
    v["runs"] = Value::Array(runs);
    v
}

type Kept = Arc<Mutex<Vec<Envelope>>>;

/// A dispatcher whose one listener keeps every envelope.
fn recording() -> (Dispatcher, Kept) {
    let heard = Kept::default();
    let h = heard.clone();
    let mut b = Builder::new();
    b.on_any("record", 0, move |e| {
        h.lock().unwrap().push(e.clone());
        Heard::Go
    });
    (b.build(), heard)
}

/// Each envelope as "source name key".
fn said(heard: &Kept) -> Vec<String> {
    heard
        .lock()
        .unwrap()
        .drain(..)
        .map(|e| {
            format!(
                "{} {} {}",
                e.source.as_ref().unwrap().as_str(),
                e.event.name().as_str(),
                e.key.as_str()
            )
        })
        .collect()
}

/// The cycle's envelopes only, kept by `heard`, as [`said`] gives them; the
/// limit's are another test's.
fn cycles(heard: &Kept) -> Vec<String> {
    heard
        .lock()
        .unwrap()
        .retain(|e| e.event.name() != Name::LimitChanged);
    said(heard)
}

/// One turn and its events.
async fn turn(fake: &Fake, m: &mut Memory, at: i64, events: &Dispatcher) -> Vec<String> {
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut log = tick(fake, &s, None, m, at).await;
    log.extend(raise_events(fake, m, at, events).await);
    log
}

fn running_12() -> factory_api::factory::Output {
    status(|v| v["running"] = json!([{"issue": 12, "since": "2025-10-17T11:20:00Z"}]))
}

#[tokio::test]
async fn a_cycle_s_start_and_end_are_raised_once_and_are_what_its_history_line_shows() {
    let fake = Fake::default().with(
        "a",
        Machine {
            status: running_12(),
            history: ok(&history(&[1])),
            ..machine()
        },
    );
    let (events, heard) = recording();
    let mut m = Memory::default();

    // Seen running: its start is raised. The first history read only sets
    // where the next one starts.
    turn(&fake, &mut m, T, &events).await;
    assert!(fake.take().contains(&"a: history --json".to_owned()));
    heard
        .lock()
        .unwrap()
        .retain(|e| e.event.name() != Name::LimitChanged);
    let pushed_start = heard.lock().unwrap()[0].clone();
    assert_eq!(cycles(&heard), ["a cycle.started 12@2025-10-17T11:20:00Z"]);

    // Still running: nothing new, and history is not read again.
    turn(&fake, &mut m, T + 30, &events).await;
    assert!(cycles(&heard).is_empty());
    assert!(!fake.take().iter().any(|c| c.contains("history")));

    // It ended: history is read after the kept cursor, in the same turn.
    fake.set("a", |mm| {
        mm.status = status(|_| {});
        mm.history = ok(&history(&[2]));
    });
    turn(&fake, &mut m, T + 60, &events).await;
    assert!(
        fake.take()
            .contains(&"a: history --json --after 1760700000-12-1".to_owned())
    );
    heard
        .lock()
        .unwrap()
        .retain(|e| e.event.name() != Name::LimitChanged);
    let pushed: Vec<Envelope> = heard.lock().unwrap().clone();
    assert_eq!(
        cycles(&heard),
        [
            "a cycle.parked 12@2025-10-17T11:20:00Z",
            "a cycle.ended 12@2025-10-17T11:20:00Z",
        ]
    );

    // Pull: the line, read later through the factory API, witnesses the same
    // three events, with the same keys and values.
    let line = History::parse(&history(&[2]).to_string()).unwrap();
    let pulled: Vec<Envelope> = line_events(&line.cycles[0])
        .unwrap()
        .into_iter()
        .map(|e| Envelope::of(e).unwrap())
        .collect();
    let mut all = vec![pushed_start];
    all.extend(pushed);
    assert_eq!(all.len(), pulled.len());
    for (push, pull) in all.iter().zip(&pulled) {
        assert_eq!(push.event, pull.event);
        assert_eq!(push.key, pull.key);
        assert_eq!(push.at, pull.at);
    }

    // The same line read again raises nothing.
    turn(&fake, &mut m, T + 400, &events).await;
    assert!(cycles(&heard).is_empty());
}

#[tokio::test]
async fn a_cycle_that_started_and_ended_between_two_turns_is_raised_from_history() {
    let fake = Fake::default().with(
        "a",
        Machine {
            history: ok(&history(&[1])),
            ..machine()
        },
    );
    let (events, heard) = recording();
    let mut m = Memory::default();
    turn(&fake, &mut m, T, &events).await;
    fake.set("a", |mm| mm.history = ok(&history(&[3])));
    // Before API_EVERY nothing asks for history: no cycle left.
    turn(&fake, &mut m, T + 30, &events).await;
    heard.lock().unwrap().clear();
    let log = turn(&fake, &mut m, T + 300, &events).await;
    assert_eq!(
        cycles(&heard),
        [
            "a cycle.started 9@2025-10-17T11:21:00Z",
            "a cycle.parked 9@2025-10-17T11:21:00Z",
            "a cycle.ended 9@2025-10-17T11:21:00Z",
        ]
    );
    // Line 2 was not read: the log says it is missing.
    assert!(
        log.iter().any(|l| l
            == "a: history lines 2 to 2 were trimmed before industry read them; no event for them"),
        "{log:?}"
    );
}

#[tokio::test]
async fn a_limit_industry_sets_is_raised_once_and_is_what_the_next_read_shows() {
    let fake = Fake::default().with(
        "a",
        Machine {
            shown: shown(&json!({"state": "ok", "cycles": 1, "plan": true, "until": "2027-01-15T07:59:00Z", "reason": "industry: nothing waiting"})),
            ..machine()
        },
    );
    let (events, heard) = recording();
    let mut m = Memory::default();

    // The limit read is the first one known; the limit set is another (its
    // reason), so it is raised, keyed on the turn's time.
    turn(&fake, &mut m, T, &events).await;
    let pushed = heard.lock().unwrap()[0].clone();
    assert_eq!(
        said(&heard),
        ["a factory.limit-changed 2027-01-15T08:00:00Z"]
    );
    let data = serde_json::to_value(&pushed).unwrap()["data"].clone();
    assert_eq!(
        data,
        json!({"state": "ok", "cycles": 1, "plan": true,
               "until": "2027-01-15T08:01:30Z", "reason": "industry: room given"})
    );

    // Pull: the factory shows that limit. The witness raises nothing for it,
    // and its values are the ones pushed.
    let next = json!({"api": 1, "state": "ok", "cycles": 1, "plan": true,
                      "until": "2027-01-15T08:01:30Z", "reason": "industry: room given"});
    fake.set("a", |mm| mm.shown = ok(&next));
    turn(&fake, &mut m, T + 30, &events).await;
    assert!(said(&heard).is_empty());
    let read = LimitShow::parse(&next.to_string()).unwrap().limit;
    assert_eq!(
        (
            read.cycles,
            read.plan,
            read.reason.as_deref(),
            read.until.map(|t| rfc3339::text(&t))
        ),
        (
            data["cycles"].as_u64().map(|c| c as u32),
            data["plan"].as_bool(),
            data["reason"].as_str(),
            data["until"].as_str().map(str::to_owned)
        )
    );

    // The renewal a minute on moves only `until`: no event.
    fake.set("a", |mm| {
        mm.shown = shown(&json!({"state": "ok", "cycles": 1, "plan": true,
                                 "until": "2027-01-15T08:02:30Z", "reason": "industry: room given"}));
    });
    turn(&fake, &mut m, T + 60, &events).await;
    assert!(fake.take().iter().any(|c| c.contains("limit set")));
    assert!(said(&heard).is_empty());
}

#[tokio::test]
async fn a_limit_a_person_sets_is_raised_from_the_poll_that_sees_it() {
    let room = json!({"state": "ok", "cycles": 1, "plan": true,
                      "until": "2027-01-15T08:01:30Z", "reason": "industry: room given"});
    let fake = Fake::default().with(
        "a",
        Machine {
            shown: shown(&room),
            ..machine()
        },
    );
    let (events, heard) = recording();
    let mut m = Memory::default();
    turn(&fake, &mut m, T, &events).await;
    assert!(
        said(&heard).is_empty(),
        "the first limit known and the same one set"
    );

    // A person sets another limit with an expiry; the loop reads it before
    // its own next send.
    let person = json!({"state": "ok", "cycles": 3, "plan": false,
                        "until": "2027-01-15T09:00:00Z", "reason": "hand"});
    fake.set("a", |mm| mm.shown = shown(&person));
    turn(&fake, &mut m, T + 30, &events).await;
    let pushed = heard.lock().unwrap()[0].clone();
    assert_eq!(
        said(&heard),
        ["a factory.limit-changed 2027-01-15T08:00:30Z"]
    );
    assert_eq!(pushed.event.name(), Name::LimitChanged);

    // Pull: a witness that knew the limit before, reading the factory's
    // limit now, sees the same change with the same values.
    let mut w = Witness::default();
    let mut r = room.clone();
    r["api"] = json!(1);
    let before = LimitShow::parse(&r.to_string()).unwrap().limit;
    w.limit_read(
        &before,
        true,
        rfc3339::parse("2027-01-15T08:00:00Z").unwrap(),
    );
    let mut p = person.clone();
    p["api"] = json!(1);
    let now = LimitShow::parse(&p.to_string()).unwrap().limit;
    let pulled = w
        .limit_read(&now, true, rfc3339::parse("2027-01-15T08:00:30Z").unwrap())
        .map(|e| Envelope::of(e).unwrap())
        .unwrap();
    assert_eq!(pulled.event, pushed.event);
    assert_eq!(pulled.key, pushed.key);
}
