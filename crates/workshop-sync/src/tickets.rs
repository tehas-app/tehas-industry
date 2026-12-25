//! A managed factory's ticket state as the workshop keeps it (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "How state changes", "The
//! history" and "Storage"): what a sync read of each ticket, and the history
//! rows that follow from it.
//!
//! Everything here is pure but [`record`], which writes what the pure parts
//! give to the store. The labels stay GitHub's: nothing here writes one.

use std::collections::{BTreeMap, BTreeSet};

use queue::ticket::{self, Hold, Source, Ticket, mark_of};
use tehas_ports::Outcome;

use crate::open_work;
use crate::store::{HistoryRow, Store};

/// One label event of an issue's timeline, as GitHub gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelEvent {
    /// Seconds since the epoch.
    pub at: i64,
    pub label: String,
    /// Added, or else removed.
    pub added: bool,
    /// The account that changed it, as the site names it: its kind says
    /// whether it is the factory's own, another program's or a person's.
    /// None for an account that is gone.
    pub actor: Option<tehas_ports::Account>,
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
    /// Where its label history may be cut: the time of the oldest event
    /// of each window of the read that is full (`open_work::cut_windows`),
    /// one a window. An event of that window's kind older than it may be
    /// missing. Empty when no window is full.
    pub cut: Vec<i64>,
    /// Its notes were read without some of the older ones, so none seen
    /// holding it does not say that none does.
    pub notes_cut: bool,
    /// Notes were left out that no sync has seen, so a hold may be among
    /// them.
    pub missed: bool,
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
            cut: Vec::new(),
            notes_cut: false,
            missed: false,
        }
    }

    /// Whether what was read cannot say how the ticket came to its state
    /// since `seen`, the newest event kept: a window of its history is full
    /// and that window's oldest event is after `seen`, or nothing was kept
    /// yet. Each window is taken alone: one that reaches further back says
    /// nothing of the events another full window may have lost. A fact
    /// older than the window reads unknown (the lead's ruling 3 of slice
    /// 18): the ticket keeps its kept state, with no row.
    pub fn unknown_since(&self, seen: Option<i64>) -> bool {
        self.cut
            .iter()
            .max()
            .is_some_and(|&from| seen.is_none_or(|s| from > s))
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
    let marks: Vec<_> = labels.iter().map(|l| mark_of(l)).collect();
    ticket::read(&marks, waits, unnamed, hold)
}

/// The history rows a sync adds for `read`, given the state kept for it
/// (`stored`) and the time of the newest label event already recorded
/// (`seen`). `now` is the time of the sync.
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
            let source = ticket::source_of(&mark_of(&e.label), e.actor.as_ref());
            let by = match &source {
                Source::Person(p) => Some(p.as_str()),
                _ => None,
            };
            let (before, after) = (&states[i], &states[i + 1]);
            // A hold takes `tehas:ready` off as the person who held it: the
            // row says the hold, not the label.
            let what = match (before, after, by) {
                (Ticket::Held(_), _, _) => ticket::words(&e.label, e.added, by),
                (_, Ticket::Held(h), Some(p)) if queue::login::same_login(&h.by, p) => {
                    format!("{p} held this")
                }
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
        _ => (Source::Factory, "it changed on the code host".to_owned()),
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

/// Keeps what a sync of `factory` read: each open ticket's state, hold and
/// new history rows, and a kept ticket that is no longer open as done. Its
/// hold stays kept through that ([`Store::keep_hold`]). A
/// press pending on a ticket that moved is acted on, and no longer pending.
/// `unread` are open tickets whose read failed: they keep what was kept,
/// and are never read as closed. A ticket whose history is cut past what
/// was kept ([`Read::unknown_since`]) keeps its kept state too, with no
/// row; its number is in the answer, so the caller says it once.
pub fn record(
    store: &Store,
    factory: &str,
    reads: &[Read],
    unread: &BTreeSet<u64>,
    now: i64,
) -> Result<Vec<u64>, String> {
    let kept = store.tickets(factory)?;
    let holds = store.holds(factory)?;
    let open: BTreeSet<u64> = reads
        .iter()
        .map(|r| r.issue)
        .chain(unread.iter().copied())
        .collect();
    let mut unknown = Vec::new();
    for r in reads {
        let (was, seen) = match kept.get(&r.issue) {
            Some((t, s)) => (Some(t), *s),
            None => (None, None),
        };
        // A row says what a read of all the notes found. One that saw no hold
        // with notes left out that no sync has seen keeps none, and only
        // empties the row of a hold it saw released, as read at no time.
        let held = holds.get(&r.issue).is_some_and(|(h, _)| h.is_some());
        if r.hold.is_some() || !r.notes_cut || !r.missed {
            store.keep_hold(factory, r.issue, r.hold.as_ref(), now)?;
        } else if held {
            store.keep_hold(factory, r.issue, None, 0)?;
        }
        let newest = r.events.iter().map(|e| e.at).max();
        if r.unknown_since(seen) {
            unknown.push(r.issue);
            let keep = was.unwrap_or(&r.ticket);
            store.set_ticket(factory, r.issue, keep, newest.max(seen), &[], now)?;
            continue;
        }
        let rows = history(r, was, seen, now);
        let seen = newest.max(seen);
        store.set_ticket(factory, r.issue, &r.ticket, seen, &rows, now)?;
        // A press waits until the ticket moves under someone else's hand.
        if !rows.is_empty()
            && let Some(p) = store.pending(factory, r.issue)?
            && crate::ticket_chat::moved(&p, &rows)
        {
            store.clear_pending(factory, r.issue)?;
        }
    }
    for (n, (was, seen)) in &kept {
        if !open.contains(n) && *was != Ticket::Done {
            store.set_ticket(factory, *n, &Ticket::Done, *seen, &[closed(was, now)], now)?;
            store.clear_pending(factory, *n)?;
        }
    }
    Ok(unknown)
}

/// The tickets a sync could not read whole, by number, with what the log
/// says of each: those whose read failed (`unread`, with how) and those
/// whose history is cut past what was kept (`unknown`).
pub fn unsure(unread: &BTreeMap<u64, Outcome>, unknown: &[u64]) -> BTreeMap<u64, String> {
    let mut out: BTreeMap<u64, String> = unread
        .iter()
        .map(|(n, o)| {
            (
                *n,
                open_work::outcome_says(&format!("#{n} could not be read"), o),
            )
        })
        .collect();
    for n in unknown {
        out.entry(*n).or_insert_with(|| {
            "its label history is longer than the read takes, so its state is kept as it was"
                .to_owned()
        });
    }
    out
}
