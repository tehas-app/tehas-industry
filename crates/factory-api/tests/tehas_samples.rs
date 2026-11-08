//! `tehas status --json` as tehas itself prints it: the samples in
//! `fixtures/tehas/`, copied from the tag or commit `fixtures/tehas/SOURCE`
//! names. tehas makes them from its code, so a field it renames or drops
//! fails here when the samples are copied again. Copy both files whole;
//! never edit them.
//!
//! A field read through `#[serde(default)]` parses as none when tehas
//! renames it, so each field the loop reads is asserted to have its value.

use factory_api::{Freeze, LimitState, Panels, Status};

const BUSY: &str = include_str!("fixtures/tehas/status.busy.json");
const QUIET: &str = include_str!("fixtures/tehas/status.quiet.json");
const PANELS: &str = include_str!("fixtures/tehas/panels.json");
const FREEZE: &str = include_str!("fixtures/tehas/freeze.json");
const SOURCE: &str = include_str!("fixtures/tehas/SOURCE");

fn unix(rfc3339: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .unwrap()
        .timestamp()
}

#[test]
fn the_samples_name_where_they_came_from() {
    assert!(SOURCE.contains("tag:"), "{SOURCE}");
    assert!(SOURCE.contains("commit:"), "{SOURCE}");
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
    assert!(SOURCE.contains("panels.json"), "{SOURCE}");
}

/// The example answer of `tehas freeze --json`, which `tehas thaw --json`
/// shares: every field the disk guard reads has its value.
#[test]
fn the_freeze_sample_parses() {
    let f = Freeze::parse(FREEZE).unwrap();
    assert_eq!(f.issue, 12);
    assert!(f.running);
    assert!(f.asked);
    assert!(f.frozen);
    assert!(SOURCE.contains("freeze.json"), "{SOURCE}");
}
