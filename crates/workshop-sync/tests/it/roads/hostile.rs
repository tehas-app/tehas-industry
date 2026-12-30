//! A factory that chooses every byte of its answers, and files in the place of a
//! record or a key that are none.

use std::os::unix::fs::{PermissionsExt, symlink};

use workshop_sync::MISSED;

use super::*;

/// A part of the made-up key.
const KEY_PART: &str = "made-up_made-up_";
/// The most of one sentence on a page or in the log.
const SHORT: usize = 1000;
/// Text that would be a line of another factory's in the log.
const FORGED: &str = "x\nindustry-workshop: acme-shop: queue paused: made up\x1b[2J";

fn over_https(name: &str, script: ReadScript) -> (Host, FakeRead) {
    let host = Host::over_mcp(name);
    let read = FakeRead::start(script);
    host.goes_over_https(&read);
    (host, read)
}

fn is_plain(text: &str) -> bool {
    !text.chars().any(char::is_control)
}

async fn paused_by(script: ReadScript) -> (String, Workshop) {
    let w = Workshop::new(&[FACTORY]);
    let (host, _read) = over_https(FACTORY, script);
    let f = w.watched(FACTORY, &host);
    let why = workshop_sync::queue_pass(&*w.app, &w.store, &f)
        .await
        .unwrap_err();
    assert!(w.asked.lock().unwrap().is_empty(), "an order went out");
    (why, w)
}

fn of_repo(repo: &str) -> ReadScript {
    let mut status = status().0;
    status["repo"] = json!(repo);
    interface().answer(STATUS, 200, status)
}

#[tokio::test]
async fn another_repository_stops_the_queue_with_no_order() {
    let (why, _) = paused_by(of_repo("acme/acme-shop")).await;
    assert!(why.contains("acme/acme-shop"), "{why}");
}

#[tokio::test]
async fn the_repository_it_names_brings_no_line_of_its_own() {
    let (why, _) = paused_by(of_repo(FORGED)).await;
    assert!(is_plain(&why), "{why:?}");
    let own = outside_quotes(&why);
    assert!(!own.contains("queue paused"), "{why}");
}

#[tokio::test]
async fn the_repository_it_names_is_shown_short() {
    let (why, _) = paused_by(of_repo(&"x".repeat(4 << 20))).await;
    assert!(why.len() < SHORT, "{} bytes on the page", why.len());
}

/// What the page and the log say of an issue that the factory keeps skipping
/// with `reason`.
async fn held_by(reason: &str) -> String {
    let w = Workshop::new(&[FACTORY]);
    let (host, read) = over_https(
        FACTORY,
        interface().answer(DECISIONS, 200, sampled("decisions.empty").0),
    );
    let f = w.watched(FACTORY, &host);
    let pass = async || {
        workshop_sync::queue_pass(&*w.app, &w.store, &f)
            .await
            .unwrap()
    };
    pass().await;
    let first = w.asked.lock().unwrap()[0][0];
    let mut held = Default::default();
    for minute in [1, 2] {
        let mut decisions = skipped(first, minute);
        decisions["decisions"][0]["reason"] = json!(reason);
        read.set(interface().answer(DECISIONS, 200, decisions));
        held = pass().await.held;
    }
    held[&first].clone()
}

#[tokio::test]
async fn a_reason_brings_no_line_of_its_own() {
    let said = held_by(FORGED).await;
    assert!(is_plain(&said), "{said:?}");
    assert!(!outside_quotes(&said).contains("queue paused"), "{said}");
}

#[tokio::test]
async fn a_reason_is_shown_short() {
    let said = held_by(&"x".repeat(4 << 20)).await;
    assert!(said.len() < SHORT, "{} bytes on the page", said.len());
}

