//! Industry's side of the events, whose types are tehas-ports': the
//! dispatcher at its interface (listeners in order, a stop, faults and a
//! caught panic handed back, no raise inside a raise), an envelope's log
//! line and stream id, the status view's news, and what industry raises
//! held to tehas's event schemas.

use std::sync::{Arc, Mutex, OnceLock};

use wire::events::{
    BlueprintNo, Builder, CycleEnded, CycleId, CycleStarted, Dispatcher, End, Envelope, Event,
    Heard, How, LOG, Name, Raised, Source, rfc3339,
};

fn at(text: &str) -> wire::events::At {
    rfc3339::read(text).unwrap()
}

fn started() -> CycleStarted {
    CycleStarted {
        cycle: CycleId::read("12-3").unwrap(),
        blueprint: BlueprintNo::new(12).unwrap(),
        ticket: None,
        started: at("2026-11-22T11:20:00Z"),
        how: How::Approved,
        by: None,
    }
}

fn ended() -> CycleEnded {
    CycleEnded {
        cycle: CycleId::read("12-3").unwrap(),
        blueprint: BlueprintNo::new(12).unwrap(),
        ticket: None,
        started: at("2026-11-22T11:20:00Z"),
        ended: at("2026-11-22T13:20:00Z"),
        recorded: None,
        end: End::Failed,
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
        h.lock().unwrap().push(p.blueprint.get());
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
        ["tehas-tehas: event cycle.ended 12-3 at 2026-11-22T13:20:00Z"]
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

/// A relayed event's identity is `<source> <name> <key>`, as tehas's spec
/// writes a stream of many factories' ids; without a source there is none.
#[test]
fn a_relayed_event_s_id_is_its_source_name_and_key() {
    let env = Envelope::new(ended());
    assert_eq!(wire::events::id(&env), None);
    let env = env.from(Source::new("acme-web").unwrap());
    assert_eq!(
        wire::events::id(&env).as_deref(),
        Some("acme-web cycle.ended 12-3")
    );
    assert_eq!(
        wire::events::line(&env),
        "acme-web: event cycle.ended 12-3 at 2026-11-22T13:20:00Z"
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
    let good =
        serde_json::to_value(Envelope::new(started()).from(Source::new("acme-web").unwrap()))
            .unwrap();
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

/// The schema of `name`'s data, as tehas ships it beside its samples.
fn schema(name: Name) -> serde_json::Value {
    let file = format!(
        "{}/../../vendor/tehas/api/event-{}.schema.json",
        env!("CARGO_MANIFEST_DIR"),
        name.as_str().replace('.', "-")
    );
    serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap()
}

/// Whether `data` has every field `schema` requires and none it does not
/// name: the closed objects of tehas's event schemas.
fn fits(data: &serde_json::Value, schema: &serde_json::Value) -> Result<(), String> {
    let obj = data.as_object().ok_or("data is no object")?;
    let props = schema["properties"].as_object().ok_or("no properties")?;
    for r in schema["required"].as_array().into_iter().flatten() {
        let r = r.as_str().unwrap();
        if !obj.contains_key(r) {
            return Err(format!("{r} is missing"));
        }
    }
    match obj.keys().find(|k| !props.contains_key(*k)) {
        Some(k) => Err(format!("{k} is not in the schema")),
        None => Ok(()),
    }
}

/// tehas's samples of every event read through industry's types and write
/// back unchanged: the types are tehas-ports' own.
#[test]
fn tehas_s_samples_read_and_write_back_unchanged() {
    let samples = tehas_ports::events::samples();
    assert!(!samples.is_empty());
    for s in samples {
        for env in [&s.full, &s.bare] {
            let text = serde_json::to_value(env).unwrap();
            let back: Envelope = serde_json::from_value(text.clone()).unwrap();
            assert_eq!(&back, env, "{}", s.name.as_str());
            fits(&text["data"], &schema(s.name))
                .unwrap_or_else(|e| panic!("{}: {e}", s.name.as_str()));
        }
    }
}

/// What industry raises from tehas's history sample has the fields of
/// tehas's schema of each event: every field it requires, and none it does
/// not name. Structural only: types and patterns are not validated here.
#[test]
fn what_industry_raises_fits_tehas_s_event_schemas() {
    let text = include_str!("../../../../vendor/tehas/api/history.sample.json");
    let history = factory_api::History::parse(text).unwrap();
    let mut raised = 0;
    for line in &history.cycles {
        for e in wire::events::witness::line_events(line)
            .into_iter()
            .flatten()
        {
            let env = wire::events::envelope(e).unwrap();
            let v = serde_json::to_value(&env).unwrap();
            fits(&v["data"], &schema(env.event.name()))
                .unwrap_or_else(|why| panic!("{}: {why}: {v}", env.event.name().as_str()));
            raised += 1;
        }
    }
    assert!(raised >= 8, "{raised}");
    let _ = Event::Unknown;
}
