//! The factory's answers as tehas itself prints them: the samples in
//! `vendor/tehas/api/`, which `cargo xtask tehas pull` takes from the tag its
//! manifest names. tehas makes them from its code, so a field it renames or
//! drops fails here when the step is run with a newer tag.
//!
//! A field read through `#[serde(default)]` parses as none when tehas
//! renames it, so each field the loop reads is asserted to have its value.

use crate::{CycleKind, Cycles, DiskCycles, Export, History, HistoryLines, LimitState, Status};

const BUSY: &str = include_str!("../../../../vendor/tehas/api/status.busy.json");
const QUIET: &str = include_str!("../../../../vendor/tehas/api/status.quiet.json");
const HISTORY: &str = include_str!("../../../../vendor/tehas/api/history.sample.json");
const NO_HISTORY: &str = include_str!("../../../../vendor/tehas/api/history.empty.json");
const DISK_CYCLES: &str = include_str!("../../../../vendor/tehas/api/disk-cycles.sample.json");
const EXPORT: &str = include_str!("../../../../vendor/tehas/api/export.sample.json");
const NO_EXPORT: &str = include_str!("../../../../vendor/tehas/api/export.empty.json");

fn unix(rfc3339: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .unwrap()
        .timestamp()
}

/// Every field present, as on a busy factory.
#[test]
fn a_busy_factory() {
    let s = Status::parse(BUSY).unwrap();
    assert_eq!(s.time.timestamp(), unix("2026-10-17T13:59:40Z"));
    assert_eq!(s.age, 40);
    assert!(!s.stale);
    assert_eq!(s.state, "warn");
    assert_eq!(s.reasons, ["The factory is paused."]);
    assert!(s.paused.local);
    assert!(!s.paused.label);
    assert!(s.is_paused());
    assert_eq!(
        s.demand.as_ref().and_then(|d| d.refresh_hold.as_deref()),
        Some("refreshes are off on this host")
    );

    assert_eq!(s.limit.state, LimitState::Ok);
    assert_eq!(s.limit.cycles, Some(3));
    assert_eq!(s.limit.plan, Some(true));
    assert_eq!(
        s.limit.until.map(|t| t.timestamp()),
        Some(unix("2026-10-17T15:00:00Z"))
    );
    assert_eq!(s.limit.reason, None, "status --json leaves the reason out");
    assert!(!s.limit.lasts());

    let issues: Vec<u64> = s.running.iter().map(|r| r.issue).collect();
    assert_eq!(issues, [12, 15]);
    assert_eq!(s.running[0].step.as_deref(), Some("review"));
    assert_eq!(s.running[1].step, None);
    // Where the step is, for the ticket page's progress line.
    let r = &s.running[0];
    assert_eq!(
        (r.step_number, r.step_total, r.round, r.round_limit),
        (Some(7), Some(9), Some(2), Some(3))
    );
    assert_eq!(
        r.step_since.map(|t| t.timestamp()),
        Some(unix("2026-10-17T13:41:00Z"))
    );
    let r = &s.running[1];
    assert_eq!(
        (
            r.step_number,
            r.step_total,
            r.round,
            r.round_limit,
            r.step_since
        ),
        (None, None, None, None, None)
    );
    let planning = s.planning.as_deref().unwrap();
    let turns: Vec<(u64, u32)> = planning.iter().map(|p| (p.issue, p.turn)).collect();
    assert_eq!(turns, [(7, 2), (9, 1)]);
    assert_eq!(
        planning[0].since.map(|t| t.timestamp()),
        Some(unix("2026-10-17T13:47:00Z"))
    );
    assert_eq!(planning[1].since, None);
    assert_eq!(
        s.last_start().map(|t| t.timestamp()),
        Some(unix("2026-10-17T13:59:00Z"))
    );

    let demand = s.demand.unwrap();
    assert_eq!(demand.waiting, 2);
    assert_eq!(demand.oldest_wait, Some(5440));

    let hold = s.hold.unwrap();
    assert_eq!(hold.why, "pause");
    assert!(!hold.text.is_empty());

    let room = s.room.unwrap();
    assert_eq!(
        (room.cycles, room.max_awaiting, room.slice, room.limit),
        (Some(0), Some(1), Some(2), Some(1))
    );
    assert_eq!(room.least(), Some(0));
    assert_eq!(room.refreshes, Some(1));

    let v = s.versions.unwrap();
    assert_eq!(v.platform.release.as_deref(), Some("v0.11.0"));
    assert_eq!(v.platform.latest.as_deref(), Some("v0.11.0"));
    assert_eq!(v.platform.behind, Some(false));
    assert_eq!(v.rukas.version.as_deref(), Some("v0.14.53"));
    assert_eq!(v.rukas.latest.as_deref(), Some("v0.14.54"));
    assert_eq!(v.rukas.behind, Some(true));
}