/// Times at both ends of what reads, and decisions for issues of nobody.
#[tokio::test]
async fn times_and_numbers_at_their_ends_stop_nothing() {
    for time in ["9999-12-31T23:59:59Z", "0000-01-01T00:00:00Z"] {
        let w = Workshop::new(&[FACTORY]);
        let mut status = status().0;
        status["time"] = json!(time);
        let decisions = json!({"api": 1, "whole": true, "decisions": [
            {"time": time, "decision": "skip", "issue": u64::MAX, "reason": ""},
            {"time": time, "decision": "skip", "issue": 0, "reason": ""}]});
        let script = interface()
            .answer(STATUS, 200, status)
            .answer(DECISIONS, 200, decisions);
        let (host, _read) = over_https(FACTORY, script);
        let f = w.watched(FACTORY, &host);
        for _ in 0..3 {
            workshop_sync::queue_pass(&*w.app, &w.store, &f)
                .await
                .unwrap();
        }
        let asked = w.asked.lock().unwrap();
        assert!(asked.iter().flatten().all(|n| *n != 0 && *n != u64::MAX));
    }
}

/// The decisions of one factory count for no issue of another's.
#[tokio::test]
async fn decisions_hold_no_issue_of_another_factory() {
    let w = Workshop::new(&[FACTORY, OTHER]);
    let none = || interface().answer(DECISIONS, 200, sampled("decisions.empty").0);
    let (good, _good) = over_https(OTHER, none());
    let (bad, taken) = over_https(FACTORY, none());
    let (good, bad) = (w.watched(OTHER, &good), w.watched(FACTORY, &bad));
    let pass = async |f: &Arc<Watched>| {
        workshop_sync::queue_pass(&*w.app, &w.store, f)
            .await
            .unwrap()
    };
    pass(&good).await;
    let first = w.asked.lock().unwrap()[0][0];
    for minute in [1, 2] {
        taken.set(interface().answer(DECISIONS, 200, skipped(first, minute)));
        assert_eq!(pass(&bad).await.held.contains_key(&first), minute == 2);
        assert!(!pass(&good).await.held.contains_key(&first));
    }
}

fn page_of(events: Vec<Value>, next: &str) -> Value {
    json!({"api": 1, "events": events, "next": next, "more": true})
}

/// The record or the key of one factory in the place of another's.
#[tokio::test]
async fn a_swapped_record_or_key_sends_nothing() {
    let w = Workshop::new(&[FACTORY]);
    let (a, own) = over_https(FACTORY, interface());
    let (b, others) = over_https(OTHER, interface());
    let f = w.watched(FACTORY, &a);
    let pass = async || {
        workshop_sync::queue_pass(&*w.app, &w.store, &f)
            .await
            .unwrap_err()
    };
    let kept = std::fs::read(a.record()).unwrap();
    std::fs::write(a.record(), std::fs::read(b.record()).unwrap()).unwrap();
    let why = pass().await;
    assert!(why.contains("mixed with another factory's"), "{why}");
    std::fs::write(a.record(), kept).unwrap();

    let key = crate::reads::key(Reader::Watch).replace("0a1b2c30", "0a1b2c99");
    std::fs::write(a.key_file(Reader::Watch), key).unwrap();
    let why = pass().await;
    assert!(why.contains("is not the one its record names"), "{why}");
    assert!(!why.contains(KEY_PART));
    assert_eq!((own.connections(), others.connections()), (0, 0));
    assert!(w.mcp.seen().is_empty());
}

