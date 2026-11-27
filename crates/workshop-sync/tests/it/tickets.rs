use std::collections::BTreeSet;

use queue::ticket::{Hold, Source, Ticket};
use workshop_sync::tickets::{LabelEvent, Read, history};

const APP: &str = "acme-workshop[bot]";

fn labels(l: &[&str]) -> BTreeSet<String> {
    l.iter().map(|s| (*s).to_owned()).collect()
}

/// The account `login` names, as a site would: the App's own account is
/// the factory's (`Ours`), another `[bot]` a program's, anyone else a
/// person.
fn account(login: &str) -> tehas_ports::Account {
    use tehas_ports::AccountKind;
    let kind = if login == APP {
        AccountKind::Ours
    } else if login.ends_with("[bot]") {
        AccountKind::Bot
    } else {
        AccountKind::Person
    };
    tehas_ports::Account::new(
        tehas_ports::Realm::Tickets,
        tehas_ports::Login::new(login),
        kind,
    )
}

fn event(at: i64, label: &str, added: bool, actor: &str) -> LabelEvent {
    LabelEvent {
        at,
        label: label.into(),
        added,
        actor: Some(account(actor)),
    }
}

fn hold() -> Hold {
    Hold {
        by: "acme-owner".into(),
        reason: "waits for the design review".into(),
        waited_on: Vec::new(),
    }
}

#[test]
fn each_event_has_the_state_before_and_after_it() {
    let read = Read::new(
        2,
        labels(&["tehas:running"]),
        vec![
            event(10, "tehas:ready", true, "acme-owner"),
            event(20, "tehas:running", true, "acme-factory"),
            event(20, "tehas:ready", false, "acme-factory"),
        ],
        Vec::new(),
        false,
        None,
    );
    let rows = history(&read, None, None, 30);
    let said: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|r| (r.before.as_str(), r.after.as_str(), r.what.as_str()))
        .collect();
    assert_eq!(
        said,
        vec![
            (
                "Not assigned",
                "Assigned to be worked on",
                "acme-owner assigned this to be worked on"
            ),
            (
                "Assigned to be worked on",
                "Being worked on",
                "the factory started work"
            ),
            (
                "Being worked on",
                "Being worked on",
                "acme-factory took this off the line"
            ),
        ]
    );
    assert_eq!(rows[1].source, Source::Factory);
    // The factory took its own tehas:ready off: a label a person writes, so
    // the row names who did it.
    assert_eq!(rows[2].source, Source::Person("acme-factory".into()));
}

#[test]
fn events_before_seen_are_not_rows_again() {
    let read = Read::new(
        2,
        labels(&["tehas:ready", "tehas:lean"]),
        vec![
            event(10, "tehas:ready", true, "acme-owner"),
            event(20, "tehas:lean", true, "acme-owner"),
        ],
        Vec::new(),
        false,
        None,
    );
    let rows = history(&read, Some(&Ticket::Queued), Some(20), 30);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].what, "acme-owner chose the lean driver");
}

#[test]
fn a_change_without_an_event_is_one_row_now() {
    // It waited on #3, which closed: no label changed.
    let read = Read::new(
        4,
        labels(&["tehas:ready"]),
        Vec::new(),
        Vec::new(),
        false,
        None,
    );
    let rows = history(&read, Some(&Ticket::Waits(vec![3])), Some(20), 30);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].at, 30);
    assert_eq!(rows[0].what, "what it waited on closed");
    assert_eq!(rows[0].after, "Assigned to be worked on");
    // Nothing changed, nothing to say.
    assert!(history(&read, Some(&Ticket::Queued), Some(20), 30).is_empty());
}

#[test]
fn a_ticket_held_on_an_unnamed_blocker_reads_blocked() {
    // A link to another repository holds it in the factory: the history
    // never says it is assigned to be worked on.
    let read = Read::new(
        5,
        labels(&["tehas:ready"]),
        Vec::new(),
        Vec::new(),
        true,
        None,
    );
    assert_eq!(read.ticket, Ticket::Blocked);
    let rows = history(&read, Some(&Ticket::Queued), Some(20), 30);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].after, "Blocked on a ticket not named here");
}

#[test]
fn a_hold_reads_from_its_comment_on() {
    let read = Read::new(
        7,
        labels(&[]),
        vec![
            event(10, "tehas:ready", true, "acme-owner"),
            event(100, "tehas:ready", false, "acme-owner"),
        ],
        Vec::new(),
        false,
        Some((hold(), 101)),
    );
    let rows = history(&read, None, None, 200);
    assert_eq!(rows[0].before, "Not assigned", "not held before the hold");
    assert_eq!(rows[1].what, "acme-owner held this");
    assert_eq!(rows[1].after, "Held: waits for the design review");
    assert_eq!(rows[1].source, Source::Person("acme-owner".into()));
}

/// A read whose label history may be cut says nothing of what happened
/// since the last sync's newest event when a full window's oldest event is
/// after it, or when nothing was kept (the lead's ruling 3 of I4 slice 18).
#[test]
fn a_cut_history_is_unknown_only_past_what_was_kept() {
    let mut read = Read::new(
        2,
        labels(&["tehas:ready"]),
        vec![
            event(100, "tehas:ready", true, "acme-owner"),
            event(200, "tehas:ready", false, "acme-owner"),
        ],
        Vec::new(),
        false,
        None,
    );
    assert!(!read.unknown_since(None), "a whole history is known");
    assert!(!read.unknown_since(Some(50)));
    read.cut = vec![100];
    assert!(read.unknown_since(None), "nothing kept to start from");
    assert!(
        read.unknown_since(Some(50)),
        "events between 50 and 100 may be missing"
    );
    assert!(
        !read.unknown_since(Some(100)),
        "the window reaches what was kept"
    );
    assert!(!read.unknown_since(Some(150)));
}

/// A hold a press wrote names the person's folded login, while GitHub's
/// event names them in their own spelling: the row still says they held it.
#[test]
fn a_mixed_case_person_s_hold_reads_as_theirs() {
    let read = Read::new(
        7,
        labels(&[]),
        vec![
            event(10, "tehas:ready", true, "Acme-Owner"),
            event(100, "tehas:ready", false, "Acme-Owner"),
        ],
        Vec::new(),
        false,
        Some((hold(), 101)),
    );
    let rows = history(&read, None, None, 200);
    assert_eq!(rows[1].what, "Acme-Owner held this");
}

/// A press is pending until someone other than the presser moves the
/// ticket: their own label change, named in GitHub's spelling, is not one.
#[test]
fn a_mixed_case_person_s_own_change_does_not_move_their_press() {
    use workshop_sync::store::HistoryRow;
    use workshop_sync::ticket_chat::{Pending, moved};
    let p = Pending {
        kind: "hold".into(),
        choice: None,
        by: "jules".into(),
        at: 100,
    };
    let row = |who: &str| HistoryRow {
        at: 101,
        before: "Assigned to be worked on".into(),
        after: "Held".into(),
        source: Source::Person(who.into()),
        what: "this left tehas:ready".into(),
    };
    assert!(!moved(&p, &[row("JuleS")]));
    assert!(moved(&p, &[row("mallory")]));
}
