//! The factory's answers as tehas itself prints them: the samples in
//! `vendor/tehas/api/`, which `cargo xtask tehas pull` takes from the tag its
//! manifest names. tehas makes them from its code, so a field it renames or
//! drops fails here when the step is run with a newer tag.
//!
//! A field read through `#[serde(default)]` parses as none when tehas
//! renames it, so each field the loop reads is asserted to have its value.

use factory_api::{
    CycleKind, Cycles, DiskCycles, Freeze, History, HistoryLines, LimitState, Panels, Status,
};

const BUSY: &str = include_str!("../../../../vendor/tehas/api/status.busy.json");
const QUIET: &str = include_str!("../../../../vendor/tehas/api/status.quiet.json");
const PANELS: &str = include_str!("../../../../vendor/tehas/api/panel.sample.json");
const NO_PANELS: &str = include_str!("../../../../vendor/tehas/api/panel.empty.json");
const FROZEN: &str = include_str!("../../../../vendor/tehas/api/freeze.frozen.json");
const ASKED: &str = include_str!("../../../../vendor/tehas/api/freeze.asked.json");
const IDLE: &str = include_str!("../../../../vendor/tehas/api/freeze.idle.json");
const THAW: &str = include_str!("../../../../vendor/tehas/api/freeze.thaw.json");
const HISTORY: &str = include_str!("../../../../vendor/tehas/api/history.sample.json");
const NO_HISTORY: &str = include_str!("../../../../vendor/tehas/api/history.empty.json");
const DISK_CYCLES: &str = include_str!("../../../../vendor/tehas/api/disk-cycles.sample.json");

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
    assert_eq!(s.all_hands, Some(true));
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
    let turns: Vec<(u64, u32)> = s.planning.iter().map(|p| (p.issue, p.turn)).collect();
    assert_eq!(turns, [(7, 2), (9, 1)]);
    assert_eq!(
        s.planning[0].since.map(|t| t.timestamp()),
        Some(unix("2026-10-17T13:47:00Z"))
    );
    assert_eq!(s.planning[1].since, None);
    let built: Vec<(u64, Option<i64>)> = s
        .prototypes
        .iter()
        .map(|p| (p.issue, p.built_at.map(|t| t.timestamp())))
        .collect();
    assert_eq!(
        built,
        [(21, Some(unix("2026-10-17T09:12:00Z"))), (20, None)]
    );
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
    assert_eq!(s.all_hands, None);
    assert_eq!(s.limit.state, LimitState::None);
    assert_eq!(
        (s.limit.cycles, s.limit.plan, s.limit.until),
        (None, None, None)
    );
    assert!(!s.limit.lasts());
    assert!(s.running.is_empty());
    assert!(s.planning.is_empty());
    assert!(s.prototypes.is_empty());
    assert_eq!(s.last_start(), None);
    assert_eq!(s.demand, None);
    assert_eq!(s.hold, None);
    assert_eq!(s.room, None);
    // tehas says it does not know: every value stays unknown.
    assert_eq!(s.versions, Some(factory_api::Versions::default()));
}

#[test]
fn the_panels_sample_parses() {
    let p = Panels::parse(PANELS).unwrap();
    assert_eq!(p.panels.len(), 1);
    assert_eq!(p.panels[0].id, "support");
    assert_eq!(p.panels[0].label, "Ask us");
    assert_eq!(p.panels[0].url, "https://support.example.org/f/acme");
    assert!(Panels::parse(NO_PANELS).unwrap().panels.is_empty());
}

#[test]
fn the_history_sample_parses() {
    let h = History::parse(HISTORY).unwrap();
    assert_eq!(h.cycles.len(), 4);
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
    // A cycle that leaves out what it does not know reads as unknown.
    let short = &h.cycles[2];
    assert_eq!((short.kind, short.issue), (CycleKind::Work, 9));
    assert_eq!(
        (short.step_number, short.step_total, short.round),
        (None, None, None)
    );
    assert_eq!(short.pr, None);
    let plan = &h.cycles[3];
    assert_eq!(
        (plan.kind, plan.issue, plan.turn),
        (CycleKind::Plan, 7, Some(1))
    );
    assert_eq!(plan.step, None);
    assert_eq!((plan.status, plan.cap.as_deref()), (Some(0), None));
    assert_eq!(h.next.as_deref(), Some("1760700300-7-4"));

    let none = History::parse(NO_HISTORY).unwrap();
    assert!(none.cycles.is_empty());
    assert_eq!(none.next, None);
}

/// The answers of `tehas freeze --json`, which `tehas thaw --json` shares:
/// every field the disk guard reads has its value.
#[test]
fn the_freeze_samples_parse() {
    for (sample, running, asked, frozen) in [
        (FROZEN, true, true, true),
        (ASKED, true, true, false),
        (IDLE, false, false, false),
        (THAW, true, false, true),
    ] {
        let f = Freeze::parse(sample).unwrap();
        assert_eq!(f.issue, 7, "{sample}");
        assert_eq!(
            (f.running, f.asked, f.frozen),
            (running, asked, frozen),
            "{sample}"
        );
    }
}

/// The lines kept whole are the sample's own, with every field it printed.
#[test]
fn the_history_sample_reads_as_whole_lines() {
    let h = HistoryLines::parse(HISTORY).unwrap();
    assert_eq!(h.cycles.len(), 4);
    assert_eq!(h.cycles[0]["failureCause"], "exit-1");
    assert_eq!(h.cycles[2]["parkReason"], "findings-open");
    assert_eq!(
        factory_api::line_ended(&h.cycles[1]).map(|t| t.timestamp()),
        Some(unix("2025-10-17T11:21:00Z"))
    );
    assert_eq!(h.next.as_deref(), Some("1760700300-7-4"));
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