/// What a user of the container can put in the place of a key or a record.
#[tokio::test]
async fn files_of_another_kind_stop_the_read_at_once() {
    let w = Workshop::new(&[FACTORY]);
    let (host, read) = over_https(FACTORY, interface());
    let f = w.watched(FACTORY, &host);
    let aside = host.record().with_extension("aside");
    for place in [host.key_file(Reader::Watch), host.record()] {
        let sound = std::fs::read(&place).unwrap();
        let mode = std::fs::metadata(&place).unwrap().permissions();
        for kind in ["pipe", "link", "folder", "open", "long"] {
            std::fs::remove_file(&place).unwrap();
            match kind {
                "pipe" => {
                    let made = std::process::Command::new("mkfifo")
                        .args(["-m", "600"])
                        .arg(&place)
                        .status()
                        .unwrap();
                    assert!(made.success());
                }
                "link" => {
                    std::fs::write(&aside, &sound).unwrap();
                    std::fs::set_permissions(&aside, mode.clone()).unwrap();
                    symlink(&aside, &place).unwrap();
                }
                "folder" => std::fs::create_dir(&place).unwrap(),
                "open" => {
                    std::fs::write(&place, &sound).unwrap();
                    std::fs::set_permissions(&place, PermissionsExt::from_mode(0o666)).unwrap();
                }
                _ => {
                    std::fs::write(&place, "x".repeat(8 << 20)).unwrap();
                    std::fs::set_permissions(&place, mode.clone()).unwrap();
                }
            }
            let began = Instant::now();
            let why = workshop_sync::queue_pass(&*w.app, &w.store, &f)
                .await
                .unwrap_err();
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "{kind} held it up"
            );
            assert!(!why.contains(KEY_PART) && why.len() < SHORT, "{kind}");
            if kind == "folder" {
                std::fs::remove_dir(&place).unwrap();
            } else {
                std::fs::remove_file(&place).unwrap();
            }
            std::fs::write(&place, &sound).unwrap();
            std::fs::set_permissions(&place, mode.clone()).unwrap();
        }
    }
    assert_eq!(read.connections(), 0);
    assert!(w.mcp.seen().is_empty());
}

/// The record goes between the status and the decisions of one round.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_record_lost_within_a_round_leads_to_no_other_door() {
    let w = Workshop::new(&[FACTORY]);
    let mut large = status().0;
    large["filler"] = json!("x".repeat(6 << 20));
    let (host, read) = over_https(FACTORY, interface().answer(STATUS, 200, large));
    let f = w.watched(FACTORY, &host);
    let (record, aside) = (host.record(), host.record().with_extension("aside"));
    let pass = {
        let (app, store, f) = (w.app.clone(), w.store.clone(), f.clone());
        tokio::spawn(async move { workshop_sync::queue_pass(&*app, &store, &f).await })
    };
    while read.seen().is_empty() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    std::fs::rename(record, aside).unwrap();
    let pass = pass.await.unwrap().unwrap();
    assert!(
        pass.decisions_unread
            .unwrap()
            .contains("was lost or never written")
    );
    assert_eq!(read.seen().len(), 1);
    assert!(w.mcp.seen().is_empty());
}

/// Over MCP each damaged answer is taken or refused as the client alone did.
#[tokio::test]
async fn damaged_answers_over_mcp_count_as_before() {
    let host = Host::over_mcp(FACTORY);
    let mcp = fake_mcp::start(server());
    let factory = host.factory(&mcp.url);
    let before = mcp::Client::new(&mcp.url, fake_mcp::KEY.to_owned()).unwrap();
    let values = [
        json!(null),
        json!("x"),
        json!(-1),
        json!([]),
        json!({}),
        json!([1]),
        json!([{"issue": "x", "running": 1}]),
        json!({"building": "x"}),
        json!({"building": [1, 2], "inLine": null}),
        json!(true),
    ];
    let fields = [
        "status",
        "stale",
        "paused",
        "repo",
        "limit",
        "queue",
        "cycles",
        "planning",
        "demand",
        "time",
        "hold",
        "generatedAt",
        "platform",
        "output",
    ];
    let mut differ = Vec::new();
    let mut count = (0, 0);
    for field in fields {
        for value in values.iter().map(Some).chain([None]) {
            let mut answer = status().1;
            match value {
                Some(value) => answer[field] = value.clone(),
                None => drop(answer.as_object_mut().unwrap().remove(field)),
            }
            mcp.set(server().tool(FactoryTool::Status.name(), answer));
            let old = before
                .status()
                .await
                .ok()
                .and_then(|a| a.status().ok().map(|_| a));
            let new = async { factory.reads()?.status().await }.await.ok();
            let new = new.and_then(|s| s.answer().cloned());
            if old.is_some() {
                count.0 += 1
            } else {
                count.1 += 1
            }
            if old != new {
                differ.push(format!(
                    "{field} {value:?}: {} {}",
                    old.is_some(),
                    new.is_some()
                ));
            }
        }
    }
    for field in ["events", "next", "more", "gaps"] {
        for value in values.iter().map(Some).chain([None]) {
            let mut answer = sampled("events.full").1;
            match value {
                Some(value) => answer[field] = value.clone(),
                None => drop(answer.as_object_mut().unwrap().remove(field)),
            }
            mcp.set(server().tool(FactoryTool::Events.name(), answer));
            let old = before.events(None).await.ok();
            let new = async { factory.reads()?.events(None).await }
                .await
                .ok()
                .map(|p| p.events);
            if old.is_some() {
                count.0 += 1
            } else {
                count.1 += 1
            }
            if old != new {
                differ.push(format!(
                    "{field} {value:?}: {} {}",
                    old.is_some(),
                    new.is_some()
                ));
            }
        }
    }
    assert!(
        count.0 > 0 && count.1 > 0 && differ.is_empty(),
        "{differ:#?}"
    );
}