/// An idle factory: what can be left out is left out, what can be null is.
#[test]
fn a_quiet_factory() {
    let s = Status::parse(QUIET).unwrap();
    assert!(!s.stale);
    assert_eq!(s.state, "pass");
    assert!(s.reasons.is_empty());
    assert!(!s.is_paused());
    assert_eq!(s.limit.state, LimitState::None);
    assert_eq!(
        (s.limit.cycles, s.limit.plan, s.limit.until),
        (None, None, None)
    );
    assert!(!s.limit.lasts());
    assert!(s.running.is_empty());
    assert_eq!(s.planning, Some(Vec::new()));
    assert_eq!(s.last_start(), None);
    assert_eq!(s.demand, None);
    assert_eq!(s.hold, None);
    assert_eq!(s.room, None);
    // tehas says it does not know: every value stays unknown.
    assert_eq!(s.versions, Some(crate::Versions::default()));
}

#[test]
fn the_history_sample_parses() {
    let h = History::parse(HISTORY).unwrap();
    assert_eq!(h.cycles.len(), 5);
    let work = &h.cycles[0];
    assert_eq!((work.kind, work.issue), (CycleKind::Work, 12));
    assert_eq!(
        work.started.map(|t| t.timestamp()),
        Some(unix("2025-10-17T11:19:00Z"))
    );
    assert_eq!(
        work.ended.map(|t| t.timestamp()),
        Some(unix("2025-10-17T11:20:00Z"))
    );
    assert_eq!(work.outcome.as_deref(), Some("failed"));
    assert_eq!(
        work.pr.as_deref(),
        Some("https://github.com/acme/widget/pull/9")
    );
    assert_eq!(work.step.as_deref(), Some("develop"));
    assert_eq!((work.step_number, work.step_total), (Some(7), Some(9)));
    assert_eq!(work.round, Some(3));
    assert_eq!(work.parked, Some(true));
    assert_eq!(work.status, Some(10));
    assert_eq!(work.cap.as_deref(), Some("step-failed:develop"));
    assert_eq!(work.provider, Some(false));
    assert_eq!(work.cursor.as_deref(), Some("1760700000-12-1"));
    assert_eq!(work.failure_cause.as_deref(), Some("exit-1"));
    assert_eq!(work.repeat, None);
    assert_eq!(work.cycle.as_deref(), Some("12-1"));
    assert_eq!(work.end.as_deref(), Some("failed"));
    assert_eq!(work.change, Some(9));
    assert_eq!((work.recorded, work.signalled), (None, None));
    assert_eq!(work.how, Some(crate::How::Approved));
    // 1.x's words are gone: tehas 2.0's store step wrote them as 2.0's.
    for old in ["label", "fixer", "retry-tick"] {
        let line = HISTORY.replacen(r#""how": "approved""#, &format!(r#""how": "{old}""#), 1);
        let h = History::parse(&line).unwrap();
        assert_eq!(h.cycles[0].how, Some(crate::How::Unknown), "{old}");
    }
    assert_eq!(h.cycles[1].repeat, Some(1));
    assert_eq!(h.cycles[1].how, Some(crate::How::Hand));
    assert_eq!(
        h.cycles
            .iter()
            .map(|c| c.cursor.as_deref().and_then(crate::cursor_seq))
            .collect::<Vec<_>>(),
        [Some(1), Some(2), Some(3), Some(4), Some(5)]
    );
    assert_eq!(h.cycles[2].signalled, Some(true));
    // A start that died without a word has its line, written after its end.
    let lost = &h.cycles[3];
    assert_eq!((lost.issue, lost.outcome.as_deref()), (5, Some("lost")));
    assert_eq!(
        (lost.cycle.as_deref(), lost.end.as_deref()),
        (Some("5-1"), Some("failed"))
    );
    assert_eq!(
        lost.recorded.map(|t| t.timestamp()),
        Some(unix("2025-10-17T11:23:00Z"))
    );
    // A cycle that leaves out what it does not know reads as unknown.
    let short = &h.cycles[2];
    assert_eq!((short.kind, short.issue), (CycleKind::Work, 9));
    assert_eq!(
        (short.step_number, short.step_total, short.round),
        (None, None, None)
    );
    assert_eq!(short.pr, None);
    assert_eq!(
        (short.repeat, short.failure_cause.as_deref()),
        (None, Some("findings-open"))
    );
    let plan = &h.cycles[4];
    assert_eq!(
        (plan.kind, plan.issue, plan.turn),
        (CycleKind::Plan, 7, Some(1))
    );
    assert_eq!(plan.step, None);
    assert_eq!((plan.status, plan.cap.as_deref()), (Some(0), None));
    assert_eq!((plan.cycle.as_deref(), plan.end.as_deref()), (None, None));
    assert_eq!(h.next.as_deref(), Some("1760700300-7-5"));

    let none = History::parse(NO_HISTORY).unwrap();
    assert!(none.cycles.is_empty());
    assert_eq!(none.next, None);
}

/// The lines kept whole are the sample's own, with every field it printed.
#[test]
fn the_history_sample_reads_as_whole_lines() {
    let h = HistoryLines::parse(HISTORY).unwrap();
    assert_eq!(h.cycles.len(), 5);
    assert_eq!(h.cycles[0]["failureCause"], "exit-1");
    assert_eq!(h.cycles[2]["parkReason"], "findings-open");
    assert_eq!(
        crate::line_ended(&h.cycles[1]).map(|t| t.timestamp()),
        Some(unix("2025-10-17T11:21:00Z"))
    );
    assert_eq!(h.next.as_deref(), Some("1760700300-7-5"));
}

/// `tehas disk --cycles --json`: each cycle's figures, and a figure tehas
/// could not read as none with its reason.
#[test]
fn the_disk_cycles_sample_parses() {
    let d = DiskCycles::parse(DISK_CYCLES).unwrap();
    let Cycles::Read(list) = d.cycles else {
        panic!("{:?}", d.cycles);
    };
    assert_eq!(list.len(), 2);
    assert_eq!(
        (list[0].issue, list[0].container.as_str()),
        (1872, "tehas-work-1872")
    );
    assert_eq!(list[0].writable_bytes, Some(1_234_567_890));
    assert_eq!(list[0].block_written_bytes, Some(1_200_000_000));
    assert_eq!(list[0].why, None);
    assert_eq!(list[1].issue, 1873);
    assert_eq!(list[1].writable_bytes, None);
    assert_eq!(list[1].block_written_bytes, Some(0));
    assert!(list[1].why.as_deref().unwrap().contains("writableBytes"));
}

/// `tehas export --json`: the cursor to keep, whether the export copied runs
/// or none. The archive reads nothing else of it.
#[test]
fn the_export_samples_give_the_next_cursor() {
    let e = Export::read("tehas export", EXPORT.as_bytes()).unwrap();
    assert_eq!(e.next, "1760700300-7-5");
    let none = Export::read("tehas export", NO_EXPORT.as_bytes()).unwrap();
    assert_eq!(
        none.next, "1760699939-1",
        "the cursor given, when none was copied"
    );
}

/// An answer that is not an object of this version with a `next` of text
/// does not read, and the reason names the command.
#[test]
fn an_export_answer_that_does_not_read_names_the_command() {
    for bad in [
        "not json",
        "[]",
        r#"{"api":1,"next":1}"#,
        r#"{"api":1}"#,
        r#"{"next":"1-1-1"}"#,
        r#"{"api":2,"next":"1-1-1"}"#,
    ] {
        let e = Export::read("tehas export", bad.as_bytes()).unwrap_err();
        assert!(e.starts_with("tehas export: "), "{bad}: {e}");
    }
    let e = Export::read("tehas export", &[0xff, 0xfe]).unwrap_err();
    assert_eq!(e, "tehas export: not UTF-8");
}
