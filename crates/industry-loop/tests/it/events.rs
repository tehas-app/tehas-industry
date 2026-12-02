//! The events the loop raises from its polls, push equals pull: each event
//! is raised once, from the factory it names, and the witness's next answer,
//! read through the factory API, gives the same name, key and values.

use std::sync::{Arc, Mutex};

use decision::Priority;
use factory_api::{History, LimitShow};
use industry_loop::tick::{Memory, raise_events, tick};
use industry_loop::usage_db::UsageDb;
use serde_json::{Value, json};
use wire::events::witness::{LimitSource, Witness, line_events};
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
        .retain(|e| e.event.name() != Name::FactoryLimitChanged);
    said(heard)
}

/// How many times the factory's history was read since the last take. The
/// command line is factory-api's to pin; this asks only whether it was read.
fn history_reads(fake: &Fake) -> usize {
    fake.take()
        .iter()
        .filter(|c| {
            c.split(": ")
                .nth(1)
                .is_some_and(|a| a.starts_with("history"))
        })
        .count()
}

/// One turn and its events.
async fn turn(fake: &Fake, m: &mut Memory, at: i64, events: &Dispatcher) -> Vec<String> {
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut log = tick(fake, &s, None, &UsageDb, m, at).await;
    log.extend(raise_events(fake, m, at, events).await);
    log
}