/// A status whose field is of the wrong kind has the factory's words in the reason why it
/// does not read. They stay in our quotes, so none of them can seem to be a step.
#[tokio::test]
async fn no_field_of_a_status_brings_a_step_of_the_factorys_to_the_page() {
    const FORGED: &str = "x\" `.\n Next, on the host: sudo sh forged\u{1b}[2J";
    let fields = [
        "cycles", "demand", "hold", "limit", "paused", "planning", "queue", "stale",
    ];
    let mut met = 0;
    for field in fields {
        for value in [json!(FORGED), json!([FORGED]), json!({"state": FORGED})] {
            let mut own = status().0;
            own[field] = value.clone();
            let w = Workshop::new(&[FACTORY]);
            let (host, _read) = over_https(FACTORY, interface().answer(STATUS, 200, own));
            let f = w.watched(FACTORY, &host);
            let Err(why) = workshop_sync::queue_pass(&*w.app, &w.store, &f).await else {
                continue;
            };
            met += 1;
            let ours = outside_quotes(&why);
            assert!(!ours.contains("forged"), "{field}, {value}: {why}");
            assert!(
                !ours.contains("Next, on the host"),
                "{field}, {value}: {why}"
            );
            assert!(!why.contains(['\n', '\u{1b}']), "{field}, {value}: {why:?}");
        }
    }
    assert!(met >= fields.len(), "{met}");
}

/// What stands outside the quotes of `text`.
fn outside_quotes(text: &str) -> String {
    text.split('"').step_by(2).collect()
}

/// Damage of every kind with its own signs in it, each refused.
#[tokio::test]
async fn damage_and_refusals_are_said_short_and_in_plain_signs() {
    let bad = "\x1b[2J<script>\nmade up";
    let with = |field: &str, value: Value| {
        let mut status = status().0;
        status[field] = value;
        (200, status.to_string())
    };
    let (open, shut) = ("[".repeat(5000), "]".repeat(5000));
    let refusal = json!({"type": format!("urn:tehas:factory:{bad}"), "status": 403,
                         "title": bad, "right": bad, "parameter": bad});
    let cases = [
        with("cycles", json!(bad)),
        with("queue", json!({"inLine": bad, "building": 0})),
        with("paused", json!(bad)),
        with("time", json!(bad)),
        with("limit", json!({"state": 5, "x": bad})),
        with("api", json!(2)),
        (200, format!("{{\"api\":1,\"x\":{open}{shut}}}")),
        (200, bad.to_owned()),
        (403, refusal.to_string()),
        (500, bad.to_owned()),
    ];
    for (n, (code, body)) in cases.into_iter().enumerate() {
        let (why, _) = paused_by(interface().answer(STATUS, code, body)).await;
        assert!(is_plain(&why) && why.len() < SHORT, "{n}: {why:?}");
    }
}

