//! What a page gets of the question that waits. The caller reads which
//! repositories the person may read between [`candidate`] and [`shown`].

use std::collections::{BTreeMap, BTreeSet, HashSet};

use messages::{FactoryName, Request, TicketRef};
use serde::Serialize;
use tehas_ports::TicketKey;

use crate::caller::seat;
use crate::{
    About, Audience, By, Manager, Matter, Question, QuestionNo, Record, RecordNo, Subject, next,
};

/// Whether a person may read a factory's repository, as the caller read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    Yes,
    No,
    /// The code host could not tell.
    Unread,
}

/// A question, with what the caller read of the thing it is about.
#[derive(Clone, Copy, Debug)]
pub struct Asking<'a> {
    pub question: &'a Question,
    /// The matter it is about, when it is about one.
    pub matter: Option<&'a Matter>,
    /// The thing it is about, when the question holds only a number or a sum
    /// of it. None for a matter whose subject says it all.
    pub also: Option<Also<'a>>,
}

/// The thing a question is about, which names factories that the question
/// does not hold.
///
/// Where a set of names stands here, it is the caller's word: nothing tells
/// when one is left out of it. An empty one is refused, since each of those
/// things names one at least.
#[derive(Clone, Copy, Debug)]
pub enum Also<'a> {
    /// The request of [`About::Overdue`].
    Request(&'a Request),
    /// The record of [`About::Refused`].
    Record(&'a Record),
    /// The same, when the record is on a plan or on another question, with
    /// the factories that one names.
    RecordOn(&'a Record, &'a BTreeSet<FactoryName>),
    /// The factories that the message of [`About::Rounds`] names, its sender
    /// and its receiver, or that the plan of a matter names.
    Named(&'a BTreeSet<FactoryName>),
}

/// A right was not read, so nothing can be said of the question. That is no
/// refusal of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;

/// What a page gets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Shown {
    /// The questions that wait and that the person may read, with the one
    /// that is shown.
    pub waiting: usize,
    /// Whether the person may press a choice now.
    pub may_answer: bool,
    /// None when none waits, or when it is kept back.
    pub question: Option<ShownQuestion>,
    /// Why the question is kept back.
    pub kept_back: Option<&'static str>,
}

/// A question in the words of a page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShownQuestion {
    pub no: u64,
    pub ask: String,
    pub choices: Vec<String>,
    /// The recommended choice, by its place.
    pub recommend: usize,
    pub reason: String,
    /// The tickets that wait for the answer, by factory and number.
    pub blocks: Vec<String>,
    /// The manager that asks. None when the industry does.
    pub manager: Option<String>,
}

/// The question that `to` is shown now, of those that wait. `aside` is the
/// ones that the caller asks nobody here: a ticket on another list, or the
/// question of a manager that is not set any more.
pub fn candidate(
    mut open: Vec<Question>,
    to: &Audience,
    aside: &HashSet<QuestionNo>,
) -> Option<Question> {
    open.retain(|q| waits(q, to, aside));
    next(&open, to).cloned()
}

