//! The dispatcher and the envelope, at their interface: listeners in order,
//! a stop, faults and a caught panic handed back, no raise inside a raise,
//! and the JSON form read and written again unchanged.

use std::sync::{Arc, Mutex, OnceLock};

use wire::events::{
    Builder, CycleEnded, CycleStarted, Dispatcher, Envelope, Event, Heard, Key, LOG, LimitChanged,
    Name, Payload, Raised, Source, rfc3339,
};

fn at(text: &str) -> wire::events::At {
    rfc3339::parse(text).unwrap()
}

fn started() -> CycleStarted {
    CycleStarted {
        cycle: None,
        blueprint: 12,
        started: at("2026-11-22T11:20:00Z"),
        how: None,
        by: None,
    }
}

fn ended() -> CycleEnded {
    CycleEnded {
        cycle: None,
        blueprint: 12,
        started: at("2026-11-22T11:20:00Z"),
        ended: at("2026-11-22T13:20:00Z"),
        recorded: None,
        end: None,
        outcome: "failed".to_owned(),
        status: Some(10),
        parked: true,
        signalled: false,
        change: None,
    }
}

type Calls = Arc<Mutex<Vec<String>>>;

/// A listener that writes its id into `calls` and answers `heard`.
fn note(calls: &Calls, id: &'static str, heard: Heard) -> impl Fn(&Envelope) -> Heard + use<> {
    let calls = calls.clone();
    move |_| {
        calls.lock().unwrap().push(id.to_owned());
        heard.clone()
    }
}

#[test]
fn listeners_run_by_priority_and_in_registration_order_within_one() {
    let calls = Calls::default();
    let mut b = Builder::new();
    b.on_any("low", -5, note(&calls, "low", Heard::Go))
        .on_any("first-zero", 0, note(&calls, "first-zero", Heard::Go))
        .on_any("high", 10, note(&calls, "high", Heard::Go))
        .on_any("second-zero", 0, note(&calls, "second-zero", Heard::Go));
    let raised = b.build().raise(started());
    assert_eq!(raised, Raised::default());
    assert_eq!(
        *calls.lock().unwrap(),
        ["high", "first-zero", "second-zero", "low"]
    );
}

#[test]
fn a_typed_listener_hears_only_its_name() {
    let heard: Arc<Mutex<Vec<u64>>> = Arc::default();
    let mut b = Builder::new();
    let h = heard.clone();
    b.on::<CycleEnded>("ends", 0, move |p| {
        h.lock().unwrap().push(p.blueprint);
        Heard::Go
    });
    let d = b.build();
    d.raise(started());
    d.raise(ended());
    assert_eq!(*heard.lock().unwrap(), [12]);
}

#[test]
fn a_stop_reaches_no_later_listener() {
    let calls = Calls::default();
    let mut b = Builder::new();
    b.on_any("first", 5, note(&calls, "first", Heard::Go))
        .on_any("stopper", 3, note(&calls, "stopper", Heard::Stop))
        .on_any("later", 1, note(&calls, "later", Heard::Go));
    let raised = b.build().raise(started());
    assert_eq!(raised.stopped_by, Some("stopper"));
    assert_eq!(*calls.lock().unwrap(), ["first", "stopper"]);
}

#[test]
fn the_log_runs_first_and_a_stop_never_hides_an_event_from_it() {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let calls = Calls::default();
    let mut b = Builder::new();
    // Asking for the log's priority gets one less, so the log stays first
    // though it is registered last.
    b.on_any("stopper", i16::MAX, note(&calls, "stopper", Heard::Stop));
    let l = lines.clone();
    b.log(move |line| l.lock().unwrap().push(line.to_owned()));
    let d = b.build();
    let env = Envelope::new(ended()).from(Source::new("tehas-tehas").unwrap());
    let raised = d.raise_envelope(&env);
    assert_eq!(raised.stopped_by, Some("stopper"));
    assert_eq!(
        *lines.lock().unwrap(),
        ["tehas-tehas: event cycle.ended 12@2026-11-22T11:20:00Z at 2026-11-22T13:20:00Z"]
    );
    assert_eq!(LOG, "log");
}