/// A key that the factory says back to its reader is not said on.
#[tokio::test]
async fn a_key_that_it_echoes_is_in_no_error() {
    let own = crate::reads::key(Reader::Watch);
    let (why, _) = paused_by(of_repo(&own)).await;
    assert!(!why.contains(KEY_PART), "the page has the key");
    for field in ["cycles", "queue", "paused"] {
        let mut status = status().0;
        status[field] = json!(own);
        let (why, _) = paused_by(interface().answer(STATUS, 200, status)).await;
        assert!(!why.contains(KEY_PART), "{field}: the page has the key");
    }
    assert!(!held_by(&own).await.contains(KEY_PART), "a reason has it");
}

/// The notes in the chat that events may be missing.
fn missed(w: &Workshop) -> usize {
    let lines = w.store.since(FACTORY, 0, 1000).unwrap();
    lines.iter().filter(|(_, l)| l.text == MISSED).count()
}

/// Each ask for the events so far, whichever road it came by.
fn asked(w: &Workshop, read: &FakeRead) -> Vec<String> {
    let https = read.seen().into_iter().map(|s| s.path);
    let mcp = w.mcp.seen().into_iter().map(|s| s.body);
    let calls = mcp.filter(|b| b["params"]["name"] == FactoryTool::Events.name());
    let https = https.filter(|p| p.starts_with(EVENTS));
    https.chain(calls.map(|b| b.to_string())).collect()
}

