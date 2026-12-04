//! Reading usage, asking for it, splitting events, and the totals.

use chrono::{TimeZone, Utc};
use gateway::records::{Record, Span, Tokens, Unread, span_at, totals};
use gateway::usage::{EVENT_READ_MAX, Events, Usage, event_json, is_usage_only, prepare, usage_of};
use serde_json::json;

#[test]
fn usage_with_and_without_cached_tokens() {
    let v = json!({"usage": {"prompt_tokens": 11, "completion_tokens": 3,
                             "prompt_tokens_details": {"cached_tokens": 5}}});
    assert_eq!(
        usage_of(&v),
        Some(Usage {
            input: 11,
            output: 3,
            cached: Some(5)
        })
    );
    let v = json!({"usage": {"prompt_tokens": 1, "completion_tokens": 2}});
    assert_eq!(usage_of(&v).unwrap().cached, None);
}

#[test]
fn usage_that_does_not_read_is_none() {
    for v in [
        json!({}),
        json!({"usage": null}),
        json!({"usage": {"prompt_tokens": 1}}),
        json!({"usage": {"prompt_tokens": "1", "completion_tokens": 2}}),
        json!({"usage": {"prompt_tokens": -1, "completion_tokens": 2}}),
    ] {
        assert_eq!(usage_of(&v), None, "{v}");
    }
}