#[test]
fn a_failure_and_a_panic_are_faults_and_the_next_listener_runs() {
    let calls = Calls::default();
    let mut b = Builder::new();
    b.on_any(
        "fails",
        3,
        note(&calls, "fails", Heard::Failed("no disk".to_owned())),
    )
    .on_any("panics", 2, |_| panic!("listener broke"))
    .on_any("after", 1, note(&calls, "after", Heard::Go));
    let raised = b.build().raise(started());
    assert_eq!(*calls.lock().unwrap(), ["fails", "after"]);
    assert_eq!(raised.stopped_by, None);
    let faults: Vec<(&str, &str)> = raised
        .faults
        .iter()
        .map(|f| (f.listener, f.why.as_str()))
        .collect();
    assert_eq!(
        faults,
        [("fails", "no disk"), ("panics", "panicked: listener broke")]
    );
}

#[test]
fn a_raise_inside_a_raise_is_a_fault_and_calls_no_listener() {
    // A listener has no handle on the dispatcher by design; this one smuggles
    // one in, and the raise it tries is refused.
    let cell: Arc<OnceLock<Dispatcher>> = Arc::default();
    let inner: Arc<Mutex<Option<Raised>>> = Arc::default();
    let calls = Calls::default();
    let mut b = Builder::new();
    let (c, i) = (cell.clone(), inner.clone());
    b.on::<CycleStarted>("raises", 1, move |_| {
        let nested = c.get().unwrap().raise(ended());
        *i.lock().unwrap() = Some(nested);
        Heard::Go
    });
    b.on::<CycleEnded>("ends", 0, note_typed(&calls));
    assert!(cell.set(b.build()).is_ok());
    let outer = cell.get().unwrap().raise(started());
    assert_eq!(outer, Raised::default());
    let nested = inner.lock().unwrap().clone().unwrap();
    assert_eq!(nested.faults.len(), 1);
    assert_eq!(nested.faults[0].listener, "dispatcher");
    assert!(
        calls.lock().unwrap().is_empty(),
        "no listener of the nested raise ran"
    );
    // Once the outer raise is over, raising works again.
    cell.get().unwrap().raise(ended());
    assert_eq!(*calls.lock().unwrap(), ["ends"]);
}

fn note_typed(calls: &Calls) -> impl Fn(&CycleEnded) -> Heard + use<> {
    let calls = calls.clone();
    move |_| {
        calls.lock().unwrap().push("ends".to_owned());
        Heard::Go
    }
}

#[test]
fn names_are_written_once_and_read_back() {
    for n in Name::ALL {
        assert_eq!(Name::from_word(n.as_str()), n);
        assert!(!n.gate(), "no gate in 2.0");
    }
    assert_eq!(Name::from_word("ticket.acted"), Name::Unknown);
}

#[test]
fn the_envelope_is_the_spec_s_shape_and_reads_back_unchanged() {
    let env = Envelope::new(ended()).from(Source::new("tehas-tehas").unwrap());
    let text = serde_json::to_string(&env).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        v,
        serde_json::json!({
            "api": 1, "source": "tehas-tehas", "event": "cycle.ended", "when": "after",
            "key": "12@2026-11-22T11:20:00Z", "at": "2026-11-22T13:20:00Z",
            "data": {"blueprint": 12, "started": "2026-11-22T11:20:00Z",
                     "ended": "2026-11-22T13:20:00Z", "outcome": "failed",
                     "status": 10, "parked": true}
        })
    );
    let back: Envelope = serde_json::from_str(&text).unwrap();
    assert_eq!(back, env);
    assert_eq!(serde_json::to_string(&back).unwrap(), text);
}

