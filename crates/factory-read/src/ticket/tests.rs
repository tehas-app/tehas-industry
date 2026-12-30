//! What a page says of a ticket's last run is held against what is true at a made-up
//! factory, whose answers are old, cut or damaged in each way that they can be.

use factory_api::mcp::StatusCycle;
use serde_json::Value;

use super::*;

const ISSUE: u64 = 12;

fn at(minute: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_792_485_960, 0).unwrap() + TimeDelta::minutes(minute)
}

const NOW: i64 = 60;

/// A cycle of the ticket: when it began and, unless it is at work, when it ended.
#[derive(Clone, Copy, Debug)]
struct Cycle(i64, Option<i64>);

impl Cycle {
    fn id_at_work(self) -> String {
        format!("work-{ISSUE}-{}", at(self.0).timestamp())
    }

    /// The run it becomes: its start is two seconds later.
    fn id(self) -> String {
        format!("work-{ISSUE}-{}", at(self.0).timestamp() + 2)
    }
}

/// How the status is less than the truth.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    Good,
    /// Only the queue's count is old.
    OldQueue,
    /// It is what was true at this minute.
    From(i64),
    /// The cycles could not be read.
    Unread,
}

/// How the list is less than the truth.
#[derive(Clone, Copy, Debug, PartialEq)]
enum List {
    Good,
    /// Its newest run is damaged and left out.
    Cut,
    /// It is what was true at this minute.
    From(i64),
}

fn status_of(cycles: &[Cycle], how: Status, says: NoneNamed) -> FactoryStatus {
    let seen = match how {
        Status::From(then) => then,
        _ => NOW,
    };
    let works = |c: &&Cycle| c.0 <= seen && c.1.is_none_or(|end| end > seen);
    let named = cycles.iter().filter(works).map(|c| StatusCycle {
        issue: Some(ISSUE),
        running: Some(true),
        status: None,
        step: None,
        started_at: Some(time::text(at(c.0))),
        time: None,
    });
    let named = match (how, says) {
        (Status::Unread, NoneNamed::NoneRuns) => None,
        (Status::Unread, NoneNamed::OrUnread) => Some(Vec::new()),
        _ => Some(named.collect()),
    };
    FactoryStatus {
        health: Some("pass".to_owned()),
        time: Some(at(seen)),
        stale: how != Status::Good,
        paused: None,
        hold: None,
        limit: None,
        repo: None,
        planning: None,
        cycles: named,
        queue: None,
        answer: None,
    }
}

fn page_of(cycles: &[Cycle], how: List) -> RunsPage<SessionLines> {
    let seen = match how {
        List::From(then) => then,
        _ => NOW,
    };
    let over = cycles
        .iter()
        .rev()
        .filter(|c| c.1.is_some_and(|end| end <= seen));
    let line = |c: &Cycle| {
        let ended = at(c.1.expect("it ended"));
        json!({"id": c.id(), "kind": "work", "issue": ISSUE, "ended": time::text(ended),
               "started": time::text(at(c.0) + TimeDelta::seconds(2))})
    };
    let mut sessions: Vec<Value> = over.map(line).collect();
    let is_cut = how == List::Cut && !sessions.is_empty();
    if is_cut {
        sessions.remove(0);
    }
    RunsPage {
        runs: SessionLines {
            sessions,
            next: None,
        },
        stale: matches!(how, List::From(_)),
        left_out: is_cut.into(),
    }
}

const HISTORIES: &[&[Cycle]] = &[
    &[],
    &[Cycle(1, Some(5))],
    &[Cycle(20, None)],
    &[Cycle(59, None)],
    &[Cycle(1, Some(5)), Cycle(20, None)],
    &[Cycle(1, Some(5)), Cycle(20, Some(50))],
    &[Cycle(1, Some(5)), Cycle(40, Some(58))],
    &[Cycle(1, Some(5)), Cycle(20, Some(45)), Cycle(46, None)],
];

const STATUSES: [Status; 6] = [
    Status::Good,
    Status::OldQueue,
    Status::Unread,
    Status::From(10),
    Status::From(30),
    Status::From(49),
];
const LISTS: [List; 4] = [List::Good, List::Cut, List::From(10), List::From(48)];
const ROADS: [NoneNamed; 2] = [NoneNamed::NoneRuns, NoneNamed::OrUnread];

/// Each answer that a factory can give of each history, with its name.
fn answers() -> impl Iterator<Item = (String, &'static [Cycle], Status, List, TicketRuns)> {
    let ways = STATUSES
        .into_iter()
        .flat_map(|how| LISTS.map(|list| (how, list)));
    let ways = ways.flat_map(|(how, list)| ROADS.map(|says| (how, list, says)));
    ways.flat_map(|(how, list, says)| {
        HISTORIES.iter().map(move |&cycles| {
            let (status, page) = (status_of(cycles, how, says), page_of(cycles, list));
            let runs = TicketRuns::of(ISSUE, &status, says, page, at(NOW)).unwrap();
            let what = format!("{how:?} {list:?} {says:?} {cycles:?}");
            (what, cycles, how, list, runs)
        })
    })
}