#[test]
fn a_request_that_is_not_a_stream_goes_as_it_is() {
    let p = prepare(br#"{"model":"m","messages":[]}"#);
    assert_eq!(p.model.as_deref(), Some("m"));
    assert!(!p.stream && !p.strip_usage && p.body.is_none());
    for body in [&b"not json"[..], b"[1,2]", b""] {
        let p = prepare(body);
        assert!(p.body.is_none() && p.model.is_none());
    }
}

#[test]
fn a_stream_that_asks_for_usage_goes_as_it_is() {
    let p = prepare(br#"{"model":"m","stream":true,"stream_options":{"include_usage":true}}"#);
    assert!(p.stream && !p.strip_usage && p.body.is_none());
}

#[test]
fn a_stream_that_does_not_ask_is_made_to_keeping_its_order() {
    let p = prepare(br#"{"model":"m","stream":true,"messages":[],"temperature":0.2}"#);
    assert!(p.strip_usage);
    assert_eq!(
        String::from_utf8(p.body.unwrap()).unwrap(),
        r#"{"model":"m","stream":true,"messages":[],"temperature":0.2,"stream_options":{"include_usage":true}}"#
    );

    let p = prepare(br#"{"stream":true,"stream_options":{"include_usage":false,"x":1}}"#);
    assert_eq!(
        String::from_utf8(p.body.unwrap()).unwrap(),
        r#"{"stream":true,"stream_options":{"include_usage":true,"x":1}}"#
    );
    let p = prepare(br#"{"stream":true,"stream_options":"odd"}"#);
    assert_eq!(
        String::from_utf8(p.body.unwrap()).unwrap(),
        r#"{"stream":true,"stream_options":{"include_usage":true}}"#
    );
}

#[test]
fn events_split_across_chunks_byte_for_byte() {
    let mut e = Events::default();
    assert!(e.push(b"data: {\"a\"").is_empty());
    assert_eq!(
        e.push(b":1}\n\ndata: [DO"),
        vec![b"data: {\"a\":1}\n\n".to_vec()]
    );
    assert_eq!(
        e.push(b"NE]\r\n\r\n: comment\n\n"),
        vec![b"data: [DONE]\r\n\r\n".to_vec(), b": comment\n\n".to_vec()]
    );
    assert!(e.push(b"data: cut").is_empty());
    assert_eq!(e.rest(), b"data: cut");
}

#[test]
fn an_event_past_the_read_bound_passes_whole_and_metering_stops() {
    let mut e = Events::default();
    let big = vec![b'x'; EVENT_READ_MAX + 1024];
    let got: Vec<u8> = e.push(&big).into_iter().flatten().collect();
    assert_eq!(got, big, "an unfinished event past the bound passes whole");
    let later =
        b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":2}}\n\n";
    let got: Vec<u8> = e.push(later).into_iter().flatten().collect();
    assert_eq!(got, later, "later bytes pass as they are, metered by none");
    assert!(e.rest().is_empty(), "nothing is held past the bound");
}

#[test]
fn a_long_stream_of_small_events_is_metered_as_today() {
    let mut e = Events::default();
    let mut events = Vec::new();
    for i in 0..5000 {
        events.extend(e.push(format!("data: {{\"n\":{i}}}\n\n").as_bytes()));
    }
    let usage =
        b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":9}}\n\n";
    events.extend(e.push(usage));
    assert!(e.rest().is_empty());
    assert_eq!(events.len(), 5001);
    assert!(events.iter().all(|ev| ev.ends_with(b"\n\n")));
    assert_eq!(
        usage_of(&event_json(&events[5000]).unwrap()),
        Some(Usage {
            input: 7,
            output: 9,
            cached: None
        })
    );
}

#[test]
fn a_boundary_written_one_byte_at_a_time_splits_right() {
    let stream = b"data: a\n\ndata: b\r\n\r\ndata: c\n\n";
    let mut e = Events::default();
    let mut events = Vec::new();
    for i in 0..stream.len() {
        events.extend(e.push(&stream[i..i + 1]));
    }
    assert_eq!(
        events,
        vec![
            b"data: a\n\n".to_vec(),
            b"data: b\r\n\r\n".to_vec(),
            b"data: c\n\n".to_vec()
        ]
    );
    assert!(e.rest().is_empty());
}

#[test]
fn the_json_of_an_event() {
    assert_eq!(event_json(b"data: {\"a\":1}\n\n"), Some(json!({"a": 1})));
    assert_eq!(event_json(b"data:{\"a\":1}\n\n"), Some(json!({"a": 1})));
    assert_eq!(
        event_json(b"event: x\ndata: {\"a\":\ndata: 2}\n\n"),
        Some(json!({"a": 2}))
    );
    assert_eq!(event_json(b"data: [DONE]\n\n"), None);
    assert_eq!(event_json(b": keep-alive\n\n"), None);
}

#[test]
fn only_a_chunk_without_choices_is_usage_only() {
    let usage = json!({"prompt_tokens": 1, "completion_tokens": 1});
    assert!(is_usage_only(&json!({"choices": [], "usage": usage})));
    assert!(is_usage_only(&json!({"usage": usage})));
    assert!(!is_usage_only(
        &json!({"choices": [{"delta": {"content": "x"}}], "usage": usage})
    ));
    assert!(!is_usage_only(&json!({"choices": []})));
}

fn record(hour: u32, caller: &str, tokens: Tokens) -> Record {
    Record {
        time: Utc.with_ymd_and_hms(2026, 10, 17, hour, 5, 0).unwrap(),
        caller: caller.into(),
        project: None,
        issue: None,
        pool: "main".into(),
        model: Some("m".into()),
        status: 200,
        stream: true,
        tokens,
        ended: None,
    }
}

#[test]
fn a_line_with_no_issue_field_still_reads() {
    // A line an older gateway wrote, and one written before a factory sent
    // the header: no `issue`, and nothing else about it changed.
    let without = r#"{"time":"2026-10-17T13:05:00Z","caller":"a","pool":"main","model":"m","status":200,"stream":true,"usage":"none"}"#;
    let r: Record = serde_json::from_str(without).unwrap();
    assert_eq!(r.issue, None);
    assert_eq!(r, record(13, "a", Tokens::None));
    // A number reads, and so does the line the gateway writes for one.
    let with = Record {
        issue: Some(378),
        ..record(13, "a", Tokens::None)
    };
    assert_eq!(
        serde_json::from_str::<Record>(&serde_json::to_string(&with).unwrap()).unwrap(),
        with
    );
}

#[test]
fn totals_per_hour_and_day() {
    let counted = |i, o, c| {
        Tokens::Counted(Usage {
            input: i,
            output: o,
            cached: c,
        })
    };
    let rs = [
        record(13, "a", counted(10, 2, Some(4))),
        record(13, "a", counted(5, 1, None)),
        record(13, "a", Tokens::unknown(Unread::Gone)),
        record(13, "a", Tokens::None),
        record(14, "a", counted(1, 1, None)),
        record(14, "b", counted(7, 7, None)),
    ];
    let hours = totals(&rs, Span::Hour);
    assert_eq!(hours.len(), 3);
    let a13 = hours
        .iter()
        .find(|(k, _)| k.at == "2026-10-17T13")
        .unwrap()
        .1;
    assert_eq!(
        (a13.requests, a13.unknown, a13.input, a13.output, a13.cached),
        (4, 1, 15, 3, 4)
    );
    let days = totals(&rs, Span::Day);
    assert_eq!(days.len(), 2);
    let a = days.iter().find(|(k, _)| k.caller == "a").unwrap();
    assert_eq!(a.0.at, "2026-10-17");
    assert_eq!((a.1.requests, a.1.input), (5, 16));
}

#[test]
fn a_record_as_json() {
    let r = record(
        13,
        "a",
        Tokens::Counted(Usage {
            input: 1,
            output: 2,
            cached: None,
        }),
    );
    let line = serde_json::to_value(&r).unwrap();
    assert_eq!(
        line,
        json!({"time": "2026-10-17T13:05:00Z", "caller": "a", "pool": "main", "model": "m",
               "status": 200, "stream": true, "usage": "counted", "input": 1, "output": 2})
    );
    assert_eq!(serde_json::from_value::<Record>(line).unwrap(), r);
    let unknown = serde_json::to_value(record(13, "a", Tokens::unknown(Unread::TooBig))).unwrap();
    assert_eq!(unknown["usage"], "unknown");
    assert_eq!(unknown["reason"], "too_big");
    assert!(unknown.get("input").is_none());
    assert_eq!(
        serde_json::from_value::<Record>(unknown).unwrap().tokens,
        Tokens::unknown(Unread::TooBig)
    );
}

#[test]
fn each_reason_has_its_name_in_the_line() {
    for (why, name) in [
        (Unread::Gone, "gone"),
        (Unread::TooBig, "too_big"),
        (Unread::NoUsage, "no_usage"),
        (Unread::Broken, "broken"),
    ] {
        let line = serde_json::to_value(record(13, "a", Tokens::unknown(why))).unwrap();
        assert_eq!(line["reason"], name);
    }
}

#[test]
fn an_unknown_line_with_no_reason_still_reads() {
    // A line an older gateway wrote.
    let old = r#"{"time":"2026-10-17T13:05:00Z","caller":"a","pool":"main","model":"m","status":200,"stream":true,"usage":"unknown"}"#;
    let r: Record = serde_json::from_str(old).unwrap();
    assert_eq!(r, record(13, "a", Tokens::Unknown { reason: None }));
    let again = serde_json::to_value(&r).unwrap();
    assert!(again.get("reason").is_none(), "{again}");
}

#[test]
fn a_record_says_when_its_answer_ended_only_when_it_knows() {
    let plain = record(13, "a", Tokens::None);
    let line = serde_json::to_value(&plain).unwrap();
    assert!(line.get("ended").is_none(), "{line}");
    assert_eq!(serde_json::from_value::<Record>(line).unwrap(), plain);
    assert_eq!(plain.finished(), plain.time, "a line without it: its time");

    let ended = Utc.with_ymd_and_hms(2026, 10, 17, 13, 9, 30).unwrap();
    let long = Record {
        ended: Some(ended),
        ..plain
    };
    let line = serde_json::to_value(&long).unwrap();
    assert_eq!(
        line["time"], "2026-10-17T13:05:00Z",
        "time keeps its meaning"
    );
    assert_eq!(line["ended"], "2026-10-17T13:09:30Z");
    assert_eq!(serde_json::from_value::<Record>(line).unwrap(), long);
    assert_eq!(long.finished(), ended);
}

#[test]
fn totals_stay_on_the_time_a_record_started() {
    let long = Record {
        ended: Some(Utc.with_ymd_and_hms(2026, 10, 17, 14, 1, 0).unwrap()),
        ..record(13, "a", Tokens::None)
    };
    let hours = totals([&long], Span::Hour);
    assert_eq!(hours.keys().next().unwrap().at, "2026-10-17T13");
}

#[test]
fn a_span_names_its_minute_hour_or_day() {
    let when = Utc.with_ymd_and_hms(2026, 11, 1, 12, 5, 59).unwrap();
    assert_eq!(span_at(&when, Span::Minute), "2026-11-01T12:05");
    assert_eq!(span_at(&when, Span::Hour), "2026-11-01T12");
    assert_eq!(span_at(&when, Span::Day), "2026-11-01");
}
