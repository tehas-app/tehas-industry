//! tehas's two GitHub samples (vendored with tehas-ports): the answers the
//! ports expect of a GitHub adapter for the fixture's ticket 7, checked
//! against this adapter's reading of GitHub's answers for that fixture.
//! The samples' failures that name a pool or a passing of tehas's own
//! transport (its REST `Calls`) are not this adapter's: it asks GraphQL,
//! which spends `Priced`, and those outcomes are pinned in `tickets`.

use std::num::NonZeroU64;

use serde::Deserialize;
use tehas_ports::{
    Act, Depth, HappenedKind, Mark, Outcome, State, TicketEvent, TicketKey, Tickets, Took, Window,
};

use super::super::tickets::{history_question, ticket_question};
use super::super::words::mark_name;
use super::issues::*;

const HISTORY: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../vendor/tehas/console/ports/samples/github/tickets-history.json"
));
const MARKS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../vendor/tehas/console/ports/samples/github/tickets-marks.json"
));

#[derive(Deserialize)]
struct HistorySample {
    ticket: TicketKey,
    window: Window,
    only: Option<Vec<HappenedKind>>,
    answer: Result<Took<TicketEvent>, Outcome>,
}

#[derive(Deserialize)]
struct MarksSample {
    ticket: TicketKey,
    answer: Result<Vec<Mark>, Outcome>,
}

/// GitHub's answer for the samples' ticket 7: the project's mark bug, the
/// approval, the running state and a name no mark can have; its marks on
/// and off five times, and a title change among them.
fn seven() -> Issue {
    let approve = mark_name(&Mark::Act(Act::Approve));
    let running = mark_name(&Mark::State(State::Running));
    let mut i = Issue::new(7);
    i.labels = vec![
        ("LA_bug".to_owned(), "bug".to_owned()),
        ("LA_ok".to_owned(), approve.clone()),
        ("LA_run".to_owned(), running.clone()),
        ("LA_bad".to_owned(), "no#mark".to_owned()),
    ];
    let alice = user("alice", 101);
    let ours = bot("tehas-bot", 900);
    i.events = vec![
        event(
            "LabeledEvent",
            "2026-01-01T00:00:00Z",
            Some(&alice),
            &label("LA_bug", "bug"),
        ),
        event(
            "LabeledEvent",
            "2026-01-01T00:01:00Z",
            Some(&alice),
            &label("LA_ok", &approve),
        ),
        event(
            "RenamedTitleEvent",
            "2026-01-01T00:01:30Z",
            Some(&alice),
            r#""previousTitle":"x","currentTitle":"Ticket 7""#,
        ),
        event(
            "UnlabeledEvent",
            "2026-01-01T00:02:00Z",
            Some(&ours),
            &label("LA_ok", &approve),
        ),
        event(
            "LabeledEvent",
            "2026-01-01T00:02:00Z",
            Some(&ours),
            &label("LA_run", &running),
        ),
        event(
            "LabeledEvent",
            "2026-01-01T00:03:00Z",
            None,
            &label("LA_ok", &approve),
        ),
    ];
    i
}

#[test]
fn the_history_sample_reads_as_tehas_says() {
    let samples: Vec<HistorySample> = serde_json::from_str(HISTORY).expect("the sample");
    let seven_ok: Vec<&HistorySample> = samples
        .iter()
        .filter(|s| s.ticket == TicketKey::Number(NonZeroU64::new(7).unwrap()))
        .collect();
    assert!(seven_ok.len() >= 5);
    for s in seven_ok {
        let only = s.only.as_deref();
        let (site, player) = played(vec![step(
            body(
                &history_question(only, s.window),
                &vars(Some(7), Some(None)),
            ),
            ok(one(seven().json())),
        )]);
        let got = items(&site).history(&s.ticket, s.window, only);
        // The sample's events carry no mark ids: compare without them.
        let got = got.map(|mut t| {
            t.items.iter_mut().for_each(|e| e.mark_id = None);
            t
        });
        assert_eq!(got, s.answer, "{:?} {:?}", s.window, s.only);
        all_played(&player);
    }
}

#[test]
fn the_marks_sample_reads_as_tehas_says() {
    let samples: Vec<MarksSample> = serde_json::from_str(MARKS).expect("the sample");
    let s = &samples[0];
    let (site, player) = played(vec![step(
        body(&ticket_question(None), &vars(Some(7), None)),
        ok(one(seven().json())),
    )]);
    let got = items(&site)
        .ticket(&s.ticket, Depth::Cut { notes: 0 }, None)
        .map(|t| t.digest.marks);
    assert_eq!(got, s.answer);
    all_played(&player);
}