/// No older run passes for the last one, and none that has ended for one at work, without a
/// word: what is said without a doubt is true, on any age of the factory's words.
#[test]
fn what_is_said_without_a_doubt_is_true() {
    let (mut sure, mut unsure) = (0, 0);
    for (what, cycles, _, _, runs) in answers() {
        let truth = cycles.last().map(|c| match c.1 {
            None => (c.id_at_work(), true),
            Some(_) => (c.id(), false),
        });
        let said = match runs.last() {
            Ok(None) => None,
            Ok(Some((last, doubts))) if doubts.is_empty() => Some((last.id, last.live)),
            Ok(Some(_)) | Err(ReadError::NotKnown(_)) => {
                unsure += 1;
                continue;
            }
            Err(e) => panic!("{what}: {e}"),
        };
        assert_eq!(said, truth, "{what}");
        sure += 1;
    }
    // The four histories with a cycle at work, by the four answers whose word on it is new
    // and with each list; the four without, by the three sound answers with a whole list,
    // and the one with no run at all with a list from which nothing could be cut too.
    assert_eq!(sure, 4 * 4 * 4 + 3 * (4 + 1));
    assert!(unsure > 100, "{unsure}");
}

/// A list that is old or cut is always said to be so, whatever is known of the last run,
/// and a word on a cycle at work that is old is said to be old, and from when.
#[test]
fn what_is_old_or_cut_is_always_said() {
    for (what, cycles, how, list, runs) in answers() {
        let is_cut = list == List::Cut && cycles.iter().any(|c| c.1.is_some());
        let last = runs.last();
        let (_, doubts) = runs.list();
        assert_eq!(doubts.contains(&Doubt::CutList(1)), is_cut, "{what}");
        let is_old = matches!(list, List::From(_));
        assert_eq!(doubts.contains(&Doubt::OldList), is_old, "{what}");
        if let (Status::From(then), Ok(Some((last, of_it)))) = (how, last)
            && last.live
        {
            assert_eq!(of_it, [Doubt::OldAtWork(Some(at(then)))], "{what}");
            assert!(doubts.contains(&of_it[0]), "{what}");
        }
    }
}

/// A sound answer has no doubt, and nor has one whose queue's count alone is old over
/// HTTPS: a code host that is away shuts no console.
#[test]
fn a_sound_answer_is_not_doubted() {
    for (how, says) in [
        (Status::Good, NoneNamed::NoneRuns),
        (Status::Good, NoneNamed::OrUnread),
        (Status::OldQueue, NoneNamed::NoneRuns),
    ] {
        for cycles in HISTORIES {
            let (status, page) = (status_of(cycles, how, says), page_of(cycles, List::Good));
            let runs = TicketRuns::of(ISSUE, &status, says, page, at(NOW)).unwrap();
            assert_eq!(runs.last().unwrap().is_some(), !cycles.is_empty());
            assert_eq!(runs.list().1, [], "{how:?} {says:?} {cycles:?}");
        }
    }
}

/// Each doubt has its cause, and all of them are kept.
#[test]
fn each_doubt_is_told_by_its_cause() {
    let (https, mcp) = (NoneNamed::NoneRuns, NoneNamed::OrUnread);
    let before = &[Cycle(1, Some(5))][..];
    let works = &[Cycle(1, Some(5)), Cycle(20, None)][..];
    let old = |then| Some(at(then));
    for (cycles, how, list, says, want) in [
        (
            before,
            Status::Unread,
            List::Good,
            https,
            vec![Doubt::NoCycles],
        ),
        (
            before,
            Status::Unread,
            List::Good,
            mcp,
            vec![Doubt::MaybeUnread],
        ),
        (
            before,
            Status::OldQueue,
            List::Good,
            mcp,
            vec![Doubt::MaybeUnread],
        ),
        (
            before,
            Status::From(49),
            List::Cut,
            https,
            vec![Doubt::OldCycles(old(49)), Doubt::CutList(1)],
        ),
        (
            before,
            Status::Good,
            List::Cut,
            https,
            vec![Doubt::CutList(1)],
        ),
        (
            before,
            Status::Good,
            List::From(48),
            mcp,
            vec![Doubt::OldList],
        ),
        (works, Status::OldQueue, List::Good, mcp, vec![]),
        (
            works,
            Status::Good,
            List::Cut,
            https,
            vec![Doubt::CutList(1)],
        ),
        (
            works,
            Status::From(30),
            List::Cut,
            https,
            vec![Doubt::OldAtWork(old(30)), Doubt::CutList(1)],
        ),
    ] {
        let (status, page) = (status_of(cycles, how, says), page_of(cycles, list));
        let runs = TicketRuns::of(ISSUE, &status, says, page, at(NOW)).unwrap();
        assert_eq!(runs.list().1, want, "{how:?} {list:?} {says:?}");
    }
    // Nothing is listed and a run was left out: that there is none is not known.
    let (status, page) = (
        status_of(before, Status::Good, https),
        page_of(before, List::Cut),
    );
    let runs = TicketRuns::of(ISSUE, &status, https, page, at(NOW)).unwrap();
    assert_eq!(runs.last(), Err(ReadError::NotKnown(Doubt::CutList(1))));
}

