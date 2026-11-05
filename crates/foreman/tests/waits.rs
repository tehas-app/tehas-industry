//! What waits on the administrator, as the server holds it: the rows of the
//! last report, the press that takes one away, and the hold that lets a row
//! age out. The page reads the same lines itself; what is tested here is what
//! only the server knows, which is that a row was pressed and for how long a
//! row is kept.

use foreman::ask::{WAITS_HOLD_SECONDS, WaitRow, Waits, waits_of};
use foreman::store::Store;

/// A report that names two waits, as the skill teaches the model to write it.
fn report() -> &'static str {
    "2 pushes, 1 merged.\n\nWhat waits:\n\n\
     - #1260 https://github.com/o/r/pull/1260 Read and merge, or restart? choices: Read and merge | Leave it\n\
     - #1207 https://github.com/o/r/issues/1207 Name the findings backlog. choices:\n\n\
     Nothing else waits."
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
/// The store is the one deck: the session that reads the reports and the
/// server that serves the page reach it and nothing else.
#[test]
fn the_store_holds_one_deck_for_the_session_and_the_page() {
    let d = dir("waits-store");
    let store = Store::open(&d.join("c.db")).unwrap();
    let at = 1_700_000_000;

    // Nothing has been said yet: an empty deck, not a missing one.
    assert!(store.waits("acme").unwrap().kept(at).is_empty());

    // What the session read from a report survives to whoever asks next,
    // which is the page, and the next start of the process.
    let mut held = store.waits("acme").unwrap();
    held.record(rows(at));
    store.set_waits("acme", &held).unwrap();
    let read = store.waits("acme").unwrap();
    assert_eq!(read.kept(at).len(), 2);
    assert_eq!(read.kept(at)[0].question, "Read and merge, or restart?");
    assert_eq!(read.kept(at)[0].options, vec!["Read and merge", "Leave it"]);

    // A deck is per factory: one factory's waits are not another's.
    assert!(store.waits("other").unwrap().kept(at).is_empty());

    // The press is written, not just remembered.
    let mut again = store.waits("acme").unwrap();
    assert!(again.pressed(1260));
    store.set_waits("acme", &again).unwrap();
    assert_eq!(
        store
            .waits("acme")
            .unwrap()
            .kept(at)
            .iter()
            .map(|r| r.issue)
            .collect::<Vec<_>>(),
        vec![1207]
    );
}

fn dir(tag: &str) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-waits-{}-{}-{}",
        tag,
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
