//! Tickets that moved to another project, where the site gave them another id
//! and another key. Only the old address knows where one went, so a new ticket
//! that may be an old one is asked about before it gets a work order.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use tehas_ports::StableId;
use work_orders::{Error, RemoteRef, Store};

use crate::take::{Seen, newest, stops};

/// A question to the site: did the ticket `old` move, and where to?
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Question {
    /// The ticket that has a work order.
    pub old: RemoteRef,
    /// The new ticket that may be the same one, by its place in the list.
    pub new: usize,
}

/// What the site said to a [`Question`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// It moved, and has this id now.
    Moved(StableId),
    /// It did not move, or is not there.
    NotMoved,
    /// The site cannot be asked this.
    CannotSay,
    /// There is no answer yet.
    Later,
}

/// What [`settle`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settled {
    /// How many moves the work orders followed.
    pub moved: usize,
    /// The new tickets that may not get a work order in this pass.
    pub held_back: BTreeSet<usize>,
    /// How many questions had no answer with them.
    pub unanswered: usize,
    /// Moves that the store refused, by the new ticket, and why. Where both
    /// have a work order, whether to join them is a person's to say.
    pub refused: Vec<(usize, Error)>,
}

/// What to ask before the tickets in `seen` are taken in. `others` are the
/// tickets of other projects that were filed in the same seconds.
///
/// A new ticket may be an old one of its site when it was filed in the same
/// second as one that a work order holds at its live address: a move keeps that
/// time. The caller leaves the question out while it reads a project for the
/// first time, when every ticket is new.
pub fn questions(store: &Store, seen: &[Seen], others: &[Seen]) -> Result<Vec<Question>, Error> {
    let mut filed: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for old in newest(others).into_values() {
        filed
            .entry(others[old].created.secs())
            .or_default()
            .push(old);
    }
    let mut new: Vec<usize> = newest(seen).into_values().collect();
    new.sort_unstable();
    let mut asked = Vec::new();
    for new in new {
        let Some(same) = filed.get_mut(&seen[new].created.secs()) else {
            continue;
        };
        if !matches!(held(store, &seen[new].remote)?, Held::Nobody) {
            continue;
        }
        same.sort_unstable();
        for &old in same.iter() {
            let old = &others[old].remote;
            if one_site(old, &seen[new].remote) && matches!(held(store, old)?, Held::Live) {
                asked.push(Question {
                    old: old.clone(),
                    new,
                });
            }
        }
    }
    Ok(asked)
}

/// Whether two tickets are of one site. Only there an id names one ticket, and
/// only there one can move.
fn one_site(a: &RemoteRef, b: &RemoteRef) -> bool {
    (&a.system, &a.site) == (&b.system, &b.site)
}

/// How the store has a ticket.
enum Held {
    Live,
    Left,
    Nobody,
    /// It cannot be looked up, which is said when it is taken in.
    Unclear,
}

fn held(store: &Store, remote: &RemoteRef) -> Result<Held, Error> {
    match store.held(remote) {
        Ok(Some((_, held))) if held.live => Ok(Held::Live),
        Ok(Some(_)) => Ok(Held::Left),
        Ok(None) => Ok(Held::Nobody),
        Err(e) if stops(&e) => Err(e),
        Err(_) => Ok(Held::Unclear),
    }
}

/// Follows the moves that the site told of, before the tickets in `seen` are
/// taken in, and says which of them have to wait.
///
/// `asked` is all that [`questions`] gave. An answer that a ticket moved to
/// this one decides, whatever the others are. Else a question whose answer is
/// still to come, or is not among `answers`, makes it wait: a moved ticket
/// that is taken for a new one gets a second number. Else the ticket is a new
/// one. `by` is who tells of the move in the log.
pub fn settle(
    store: &mut Store,
    seen: &[Seen],
    asked: &[Question],
    answers: &[(Question, Answer)],
    by: &str,
) -> Result<Settled, Error> {
    let mut settled = Settled::default();
    let answered: HashSet<&Question> = answers.iter().map(|(question, _)| question).collect();
    for question in asked.iter().filter(|asked| !answered.contains(asked)) {
        settled.unanswered += 1;
        settled.held_back.insert(question.new);
    }
    let mut found = BTreeSet::new();
    for (question, answer) in answers {
        let Some(new) = seen.get(question.new) else {
            continue;
        };
        match answer {
            Answer::Moved(id)
                if new.remote.stable_id.as_ref() == Some(id)
                    && one_site(&question.old, &new.remote) =>
            {
                found.insert(question.new);
                // The claim has the time of the read, or the read that brings
                // the type and the page would be older than its own address.
                match store.follow(&question.old, &new.remote, by, new.read_at) {
                    Ok(_) => settled.moved += 1,
                    Err(e) if stops(&e) => return Err(e),
                    Err(e) => settled.refused.push((question.new, e)),
                }
            }
            Answer::Later => {
                settled.held_back.insert(question.new);
            }
            Answer::Moved(_) | Answer::NotMoved | Answer::CannotSay => {}
        }
    }
    settled.held_back.retain(|new| !found.contains(new));
    Ok(settled)
}
