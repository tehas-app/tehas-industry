//! A managed factory's ticket state as the workshop keeps it (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "How state changes", "The
//! history" and "Storage"): what a sync read of each ticket, the history
//! rows that follow from it, and the `tehas:next` a person set by hand.
//!
//! Everything here is pure but [`record`], which writes what the pure parts
//! give to the store. The labels stay GitHub's: nothing here writes one.

use std::collections::BTreeSet;

use queue::ticket::label::NEXT;
use queue::ticket::{self, Hold, Source, Ticket};

use crate::store::{HistoryRow, Store};

/// One label event of an issue's timeline, as GitHub gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelEvent {
    /// Seconds since the epoch.
    pub at: i64,
    pub label: String,
    /// Added, or else removed.
    pub added: bool,
    /// The login that changed it, in GitHub's form: an App's is its bare
    /// slug. None for an account that is gone.
    pub actor: Option<String>,
}

/// What one sync read of one open ticket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub issue: u64,
    pub labels: BTreeSet<String>,
    /// Its label events, the last ones GitHub keeps on its timeline.
    pub events: Vec<LabelEvent>,
    /// What it waits on that is still open, as the queue reads it.
    pub waits: Vec<u64>,
    /// The factory holds it on a blocker nobody can name.
    pub unnamed: bool,
    /// Its live hold, from the hold comments and when `tehas:ready` came,
    /// and when its comment was posted.
    pub hold: Option<(Hold, i64)>,
    /// The state all of that gives, by `queue::ticket::read`.
    pub ticket: Ticket,
}

impl Read {
    /// The read of one ticket: the state follows from the rest.
    pub fn new(
        issue: u64,
        labels: BTreeSet<String>,
        events: Vec<LabelEvent>,
        waits: Vec<u64>,
        unnamed: bool,
        hold: Option<(Hold, i64)>,
    ) -> Read {
        let ticket = state(&labels, &waits, unnamed, hold.as_ref().map(|(h, _)| h));
        Read {
            issue,
            labels,
            events,
            waits,
            unnamed,
            hold,
            ticket,
        }
    }

    /// The hold as it stood at `at`: none before its comment. A hold is a
    /// comment and a label change, two requests, so a label change up to
    /// `HOLD_SLACK` before the comment is taken as part of the hold.
    fn hold_at(&self, at: i64) -> Option<&Hold> {
        self.hold
            .as_ref()
            .filter(|(_, posted)| at >= posted.saturating_sub(HOLD_SLACK))
            .map(|(h, _)| h)
    }
}

/// How far a hold's label change may come before its comment, in seconds.
const HOLD_SLACK: i64 = 60;

fn state(labels: &BTreeSet<String>, waits: &[u64], unnamed: bool, hold: Option<&Hold>) -> Ticket {
    let labels: BTreeSet<&str> = labels.iter().map(String::as_str).collect();
    ticket::read(&labels, waits, unnamed, hold)
}