#[test]
fn an_unknown_name_reads_as_unknown_and_is_never_written() {
    let text = r#"{"api": 1, "event": "ticket.acted", "when": "after", "key": "12@approve@2026-11-22T13:20:00Z",
                   "at": "2026-11-22T13:20:00Z", "data": {"ticket": "12"}}"#;
    let env: Envelope = serde_json::from_str(text).unwrap();
    assert_eq!(env.event, Event::Unknown);
    assert!(serde_json::to_string(&env).is_err());
    assert!(Envelope::of(Event::Unknown).is_none());
}

#[test]
fn times_are_whole_seconds_in_utc() {
    assert!(rfc3339::parse("2026-11-22T13:20:00Z").is_some());
    assert!(rfc3339::parse("2026-11-22T13:20:00.5Z").is_none());
    assert!(rfc3339::parse("2026-11-22T15:20:00+02:00").is_none());
}

#[test]
fn keys_and_sources_are_checked() {
    assert_eq!(
        Key::join(&["12", "approve"]).unwrap().as_str(),
        "12@approve"
    );
    assert!(Key::join(&["a@b", "c"]).is_none());
    assert!(Key::new("has space").is_none());
    assert!(Key::new(&"x".repeat(201)).is_none());
    assert!(Source::new("tehas-tehas").is_some());
    assert!(Source::new("Tehas").is_none());
    assert!(Source::new("").is_none());
}

#[test]
fn a_limit_change_is_keyed_on_when_industry_saw_it_until_the_factory_prints_set() {
    let p = LimitChanged {
        set: None,
        state: factory_api::KnownLimitState::Ok,
        cycles: Some(2),
        plan: Some(true),
        until: None,
        reason: None,
        seen: Some(at("2026-11-23T08:00:30Z")),
    };
    assert_eq!(p.key().as_str(), "2026-11-23T08:00:30Z");
    let with_set = LimitChanged {
        set: Some(at("2026-11-23T08:00:00Z")),
        ..p
    };
    assert_eq!(with_set.key().as_str(), "2026-11-23T08:00:00Z");
    assert_eq!(rfc3339::text(&with_set.at()), "2026-11-23T08:00:00Z");
}

#[test]
fn every_name_is_written_and_read_back_unchanged() {
    use wire::events::{CycleParked, QuestionAsked, QuestionChoice, QuestionKind};
    let parked = CycleParked {
        cycle: None,
        blueprint: 12,
        started: at("2026-11-22T11:20:00Z"),
        at: at("2026-11-22T13:20:00Z"),
        end: None,
        step: Some("develop".to_owned()),
        cap: None,
        park_reason: Some("merge".to_owned()),
        failure_kind: None,
        failure_cause: None,
        provider: true,
        repeat: std::num::NonZeroU32::new(2),
        change: None,
    };
    let asked = QuestionAsked {
        question: 4001,
        kind: QuestionKind::Park,
        blueprint: 12,
        cycle: wire::events::CycleId::parse("12-3"),
        asked_at: at("2026-11-22T13:20:00Z"),
        choices: vec![QuestionChoice {
            choice: "retry".to_owned(),
            label: "Try again".to_owned(),
        }],
    };
    let limit = LimitChanged {
        set: Some(at("2026-11-22T13:00:00Z")),
        state: factory_api::KnownLimitState::Ok,
        cycles: Some(0),
        plan: Some(false),
        until: None,
        reason: Some("draining".to_owned()),
        seen: None,
    };
    let envelopes = [
        Envelope::new(started()),
        Envelope::new(parked),
        Envelope::new(asked),
        Envelope::new(ended()),
        Envelope::new(limit),
    ];
    let names: Vec<Name> = envelopes.iter().map(|e| e.event.name()).collect();
    assert_eq!(names, Name::ALL);
    for env in envelopes {
        let text = serde_json::to_string(&env).unwrap();
        let back: Envelope = serde_json::from_str(&text).unwrap();
        assert_eq!(back.event.name(), env.event.name(), "{text}");
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
    }
}