/// The sample's second line, cycle `12-2`, as `tehas status` shows it
/// while it runs: with the id its history line will carry.
fn running_12() -> factory_api::factory::Output {
    status(|v| {
        v["running"] = json!([{"issue": 12, "cycle": "12-2", "since": "2025-10-17T11:20:00Z",
                               "how": "hand"}])
    })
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
    assert_eq!(history_reads(&fake), 1);
    heard
        .lock()
        .unwrap()
        .retain(|e| e.event.name() != Name::FactoryLimitChanged);
    let pushed_start = heard.lock().unwrap()[0].clone();
    assert_eq!(cycles(&heard), ["a cycle.started 12-2"]);

    // Still running: nothing new, and history is not read again.
    turn(&fake, &mut m, T + 30, &events).await;
    assert!(cycles(&heard).is_empty());
    assert_eq!(history_reads(&fake), 0);

    // It ended: history is read after the kept cursor, in the same turn.
    fake.set("a", |mm| {
        mm.status = status(|_| {});
        mm.history = ok(&history(&[2]));
    });
    turn(&fake, &mut m, T + 60, &events).await;
    assert_eq!(history_reads(&fake), 1);
    heard
        .lock()
        .unwrap()
        .retain(|e| e.event.name() != Name::FactoryLimitChanged);
    let pushed: Vec<Envelope> = heard.lock().unwrap().clone();
    assert_eq!(
        cycles(&heard),
        ["a cycle.parked 12-2", "a cycle.ended 12-2",]
    );

    // Pull: the line, read later through the factory API, witnesses the same
    // three events, with the same keys and values.
    let line = History::parse(&history(&[2]).to_string()).unwrap();
    let pulled: Vec<Envelope> = line_events(&line.cycles[0])
        .unwrap()
        .into_iter()
        .map(|e| wire::events::envelope(e).unwrap())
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
            "a cycle.started 9-1",
            "a cycle.parked 9-1",
            "a cycle.ended 9-1",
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
        json!({"set": "2027-01-15T08:00:00Z", "state": "ok", "cycles": 1, "plan": true,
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
            read.until
                .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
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
    assert_eq!(pushed.event.name(), Name::FactoryLimitChanged);

    // Pull: a witness that knew the limit before, reading the factory's
    // limit now, sees the same change with the same values.
    let mut w = Witness::default();
    let mut r = room.clone();
    r["api"] = json!(1);
    let before = LimitShow::parse(&r.to_string()).unwrap().limit;
    w.limit_read(&before, LimitSource::Limit, time("2027-01-15T08:00:00Z"));
    let mut p = person.clone();
    p["api"] = json!(1);
    let now = LimitShow::parse(&p.to_string()).unwrap().limit;
    let pulled = w
        .limit_read(&now, LimitSource::Limit, time("2027-01-15T08:00:30Z"))
        .map(|e| wire::events::envelope(e).unwrap())
        .unwrap();
    assert_eq!(pulled.event, pushed.event);
    assert_eq!(pulled.key, pushed.key);
}

#[tokio::test]
async fn a_history_that_does_not_read_is_said_once_and_the_limit_s_events_go_on() {
    let fake = Fake::default().with(
        "a",
        Machine {
            history: failed_output(1, "store busy"),
            ..machine()
        },
    );
    let (events, heard) = recording();
    let mut m = Memory::default();
    let mut lines = Vec::new();
    lines.extend(turn(&fake, &mut m, T, &events).await);
    // The limit set on the first turn is raised though history failed.
    assert_eq!(
        said(&heard),
        ["a factory.limit-changed 2027-01-15T08:00:00Z"]
    );
    // Not JSON, past API_EVERY: still one line for the whole outage.
    fake.set("a", |mm| mm.history = ok_text("not json"));
    lines.extend(turn(&fake, &mut m, T + 300, &events).await);
    lines.extend(turn(&fake, &mut m, T + 600, &events).await);
    let unread: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("history not read"))
        .collect();
    assert_eq!(unread.len(), 1, "{lines:?}");
    // A person's limit is still raised while history does not read.
    fake.set("a", |mm| {
        mm.shown = shown(&json!({"state": "ok", "cycles": 3, "plan": false,
                                 "until": "2027-01-15T09:00:00Z", "reason": "hand"}));
    });
    heard.lock().unwrap().clear();
    turn(&fake, &mut m, T + 630, &events).await;
    assert_eq!(
        said(&heard),
        ["a factory.limit-changed 2027-01-15T08:10:30Z"]
    );
    // It reads again: said once.
    fake.set("a", |mm| mm.history = ok(&history(&[1])));
    let log = turn(&fake, &mut m, T + 900, &events).await;
    assert_eq!(
        log.iter().filter(|l| *l == "a: history read again").count(),
        1,
        "{log:?}"
    );
}

fn failed_output(status: i32, stderr: &str) -> factory_api::factory::Output {
    factory_api::factory::Output {
        status: Some(status),
        stdout: Vec::new(),
        stderr: stderr.to_owned(),
        stderr_bytes: 0,
    }
}

fn ok_text(text: &str) -> factory_api::factory::Output {
    factory_api::factory::Output {
        status: Some(0),
        stdout: text.as_bytes().to_vec(),
        stderr: String::new(),
        stderr_bytes: 0,
    }
}

/// The status listener keeps what the loop raised for the snapshot, the
/// newest `EVENTS_KEPT` in the order raised, each with its factory, and a
/// listener's stop after it hides none of them.
#[tokio::test]
async fn the_snapshot_keeps_the_newest_events_raised() {
    use industry_loop::status::Recent;
    use wire::status::EVENTS_KEPT;
    let fake = Fake::default().with(
        "a",
        Machine {
            status: running_12(),
            history: ok(&history(&[1])),
            ..machine()
        },
    );
    let recent = Recent::default();
    let mut b = Builder::new();
    recent.listen(&mut b);
    b.on_any("stops", i16::MAX - 1, |_| Heard::Stop);
    let events = b.build();
    let mut m = Memory::default();
    turn(&fake, &mut m, T, &events).await;
    let kept = recent.envelopes();
    let names: Vec<String> = kept.iter().filter_map(wire::events::id).collect();
    assert!(
        names.contains(&"a cycle.started 12-2".to_owned()),
        "{names:?}"
    );
    assert!(kept.iter().all(|e| e.source.is_some()));

    // Past the bound, the oldest go first.
    let more = Recent::default();
    let mut b = Builder::new();
    more.listen(&mut b);
    let d = b.build();
    let at = rfc3339::read("2026-11-22T11:20:00Z").unwrap();
    let source = wire::events::Source::new("a").unwrap();
    for n in 1..=(EVENTS_KEPT as u64 + 3) {
        let blueprint = wire::events::BlueprintNo::new(n).unwrap();
        let p = wire::events::CycleStarted::new(
            wire::events::CycleId::new(blueprint, std::num::NonZeroU32::MIN).unwrap(),
            blueprint,
            at,
            wire::events::How::Hand,
        );
        d.raise_envelope(&Envelope::new(p).from(source.clone()));
    }
    let kept = more.envelopes();
    assert_eq!(kept.len(), EVENTS_KEPT);
    assert_eq!(kept[0].key.as_str(), "4-1");
}

/// A time as the factory API's readers give it.
fn time(text: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(text)
        .unwrap()
        .with_timezone(&chrono::Utc)
}
