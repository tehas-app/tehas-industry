//! What waits on the administrator, as the server holds it: the rows of the
//! last report, the press that takes one away, and the hold that lets a row
//! age out. The page reads the same lines itself; what is tested here is what
//! only the server knows, which is that a row was pressed and for how long a
//! row is kept.

use workshop_sessions::ask::{WAITS_HOLD_SECONDS, WaitRow, Waits, waits_of};

/// A report that names two waits, as the skill teaches the model to write it.
fn report() -> &'static str {
    include_str!("../fixtures/waits-report.md")
}

fn rows(at: i64) -> Vec<WaitRow> {
    waits_of(report(), at)
}

#[test]
fn a_report_names_the_waits_the_server_holds() {
    let r = rows(1000);
    assert_eq!(r.len(), 2, "{r:?}");
    assert_eq!(r[0].issue, 1260);
    assert_eq!(r[0].question, "Read and merge, or restart?");
    assert_eq!(r[0].options, vec!["Read and merge", "Leave it"]);
    assert_eq!(r[0].link, "o/r/pull/1260");
    assert_eq!(r[1].issue, 1207);
    // The row carries the time of the report that named it, which is what
    // ages it out.
    assert_eq!(r[0].at, 1000);
}

#[test]
fn a_reply_that_names_no_waits_is_no_report() {
    assert!(waits_of("NOTHING_NEW", 5).is_empty());
    assert!(waits_of("Reading #943, then I will tell you.", 5).is_empty());
    // A row of prose is not a wait either, so a reply about something else
    // cannot fill the deck.
    assert!(waits_of("What waits:\n\nnothing, it is all settled.", 5).is_empty());
}

#[test]
fn a_row_ages_out_when_no_report_names_it_again() {
    let mut held = Waits::default();
    let at = 1_700_000_000;
    held.record(rows(at));
    // Still held while the report is recent, and gone once it is older than
    // the hold: a row that nobody answered must not sit there for ever.
    assert_eq!(held.kept(at).len(), 2);
    assert_eq!(held.kept(at + WAITS_HOLD_SECONDS).len(), 2);
    assert!(held.kept(at + WAITS_HOLD_SECONDS + 1).is_empty());
}

#[test]
fn a_report_that_names_a_wait_again_keeps_it_and_its_row_is_the_reports() {
    let mut held = Waits::default();
    held.record(rows(1000));
    let later = rows(2000);
    held.record(later);
    // Named twice is one row, and its time is the later report's.
    assert_eq!(held.kept(2000).len(), 2);
    assert_eq!(held.kept(2000)[0].at, 2000);
    // A report that names only part of the waits does not drop the rest: only
    // a press takes a row away.
    let one = waits_of(
        "- #1260 https://github.com/o/r/pull/1260 Still waiting? choices: Yes",
        3000,
    );
    held.record(one);
    let kept = held.kept(3000);
    assert_eq!(
        kept.iter().map(|r| r.issue).collect::<Vec<_>>(),
        vec![1260, 1207]
    );
    assert_eq!(kept[0].question, "Still waiting?");
    assert_eq!(kept[1].at, 2000);
}

#[test]
fn a_press_takes_its_row_and_leaves_the_others() {
    let mut held = Waits::default();
    held.record(rows(1000));
    assert!(held.pressed(1260));
    assert_eq!(
        held.kept(1000).iter().map(|r| r.issue).collect::<Vec<_>>(),
        vec![1207]
    );
    // Pressing it again presses nothing, and a press for a row nobody holds
    // is answered the same way: the row is not there either way.
    assert!(!held.pressed(1260));
    assert!(!held.pressed(9999));
    // The next report that names the wait brings it back, which is the honest
    // answer: the press sent the choice, and nothing here knows the outcome.
    held.record(rows(1500));
    assert_eq!(held.kept(1500).len(), 2);
}

#[test]
fn the_held_rows_are_few_and_in_the_reports_order() {
    let mut held = Waits::default();
    let many: Vec<WaitRow> = (1..=80u64)
        .map(|n| WaitRow {
            issue: n,
            question: "Which?".into(),
            options: vec!["Yes".into()],
            link: format!("o/r/pull/{n}"),
            at: 1000,
        })
        .collect();
    held.record(many);
    assert_eq!(held.kept(1000).len(), 50, "a deck of 80 is not 80 waits");
    assert_eq!(held.kept(1000)[0].issue, 1, "the report's order is kept");
}