/// A run that says no kind is a work run, as elsewhere: it is what the cycle became.
#[test]
fn a_run_without_a_kind_ends_its_cycle() {
    let cycles = [Cycle(20, Some(50))];
    let status = status_of(&[Cycle(20, None)], Status::Good, NoneNamed::OrUnread);
    for (kind, works) in [(None, false), (Some("work"), false), (Some("plan"), true)] {
        let mut page = page_of(&cycles, List::Good);
        page.runs.sessions[0]["kind"] = json!(kind);
        let runs = TicketRuns::of(ISSUE, &status, NoneNamed::OrUnread, page, at(NOW)).unwrap();
        assert_eq!(runs.last().unwrap().unwrap().0.live, works, "{kind:?}");
    }
}

/// A status that names two cycles of the ticket at work: the one that began last counts,
/// in whatever order they stand.
#[test]
fn of_two_cycles_at_work_the_newest_counts() {
    let mut cycles = [Cycle(20, None), Cycle(40, None)];
    for _ in 0..2 {
        let status = status_of(&cycles, Status::Good, NoneNamed::NoneRuns);
        let page = page_of(&[Cycle(1, Some(5))], List::Good);
        let runs = TicketRuns::of(ISSUE, &status, NoneNamed::NoneRuns, page, at(NOW)).unwrap();
        assert_eq!(runs.at_work, Some(Cycle(40, None).id_at_work()));
        assert_eq!(runs.lines.sessions.len(), 2);
        cycles.reverse();
    }
}

/// At ten minutes the cycles are not old yet, behind the clock and before it. A status of
/// no time is.
#[test]
fn the_cycles_are_old_past_ten_minutes() {
    let ask = |time: Option<DateTime<Utc>>| {
        let mut status = status_of(&[], Status::OldQueue, NoneNamed::NoneRuns);
        status.time = time;
        doubt_of_status(&status, false, NoneNamed::NoneRuns, at(NOW))
    };
    let second = TimeDelta::seconds(1);
    for near in [at(NOW - 10), at(NOW + 10)] {
        assert_eq!(ask(Some(near)), None);
    }
    for far in [at(NOW - 10) - second, at(NOW + 10) + second] {
        assert_eq!(ask(Some(far)), Some(Doubt::OldCycles(Some(far))));
    }
    assert_eq!(ask(None), Some(Doubt::OldCycles(None)));
}

/// A run without an end on record is not live, and is not chosen before a newer one. One
/// whose start does not read is no end of a cycle at work.
#[test]
fn a_run_without_an_end_is_not_live() {
    let cycles = [Cycle(1, Some(5)), Cycle(20, Some(50))];
    let status = status_of(&cycles, Status::Good, NoneNamed::NoneRuns);
    for endless in [0, 1] {
        let mut page = page_of(&cycles, List::Good);
        let line = page.runs.sessions[endless].as_object_mut().unwrap();
        line.remove("ended");
        let runs = TicketRuns::of(ISSUE, &status, NoneNamed::NoneRuns, page, at(NOW)).unwrap();
        let (last, _) = runs.last().unwrap().unwrap();
        assert_eq!((last.id, last.live), (cycles[1].id(), false));
    }
    let works = [Cycle(20, None)];
    let status = status_of(&works, Status::Good, NoneNamed::NoneRuns);
    let mut page = page_of(&cycles, List::Good);
    for line in &mut page.runs.sessions {
        line["started"] = json!("yesterday");
    }
    let runs = TicketRuns::of(ISSUE, &status, NoneNamed::NoneRuns, page, at(NOW)).unwrap();
    assert_eq!(runs.at_work, Some(works[0].id_at_work()));
}

/// The newest run does not read: no older one stands in for it.
#[test]
fn a_newest_run_that_does_not_read_is_an_error() {
    let cycles = [Cycle(1, Some(5)), Cycle(20, Some(50))];
    let status = status_of(&cycles, Status::Good, NoneNamed::NoneRuns);
    for id in [json!(""), json!(7), Value::Null] {
        let mut page = page_of(&cycles, List::Good);
        page.runs.sessions[0]["id"] = id;
        let runs = TicketRuns::of(ISSUE, &status, NoneNamed::NoneRuns, page, at(NOW)).unwrap();
        assert!(matches!(runs.last(), Err(ReadError::Unread(_))));
    }
}