/// The history rows a sync adds for `read`, given the state kept for it
/// (`stored`) and the time of the newest label event already recorded
/// (`seen`). `app` is the workshop's App login, `now` the time of the sync.
///
/// Each label event from `seen` on is one row. The labels before an event are
/// worked out from the labels now, undoing the events after it, so each row
/// has the state before and after it. An event at `seen` itself may be one
/// already kept: the store keeps a row once. When no event came after `seen`
/// and the state still changed (a hold whose label event is older, a blocker
/// that closed), that change is one row at `now`.
pub fn history(
    read: &Read,
    stored: Option<&Ticket>,
    seen: Option<i64>,
    app: &str,
    now: i64,
) -> Vec<HistoryRow> {
    let mut events: Vec<&LabelEvent> = read
        .events
        .iter()
        .filter(|e| seen.is_none_or(|s| e.at >= s))
        .collect();
    events.sort_by_key(|e| e.at);

    // The labels after each event, newest first, from the labels now.
    let mut labels = read.labels.clone();
    let mut after = vec![labels.clone()];
    for e in events.iter().rev() {
        if e.added {
            labels.remove(&e.label);
        } else {
            labels.insert(e.label.clone());
        }
        after.push(labels.clone());
    }
    after.reverse();
    // states[0] is just before the first event, states[i + 1] after event i.
    let times = events
        .first()
        .map(|e| e.at - 1)
        .into_iter()
        .chain(events.iter().map(|e| e.at));
    let states: Vec<Ticket> = after
        .iter()
        .zip(times.chain(std::iter::once(now)))
        .map(|(l, t)| state(l, &read.waits, read.unnamed, read.hold_at(t)))
        .collect();

    let mut rows: Vec<HistoryRow> = events
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let source = ticket::source_of(&e.label, e.actor.as_deref(), app);
            let by = match &source {
                Source::Person(p) => Some(p.as_str()),
                _ => None,
            };
            let (before, after) = (&states[i], &states[i + 1]);
            // A hold takes `tehas:ready` off as the person who held it: the
            // row says the hold, not the label.
            let what = match (before, after, by) {
                (Ticket::Held(_), _, _) => ticket::words(&e.label, e.added, by),
                (_, Ticket::Held(h), Some(p)) if h.by == p => format!("{p} held this"),
                _ => ticket::words(&e.label, e.added, by),
            };
            HistoryRow {
                at: e.at,
                before: ticket::says(before),
                after: ticket::says(after),
                source,
                what,
            }
        })
        .collect();

    let news = read.events.iter().any(|e| seen.is_none_or(|s| e.at > s));
    if let Some(was) = stored
        && !news
        && *was != read.ticket
    {
        rows.push(changed(was, &read.ticket, now));
    }
    rows
}

/// The row of a change no new label event explains.
fn changed(was: &Ticket, now_is: &Ticket, at: i64) -> HistoryRow {
    let (source, what) = match (was, now_is) {
        (_, Ticket::Held(h)) => (Source::Person(h.by.clone()), format!("{} held this", h.by)),
        (Ticket::Waits(_), _) => (Source::Factory, "what it waited on closed".to_owned()),
        (_, Ticket::Waits(_)) => (Source::Factory, "it waits on other tickets".to_owned()),
        _ => (Source::Factory, "it changed on GitHub".to_owned()),
    };
    HistoryRow {
        at,
        before: ticket::says(was),
        after: ticket::says(now_is),
        source,
        what,
    }
}

/// The row of a kept ticket that is no longer open.
pub fn closed(was: &Ticket, at: i64) -> HistoryRow {
    HistoryRow {
        at,
        before: ticket::says(was),
        after: ticket::says(&Ticket::Done),
        source: Source::Factory,
        what: "this was closed".to_owned(),
    }
}

/// Whether the `tehas:next` an issue carries was set by a person: its newest
/// event adding it is by someone other than the workshop's App. A label whose
/// event is older than the timeline GitHub gives is taken as the queue's, as
/// all of them were before tickets were managed. Read only for a factory
/// without `start-order`: on one with it, a person's `tehas:next` counts for
/// nothing, and a person ranks from the queue or the ticket page.
pub fn next_by_hand(events: &[LabelEvent], app: &str) -> bool {
    events
        .iter()
        .filter(|e| e.added && e.label == NEXT)
        .max_by_key(|e| e.at)
        .is_some_and(|e| {
            matches!(
                ticket::source_of(NEXT, e.actor.as_deref(), app),
                Source::Person(_)
            )
        })
}

/// Keeps what a sync of `factory` read: each open ticket's state, hold and
/// new history rows, and a kept ticket that is no longer open as done.
pub fn record(
    store: &Store,
    factory: &str,
    reads: &[Read],
    app: &str,
    now: i64,
) -> Result<(), String> {
    let kept = store.tickets(factory)?;
    let open: BTreeSet<u64> = reads.iter().map(|r| r.issue).collect();
    for r in reads {
        let (was, seen) = match kept.get(&r.issue) {
            Some((t, s)) => (Some(t), *s),
            None => (None, None),
        };
        let rows = history(r, was, seen, app, now);
        let newest = r.events.iter().map(|e| e.at).max();
        let seen = newest.max(seen);
        store.set_ticket(factory, r.issue, &r.ticket, seen, &rows, now)?;
    }
    for (n, (was, seen)) in &kept {
        if !open.contains(n) && *was != Ticket::Done {
            store.set_ticket(factory, *n, &Ticket::Done, *seen, &[closed(was, now)], now)?;
        }
    }
    Ok(())
}