#[test]
fn a_known_name_whose_data_does_not_read_is_refused() {
    let text = r#"{"api": 1, "event": "cycle.ended", "when": "after", "key": "12-3",
                   "at": "2026-11-22T13:20:00Z", "data": {"blueprint": "twelve"}}"#;
    assert!(serde_json::from_str::<Envelope>(text).is_err());
}

/// A relayed event's identity is `<source> <name> <key>`, as tehas's spec
/// writes a stream of many factories' ids; without a source there is none.
#[test]
fn a_relayed_event_s_id_is_its_source_name_and_key() {
    let env = Envelope::new(ended());
    assert_eq!(env.id(), None);
    let env = env.from(Source::new("acme-web").unwrap());
    assert_eq!(
        env.id().as_deref(),
        Some("acme-web cycle.ended 12@2026-11-22T11:20:00Z")
    );
}

/// The workshop sends the events of a status view that the view read
/// before did not hold, oldest first; a first view holds none that are news.
#[test]
fn a_view_s_news_are_the_events_the_last_view_did_not_hold() {
    let web = Source::new("acme-web").unwrap();
    let api = Source::new("acme-api").unwrap();
    let old = Envelope::new(started()).from(web.clone());
    let end = Envelope::new(ended()).from(web);
    let other = Envelope::new(started()).from(api);
    let bare = Envelope::new(ended());
    let view = |events: Vec<Envelope>| {
        let mut v: wire::status::View = serde_json::from_value(serde_json::json!({
            "api": 2, "at": 0, "pools": [], "liveness": [], "alerts": [],
            "features": [], "lines": [], "disk": null, "skill_repos": [],
        }))
        .unwrap();
        v.events = events;
        v
    };
    let first = view(vec![old.clone()]);
    assert!(first.news(None).is_empty(), "a first read is not news");
    let next = view(vec![old.clone(), end.clone(), other.clone(), bare]);
    assert_eq!(next.news(Some(&first)), [end, other]);
    assert!(next.news(Some(&next)).is_empty());
    // The oldest dropped from the view makes no news either.
    let later = view(vec![old]);
    assert!(later.news(Some(&next)).is_empty());
}

/// One envelope that does not read and one of an event this copy does not
/// know are dropped from a status view, which reads with its other fields;
/// and a view holding an unknown event writes without it, never failing.
#[test]
fn a_bad_or_unknown_envelope_is_dropped_not_the_view() {
    let good = serde_json::json!({"api": 1, "source": "acme-web", "when": "after",
        "key": "12@2026-11-22T11:20:00Z", "at": "2026-11-22T11:20:00Z",
        "event": "cycle.started", "data": {"blueprint": 12, "started": "2026-11-22T11:20:00Z"}});
    let malformed = serde_json::json!({"api": 1, "source": "acme-web", "when": "after",
        "key": "has space", "at": "yesterday", "event": "cycle.started", "data": {}});
    let unknown = serde_json::json!({"api": 1, "source": "acme-web", "when": "after",
        "key": "7", "at": "2026-11-22T11:20:00Z", "event": "thing.happened", "data": {"x": 1}});
    let text = serde_json::json!({
        "api": 2, "at": 42, "pools": [], "liveness": [], "alerts": [],
        "features": ["workshop"], "lines": [], "disk": null, "skill_repos": [],
        "events": [malformed, good.clone(), unknown, "not an object"],
    });
    let view: wire::status::View = serde_json::from_value(text).expect("the view reads");
    assert_eq!(view.at, 42);
    assert_eq!(view.features, ["workshop"]);
    assert_eq!(view.events.len(), 1);
    assert_eq!(serde_json::to_value(&view.events[0]).unwrap(), good);

    let mut view = view;
    view.events.push(Envelope {
        event: Event::Unknown,
        ..view.events[0].clone()
    });
    let written = serde_json::to_value(&view).expect("an unknown event is skipped, not an error");
    assert_eq!(written["events"], serde_json::json!([good]));
}