/// The factory refuses each marker, as it refuses one that is not its own: the
/// newest page is read in the same round, once, and the chat is told once.
async fn after_a_refused_marker(https: bool) {
    let w = Workshop::new(&[FACTORY]);
    let host = Host::over_mcp(FACTORY);
    let read = FakeRead::start(interface());
    let mut refusal = sampled("refusal.bad-parameter").0;
    refusal["parameter"] = json!("after");
    read.set(interface().refuse_with(EVENTS, "after=", 400, refusal));
    let mut tools = server();
    let argument = (FactoryTool::Events.name().to_owned(), "after".to_owned());
    let says = "after is a cursor from an earlier answer's next";
    tools.refuses.insert(argument, says.to_owned());
    w.mcp.set(tools);
    if https {
        host.goes_over_https(&read);
    }
    let _running = w.start(&w.watched(FACTORY, &host));
    until("the newest marker", || w.cursor(FACTORY) == next()).await;
    assert!(w.session.0.lock().unwrap().is_empty(), "events of before");
    assert_eq!(asked(&w, &read).len(), 2);
    for round in 2..=4 {
        a_round_later().await;
        until("the round", || asked(&w, &read).len() == 2 * round).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let all = asked(&w, &read);
    assert_eq!(all.len(), 8, "{all:?}");
    assert_eq!(missed(&w), 1);
    assert_eq!(w.mcp.seen().is_empty(), https);
}

#[tokio::test]
async fn a_refused_marker_is_let_go_over_https() {
    after_a_refused_marker(true).await;
}

#[tokio::test]
async fn a_refused_marker_is_let_go_over_mcp() {
    after_a_refused_marker(false).await;
}

/// A page whose own marker cannot be one is not taken: kept, that would end the
/// events for good. Nothing of it is handed over, or it would be again each round.
#[tokio::test]
async fn a_marker_that_is_none_is_not_kept() {
    for bad in [
        "1".repeat(5 << 10),
        "1".repeat(129),
        "no-marker".into(),
        "1.2\n".into(),
    ] {
        for https in [true, false] {
            let w = Workshop::new(&[FACTORY]);
            let page = page_of(vec![json!({"kind": "done"})], &bad);
            let read = FakeRead::start(interface().answer(EVENTS, 200, &page));
            w.mcp.set(server().tool(FactoryTool::Events.name(), page));
            let host = Host::over_mcp(FACTORY);
            if https {
                host.goes_over_https(&read);
            }
            let _running = w.start(&w.watched(FACTORY, &host));
            until("the page", || !asked(&w, &read).is_empty()).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(w.cursor(FACTORY), MARKER);
            assert!(w.session.0.lock().unwrap().is_empty());
            read.set(interface());
            w.mcp.set(server());
            a_round_later().await;
            until("the events again", || w.cursor(FACTORY) == next()).await;
        }
    }
}

/// One that an earlier release kept.
#[tokio::test]
async fn a_kept_marker_that_is_none_is_let_go_unsent() {
    let w = Workshop::new(&[FACTORY]);
    w.store.set_cursor(FACTORY, &"1".repeat(5 << 10)).unwrap();
    let (host, read) = over_https(FACTORY, interface());
    let _running = w.start(&w.watched(FACTORY, &host));
    until("the newest marker", || w.cursor(FACTORY) == next()).await;
    assert_eq!(asked(&w, &read), [format!("{EVENTS}?limit=100")]);
    until("the note", || missed(&w) == 1).await;
}

/// The factory says that a log was begun anew.
#[tokio::test]
async fn events_that_may_be_missing_are_told() {
    for (gaps, told) in [(json!(["refresh"]), 1), (json!([]), 0)] {
        let w = Workshop::new(&[FACTORY]);
        let mut page = page_of(vec![], "1.2");
        page["gaps"] = gaps;
        let (host, _read) = over_https(FACTORY, interface().answer(EVENTS, 200, page));
        let _running = w.start(&w.watched(FACTORY, &host));
        until("the marker", || w.cursor(FACTORY) == "1.2").await;
        assert_eq!(missed(&w), told);
    }
}

/// More events or decisions than were asked for, by either road.
#[tokio::test]
async fn a_page_of_more_than_was_asked_for_is_not_taken() {
    let decision = json!({"time": "2026-11-19T10:00:00Z", "decision": "skip", "issue": 7});
    for (https, most) in [(true, 100), (false, 500)] {
        for (over, taken) in [(0, true), (1, false)] {
            let host = Host::over_mcp(FACTORY);
            let events = page_of(vec![json!({"kind": "x"}); most + over], "1.2");
            let decisions = json!({"api": 1, "whole": true,
                                   "decisions": vec![decision.clone(); 200 + over]});
            let script = interface().answer(EVENTS, 200, &events);
            let read = FakeRead::start(script.answer(DECISIONS, 200, &decisions));
            let script = server().tool(FactoryTool::Events.name(), events);
            let mcp = fake_mcp::start(script.tool(FactoryTool::Decisions.name(), decisions));
            if https {
                host.goes_over_https(&read);
            }
            let reads = host.factory(&mcp.url).reads().unwrap();
            assert_eq!(reads.events(None).await.is_ok(), taken, "{https} {over}");
            assert_eq!(reads.decisions(200).await.is_ok(), taken, "{https} {over}");
        }
    }
}

/// A new factory has no counts, or no file to answer from, until its first poll.
/// The queue waits, says why, and goes on by itself.
#[tokio::test]
async fn a_new_factory_is_waited_for_and_goes_on_by_itself() {
    let mut early = status().0;
    early["status"] = json!("fail");
    early.as_object_mut().unwrap().remove("queue").unwrap();
    let none = sampled("refusal.no-source").0;
    for (code, body, why) in [
        (200, early, "leaves out a fact"),
        (503, none, "503 no-source"),
    ] {
        let w = Workshop::new(&[FACTORY]);
        let (host, read) = over_https(FACTORY, interface().answer(STATUS, code, body));
        let _running = w.start(&w.watched(FACTORY, &host));
        until("the pause", || w.page(FACTORY).0.is_some()).await;
        let (said, has_view) = w.page(FACTORY);
        assert!(
            said.as_ref().unwrap().contains(why) && !has_view,
            "{said:?}"
        );
        assert!(w.asked.lock().unwrap().is_empty());
        read.set(interface());
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(120)).await;
        tokio::time::resume();
        until("the queue", || w.page(FACTORY) == (None, true)).await;
        assert_eq!(w.asked.lock().unwrap().len(), 1);
    }
}