/// How many questions wait for `to` that the person may read, by the rule of
/// [`shown`]. One that is kept back or not read is left out: the count would
/// tell of it.
pub fn waiting(
    open: &[Asking<'_>],
    to: &Audience,
    aside: &HashSet<QuestionNo>,
    reads: &BTreeMap<FactoryName, Reads>,
) -> usize {
    let mine = open.iter().filter(|a| waits(a.question, to, aside));
    mine.filter(|a| kept_back(a, reads) == Ok(None)).count()
}

fn waits(q: &Question, to: &Audience, aside: &HashSet<QuestionNo>) -> bool {
    q.to == *to && q.ended.is_none() && !aside.contains(&q.no)
}

/// The factories that a question and what it is about name. The caller reads
/// for each whether the person may read its repository. [`Unread`] when some
/// cannot be known: what the question is about is missing, or another one, or
/// of another kind, or no factory is named at all. A factory that only the
/// words of the question name is not among them, nor one that the caller left
/// out of the names it gave.
pub fn factories(asking: &Asking<'_>) -> Result<BTreeSet<FactoryName>, Unread> {
    let q = asking.question;
    let mut all = match (&q.about, asking.matter, asking.also) {
        (About::Matter(no), Some(m), also) if m.no == *no => of_matter(m, also)?,
        (About::Overdue(id), None, Some(Also::Request(r))) if r.id == *id => of_request(r),
        (About::Refused { by, record }, None, Some(also)) => {
            let mut all = of_record(*record, also)?;
            all.insert(by.factory.clone());
            all
        }
        (About::Rounds(_), None, Some(Also::Named(names))) => given(names)?,
        _ => return Err(Unread),
    };
    all.extend(q.blocks.iter().map(|t| t.factory.clone()));
    if let Audience::Factory(factory) = &q.to {
        all.insert(factory.clone());
    }
    all.extend(q.from.as_ref().and_then(of_manager));
    if all.is_empty() {
        return Err(Unread);
    }
    Ok(all)
}

fn of_matter(m: &Matter, also: Option<Also<'_>>) -> Result<BTreeSet<FactoryName>, Unread> {
    let mut all = match (says_less(&m.on), also) {
        (false, None) => BTreeSet::new(),
        (true, Some(Also::Named(names))) => given(names)?,
        _ => return Err(Unread),
    };
    all.extend(of_manager(&m.manager));
    all.extend(of_subject(&m.on));
    Ok(all)
}

fn of_request(r: &Request) -> BTreeSet<FactoryName> {
    let ends = [&r.asking.factory, &r.to];
    ends.into_iter().chain(&r.through).cloned().collect()
}

fn of_record(no: RecordNo, also: Also<'_>) -> Result<BTreeSet<FactoryName>, Unread> {
    let (r, mut all) = match also {
        Also::Record(r) if !says_less(&r.on) => (r, BTreeSet::new()),
        Also::RecordOn(r, names) if says_less(&r.on) => (r, given(names)?),
        _ => return Err(Unread),
    };
    if r.no != no {
        return Err(Unread);
    }
    all.extend(of_subject(&r.on));
    all.extend(r.proposed_by.as_ref().and_then(of_manager));
    if let By::Manager(who) = &r.by {
        all.extend(of_manager(who));
    }
    Ok(all)
}

/// The names a caller gave: one at least.
fn given(names: &BTreeSet<FactoryName>) -> Result<BTreeSet<FactoryName>, Unread> {
    if names.is_empty() {
        return Err(Unread);
    }
    Ok(names.clone())
}

/// Whether the subject says less than the thing it stands for: a plan is only
/// a sum here, and another question's subject is what that one is about.
fn says_less(on: &Subject) -> bool {
    match on {
        Subject::Between { .. } | Subject::About(_) => true,
        Subject::Ticket { .. }
        | Subject::Change { .. }
        | Subject::Order { .. }
        | Subject::Mode { .. } => false,
    }
}

fn of_manager(who: &Manager) -> Option<FactoryName> {
    match who {
        Manager::Project(factory) => Some(factory.clone()),
        Manager::Program => None,
    }
}

fn of_subject(on: &Subject) -> Option<FactoryName> {
    match on {
        Subject::Ticket { ticket, .. } => Some(ticket.factory.clone()),
        Subject::Change { factory, .. } | Subject::Order { factory, .. } => Some(factory.clone()),
        Subject::Mode { manager, .. } => of_manager(manager),
        Subject::About(About::Refused { by, .. }) => Some(by.factory.clone()),
        Subject::About(_) | Subject::Between { .. } => None,
    }
}

/// What a person gets of a question. `waiting` is the count of [`waiting`],
/// and `may_answer` whether the person may answer the question at all.
/// `reads` has every factory of [`factories`].
pub fn shown(
    asking: &Asking<'_>,
    waiting: usize,
    may_answer: bool,
    reads: &BTreeMap<FactoryName, Reads>,
) -> Result<Shown, Unread> {
    let kept = kept_back(asking, reads)?;
    Ok(Shown {
        waiting,
        may_answer: may_answer && kept.is_none(),
        question: kept.is_none().then(|| in_words(asking.question)),
        kept_back: kept,
    })
}

/// Why a question is not shown to one who `reads` the factories so. This is
/// the one place that says who may see a question of more than one factory:
/// only who may read them all.
fn kept_back(
    asking: &Asking<'_>,
    reads: &BTreeMap<FactoryName, Reads>,
) -> Result<Option<&'static str>, Unread> {
    let mut kept = None;
    for factory in factories(asking)? {
        match reads.get(&factory) {
            Some(Reads::Yes) => {}
            Some(Reads::No) => kept = Some("This question names a factory you may not read."),
            Some(Reads::Unread) | None => return Err(Unread),
        }
    }
    Ok(kept)
}

fn in_words(q: &Question) -> ShownQuestion {
    let mut blocks: Vec<&TicketRef> = q.blocks.iter().collect();
    blocks.sort_by_key(|t| match &t.ticket {
        TicketKey::Number(n) => (&t.factory, n.get(), ""),
        TicketKey::Key(key) => (&t.factory, u64::MAX, key.as_str()),
    });
    ShownQuestion {
        no: q.no.get(),
        ask: q.ask.clone(),
        choices: q.choices.clone(),
        recommend: q.recommend,
        reason: q.reason.clone(),
        blocks: blocks.into_iter().map(ticket).collect(),
        manager: q.from.as_ref().map(seat),
    }
}

fn ticket(of: &TicketRef) -> String {
    let factory = of.factory.as_str();
    match &of.ticket {
        TicketKey::Number(n) => format!("{factory}#{n}"),
        TicketKey::Key(key) => format!("{factory}#{}", key.as_str()),
    }
}

impl Shown {
    /// The question that a person who may answer it saw now, which the store
    /// keeps. None for a reader: a look of theirs fixes no order.
    pub fn seen(&self) -> Option<QuestionNo> {
        let question = self.question.as_ref().filter(|_| self.may_answer)?;
        QuestionNo::new(question.no)
    }
}
