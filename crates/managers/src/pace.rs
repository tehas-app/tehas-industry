//! How long a manager may be silent, when it wakes, and what it may spend.

use std::collections::BTreeSet;

use messages::Seconds;
use tehas_ports::{At, Sha256};

use crate::{By, Did, Manager, Question, Record, RecordNo};

/// How long a request waits for a manager before a person is asked.
pub const REQUEST_WAIT: Seconds = 4 * 60 * 60;
/// The rounds one question gets between a manager and who asks.
pub const ROUNDS: u8 = 3;
/// The passes a manager may miss before it counts as silent.
const MISSED: Seconds = 2;

/// What a manager's passes say of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Alive,
    Silent,
}

/// Whether a manager that passes `every` so many seconds still does. One that
/// did not pass since it was turned on counts from then. A time after `now`,
/// which a clock that was set back leaves behind, says nothing: the other one
/// counts, and with none left the manager is silent until its next pass.
pub fn sign(last_pass: Option<At>, turned_on: At, every: Seconds, now: At) -> Sign {
    let known = [last_pass, Some(turned_on)].into_iter().flatten();
    let alive = known
        .filter_map(|since| age(since, now))
        .any(|age| age <= every.saturating_mul(MISSED));
    if alive { Sign::Alive } else { Sign::Silent }
}

/// The seconds from `since` to `now`, or None when it is after `now`.
fn age(since: At, now: At) -> Option<Seconds> {
    let age = now.secs().saturating_sub(since.secs());
    (age >= 0).then_some(age)
}

/// Whether a request that was `delivered` has waited too long for an answer.
/// One delivered after `now` has: how long it waits is not known.
pub fn overdue(delivered: At, answered: Option<At>, now: At) -> bool {
    answered.is_none() && age(delivered, now).is_none_or(|age| age >= REQUEST_WAIT)
}

/// Whether a pass has something to look at: `before` and `now` are the sums
/// of what the last pass read and of what this one reads.
pub fn wakes(before: Option<&Sha256>, now: &Sha256) -> bool {
    before != Some(now)
}

/// The tokens a manager spent today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spent {
    Known(u64),
    /// They could not be read.
    Unknown,
}

/// Whether a manager may call its model. What a call uses is known only after
/// it, so the last one can pass the limit.
pub fn may_call(spent: Spent, limit: u64) -> bool {
    match spent {
        Spent::Known(tokens) => tokens < limit,
        Spent::Unknown => false,
    }
}

/// What comes after some rounds on one question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Round {
    Again,
    AskPerson,
}

/// Whether a question that had this many rounds gets one more.
pub fn round(had: u8) -> Round {
    if had < ROUNDS {
        Round::Again
    } else {
        Round::AskPerson
    }
}

/// A day, in UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(i64);

impl Day {
    /// The day that holds this time.
    pub fn of(at: At) -> Day {
        Day(at.secs().div_euclid(24 * 60 * 60))
    }
}

/// What one manager cost and brought on one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Figures {
    /// None when it could not be read.
    pub tokens: Option<u64>,
    /// Its questions put to a person.
    pub asked: u32,
    /// Its decisions that a person undid, those a person had agreed to too.
    pub reversed: u32,
    /// The longest that one of its questions waited, of those that ended on
    /// the day.
    pub waited: Option<Seconds>,
}

/// The figures of `who` on `day`, from all records and questions.
pub fn figures(
    who: &Manager,
    day: Day,
    records: &[Record],
    questions: &[Question],
    spent: Spent,
) -> Figures {
    let own: BTreeSet<RecordNo> = records
        .iter()
        .filter(|r| matches!(r.did, Did::Action(_)))
        .filter(|r| r.by == By::Manager(who.clone()) || r.proposed_by.as_ref() == Some(who))
        .map(|r| r.no)
        .collect();
    let undone: BTreeSet<RecordNo> = records
        .iter()
        .filter(|r| Day::of(r.at) == day && r.by.is_person())
        .filter_map(|r| match r.did {
            Did::Undo(no) if own.contains(&no) => Some(no),
            _ => None,
        })
        .collect();
    let mine = || questions.iter().filter(|q| q.from.as_ref() == Some(who));
    let ended = mine().filter_map(|q| Some((q.asked, q.ended.filter(|e| Day::of(*e) == day)?)));
    Figures {
        tokens: match spent {
            Spent::Known(tokens) => Some(tokens),
            Spent::Unknown => None,
        },
        asked: count(mine().filter(|q| Day::of(q.asked) == day).count()),
        reversed: count(undone.len()),
        waited: ended
            .map(|(asked, ended)| ended.secs().saturating_sub(asked.secs()))
            .max(),
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
