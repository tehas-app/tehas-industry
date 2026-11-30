//! Industry's side of the events, whose types and dispatcher are
//! tehas-ports': an envelope raised with its source, its log line and
//! stream id, the status view's news, and what industry raises held to the
//! fields of tehas's event schemas.

use std::sync::{Arc, Mutex};

use wire::events::{
    BlueprintNo, Builder, CycleEnded, CycleId, CycleStarted, Dispatcher, End, Envelope, Event,
    Heard, How, Name, Raised, Source, rfc3339,
};

fn at(text: &str) -> wire::events::At {
    rfc3339::read(text).unwrap()
}

fn started() -> CycleStarted {
    CycleStarted::new(
        CycleId::read("12-3").unwrap(),
        BlueprintNo::new(12).unwrap(),
        at("2026-11-22T11:20:00Z"),
        How::Approved,
    )
}

fn ended() -> CycleEnded {
    let mut e = CycleEnded::new(
        CycleId::read("12-3").unwrap(),
        BlueprintNo::new(12).unwrap(),
        at("2026-11-22T11:20:00Z"),
        at("2026-11-22T13:20:00Z"),
        End::Failed,
        "failed".to_owned(),
    );
    e.status = Some(10);
    e.parked = true;
    e
}

/// tehas-ports' dispatcher raises industry's envelope as it is: every
/// listener hears its `source`, the log first, in tehas's spec's line.
#[test]
fn an_envelope_reaches_every_listener_with_its_source_and_the_log_says_it() {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let mut b = Builder::new();
    let l = lines.clone();
    b.log("log", move |e| {
        l.lock().unwrap().push(wire::events::line(e))
    });
    let h = heard.clone();
    b.on_any("stream", 0, move |e| {
        h.lock().unwrap().push(
            e.source
                .as_ref()
                .map(|s| s.as_str().to_owned())
                .unwrap_or_default(),
        );
        Heard::Stop
    });
    let d: Dispatcher = b.build();
    let env = Envelope::new(ended()).from(Source::new("acme-web").unwrap());
    let raised: Raised = d.raise_envelope(&env);
    assert_eq!(raised.stopped_by, Some("stream"));
    assert_eq!(*heard.lock().unwrap(), ["acme-web"]);
    let said = lines.lock().unwrap().clone();
    assert_eq!(
        said,
        [format!("event {}", serde_json::to_string(&env).unwrap())]
    );
    // An event this copy does not know is refused, and no listener hears it.
    let mut unknown = env;
    unknown.event = Event::Unknown;
    assert!(d.raise_envelope(&unknown).refused.is_some());
    assert_eq!(heard.lock().unwrap().len(), 1);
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
    assert!(wire::events::line(&env).starts_with("event {\"api\":1,\"source\":\"acme-web\""));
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
    let mut unknown = view.events[0].clone();
    unknown.event = Event::Unknown;
    view.events.push(unknown);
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

/// The check `event-names` in .tehas/architecture.toml holds every name tehas
/// lists, so no event industry raises, today's four or one it raises later,
/// can be written as a string outside tehas-ports unseen. A name tehas adds
/// to `api/events.txt` fails here until the pattern takes it.
#[test]
fn the_event_names_check_holds_every_name_tehas_lists() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let rules: toml::Table = toml::from_str(
        &std::fs::read_to_string(format!("{root}/.tehas/architecture.toml")).unwrap(),
    )
    .unwrap();
    let check = rules["check"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_str() == Some("event-names"))
        .expect(".tehas/architecture.toml has the check event-names");
    let pattern = regex::Regex::new(check["pattern"].as_str().unwrap()).unwrap();
    assert_eq!(
        check["max"].as_integer(),
        Some(0),
        "no file may write a name"
    );

    let listed = std::fs::read_to_string(format!("{root}/vendor/tehas/api/events.txt")).unwrap();
    let listed: Vec<&str> = listed.lines().filter(|l| !l.is_empty()).collect();
    let known: Vec<&str> = Name::ALL.iter().map(|n| n.as_str()).collect();
    assert_eq!(listed, known, "tehas-ports' names are tehas's list");
    for name in listed {
        assert!(
            pattern.is_match(&format!("\"{name}\"")),
            "event-names does not hold \"{name}\""
        );
    }
}
