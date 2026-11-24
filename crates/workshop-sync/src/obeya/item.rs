//! Obeya's readers of one ticket as the board reads it for its page
//! (`tehas_ports::WorkItem`, I4 slice 17): the millwright's open ask, who
//! answered after it, its acts on the ticket, and the open pull requests
//! that close it. The millwright's and the factory's markers come typed,
//! as the adapter read them from each comment, never by their words.
//!
//! The same rules as the parent's readers of the queue's copy of an issue,
//! which the rows of Obeya's list still read; slice 18 reads the queue as
//! WorkItem too, and those go.

use std::collections::BTreeSet;

use queue::ticket::label::NEEDS_PERSON;
use serde_json::{Value, json};
// The millwright's decisions, by a name of their own: the 1.x press of the
// same word is a retired name.
use tehas_ports::MillwrightAction as Decided;
use tehas_ports::{
    BlueprintNo, ChangeState, Comment, Marker, MarkerKind, MillwrightAction, WorkItem,
};

use super::{Ask, BUSY, Machine, OPTIONS_HEAD, QUESTION_HEAD, listed, quoted, rewritten};
use crate::ticket_chat;

/// What a millwright's marker on the ticket says in one comment: its
/// decision, or a marker of the millwright's that does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marked {
    Said(MillwrightAction),
    Unreadable,
}

fn author(c: &Comment) -> &str {
    c.author.as_ref().map_or("", |a| a.login.as_str())
}

// An account not known is nobody's: a comment with no author is not taken
// for the machine's.
fn millwrights(who: &Machine, c: &Comment) -> bool {
    !who.millwright.is_empty() && queue::login::same_login(author(c), &who.millwright)
}

fn factorys(who: &Machine, c: &Comment) -> bool {
    !who.factory.is_empty() && queue::login::same_login(author(c), &who.factory)
}

/// Whether `c` is by the millwright or the factory, whose comment answers
/// nothing.
fn machines(who: &Machine, c: &Comment) -> bool {
    millwrights(who, c) || factorys(who, c)
}

/// The millwright's first marker on ticket `n` in `c`, if any.
fn marked(c: &Comment, n: u64) -> Option<Marked> {
    let n = BlueprintNo::new(n)?;
    c.markers.iter().find_map(|m| match m {
        Marker::Millwright(d) if d.blueprint == n => Some(Marked::Said(d.action)),
        Marker::Unreadable {
            kind: MarkerKind::Millwright,
            ..
        } => Some(Marked::Unreadable),
        _ => None,
    })
}

/// The millwright's decision on `n` that `c` holds.
fn decision(c: &Comment, n: u64) -> Option<MillwrightAction> {
    match marked(c, n)? {
        Marked::Said(a) => Some(a),
        Marked::Unreadable => None,
    }
}

/// Whether `c` holds the factory's park of ticket `n`, and no marker of
/// the millwright's.
fn parks(c: &Comment, n: u64) -> bool {
    let Some(n) = BlueprintNo::new(n) else {
        return false;
    };
    marked(c, n.get()).is_none()
        && c.markers
            .iter()
            .any(|m| matches!(m, Marker::Park(p) if p.blueprint == n))
}

/// Whether the millwright reads an answer on the ticket now, as the
/// parent's `reads_answers` rules: an open ticket that waits for a person,
/// with no cycle, planning session or start on it.
fn reads_answers(item: &WorkItem) -> bool {
    let carries = |label: &str| {
        item.ticket
            .digest
            .marks
            .contains(&github_client::legacy::mark_of(label))
    };
    ticket_chat::is_open(item) && carries(NEEDS_PERSON) && !BUSY.iter().any(|l| carries(l))
}

/// Where the millwright's ask on ticket `n` that it still waits on is among
/// the ticket's comments, and the comments, as the parent's `last_ask`.
fn last_ask<'a>(item: &'a WorkItem, n: u64, who: &Machine) -> Option<(usize, Vec<&'a Comment>)> {
    if !reads_answers(item) {
        return None;
    }
    let all: Vec<&Comment> = item.ticket_comments().items.iter().collect();
    let at = all
        .iter()
        .rposition(|c| millwrights(who, c) && decision(c, n).is_some())?;
    let later_park = all[at + 1..]
        .iter()
        .any(|c| factorys(who, c) && parks(c, n));
    (decision(all[at], n) == Some(MillwrightAction::Ask) && !later_park).then_some((at, all))
}

/// The logins of the people who commented on ticket `n` after the
/// millwright's newest ask, each once, in lower case, as the parent's
/// `ask_candidates`.
pub fn item_ask_candidates(item: &WorkItem, n: u64, who: &Machine) -> BTreeSet<String> {
    let Some((at, all)) = last_ask(item, n, who) else {
        return BTreeSet::new();
    };
    all[at + 1..]
        .iter()
        .filter(|c| !machines(who, c))
        .map(|c| author(c).to_ascii_lowercase())
        .filter(|l| !l.is_empty())
        .collect()
}

/// The millwright's ask on ticket `n` that no person who may write has
/// answered yet, as the parent's `open_ask`.
pub fn item_open_ask(
    item: &WorkItem,
    n: u64,
    who: &Machine,
    writers: &BTreeSet<String>,
) -> Option<Ask> {
    let (at, all) = last_ask(item, n, who)?;
    let answered = all[at + 1..]
        .iter()
        .any(|c| !machines(who, c) && writers.contains(&author(c).to_ascii_lowercase()));
    if answered {
        return None;
    }
    let b = &all[at].body;
    Some(Ask {
        question: quoted(b, QUESTION_HEAD).unwrap_or_default(),
        options: listed(b, OPTIONS_HEAD),
    })
}

/// What the millwright did on ticket `n`, oldest first, in Obeya's words,
/// as the parent's `millwright_acts`: told by its marker, never by the
/// login, which it shares with the factory.
pub fn item_millwright_acts(item: &WorkItem, n: u64) -> Vec<Value> {
    let text = rewritten(&item.ticket.text)
        .then(|| json!({ "what": "The millwright changed the ticket's text.", "at": null }));
    text.into_iter()
        .chain(item.ticket_comments().items.iter().filter_map(|c| {
            let what = match marked(c, n)? {
                Marked::Said(MillwrightAction::Retry) => {
                    "The millwright asked the factory to try again.".to_owned()
                }
                Marked::Said(Decided::Change) => {
                    "The millwright asked the factory to try again, working differently.".to_owned()
                }
                Marked::Said(MillwrightAction::Person) => {
                    "The millwright left this to a person.".to_owned()
                }
                Marked::Said(MillwrightAction::Ask) => match quoted(&c.body, QUESTION_HEAD) {
                    Some(q) => format!("The millwright asks: {q}"),
                    None => "The millwright asks a question.".to_owned(),
                },
                Marked::Said(MillwrightAction::Finish) => "The millwright asked the factory to finish this as it is, since what failed is outside the change.".to_owned(),
                Marked::Said(MillwrightAction::Answer) => {
                    "The millwright answered the factory's question.".to_owned()
                }
                Marked::Unreadable => "The millwright commented on this.".to_owned(),
            };
            Some(json!({ "what": what, "at": c.created.secs() }))
        }))
        .collect()
}

/// The open pull requests that close the ticket, in the board's order.
pub fn item_open_pulls(item: &WorkItem) -> Vec<u64> {
    item.changes
        .items
        .iter()
        .filter(|c| c.state == ChangeState::Open)
        .map(|c| c.no.get())
        .collect()
}
