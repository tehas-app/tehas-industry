//! What a page gets of the question that waits. The caller asks [`factories`]
//! which ones each question names, and reads which of their repositories the
//! person may read, before it asks [`shown`].

use std::collections::{BTreeMap, BTreeSet, HashSet};

use messages::{FactoryName, Login, Request, TicketRef};
use serde::Serialize;
use tehas_ports::TicketKey;

use crate::caller::seat;
use crate::question::has_right;
use crate::{
    About, Audience, By, Manager, Matter, Question, QuestionNo, Record, RecordNo, Rights, Subject,
    may_answer, next,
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

/// It is not known which factories the question names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;

/// What a page gets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Shown {
    /// The questions that wait and that the person may read, with the one
    /// that is shown.
    pub waiting: usize,
    /// Whether the person may answer: this question, or, when none is shown,
    /// those of this audience.
    pub may_answer: bool,
    /// None when none waits that the person may read.
    pub question: Option<ShownQuestion>,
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

/// What `who` gets of the questions of `open` that wait for `to`. `aside` is
/// the ones that the caller asks nobody here: a ticket on another list, or
/// the question of a manager that is not set any more. `reads` has every
/// factory of [`factories`], for each question.
///
/// A question that the person may not read, or for which that is not known,
/// is passed over. Nothing in the answer tells of it: it is the one that they
/// would get if the question were not there. So the caller itself has to say
/// when it could not read whether the person gets in to the page at all.
pub fn shown(
    open: &[Asking<'_>],
    to: &Audience,
    aside: &HashSet<QuestionNo>,
    reads: &BTreeMap<FactoryName, Reads>,
    who: &Login,
    rights: &Rights,
) -> Shown {
    let waits = |q: &Question| q.to == *to && q.ended.is_none() && !aside.contains(&q.no);
    let theirs = open
        .iter()
        .filter(|a| waits(a.question) && may_read(a, reads));
    let theirs: Vec<&Question> = theirs.map(|a| a.question).collect();
    let question = next(theirs.iter().copied(), to);
    Shown {
        waiting: theirs.len(),
        may_answer: match question {
            Some(q) => may_answer(q, who, rights),
            None => has_right(who, rights, to),
        },
        question: question.map(in_words),
    }
}

/// Whether one who `reads` the factories so may read the question. This is
/// the one place that says who may see a question of more than one factory:
/// only who may read them all. What is not known is no.
pub fn may_read(asking: &Asking<'_>, reads: &BTreeMap<FactoryName, Reads>) -> bool {
    let yes = |f: &FactoryName| reads.get(f) == Some(&Reads::Yes);
    factories(asking).is_ok_and(|all| all.iter().all(yes))
}

/// That one person may read one question, or one record. Only [`readable`]
/// and [`readable_record`] make one. A press and an undoing take it, so nobody
/// decides or undoes what they may not read. It counts for one of them, on
/// what the caller read right before it:
///
/// ```
/// fn copied<T: Clone>() {}
/// copied::<managers::Question>();
/// ```
///
/// ```compile_fail
/// fn copied<T: Clone>() {}
/// copied::<managers::Readable>();
/// ```
#[derive(Debug)]
pub struct Readable {
    what: Thing,
    who: Login,
}

#[derive(Debug, PartialEq, Eq)]
enum Thing {
    Question(QuestionNo),
    Record(RecordNo),
}

impl Readable {
    pub fn is_of(&self, question: QuestionNo, who: &Login) -> bool {
        self.what == Thing::Question(question) && self.who == *who
    }

    pub fn is_of_record(&self, record: RecordNo, who: &Login) -> bool {
        self.what == Thing::Record(record) && self.who == *who
    }
}

/// What lets `who`, who `reads` the factories so, press on the question. None
/// when they may not read it, by [`may_read`].
pub fn readable(
    asking: &Asking<'_>,
    reads: &BTreeMap<FactoryName, Reads>,
    who: &Login,
) -> Option<Readable> {
    may_read(asking, reads).then(|| Readable {
        what: Thing::Question(asking.question.no),
        who: who.clone(),
    })
}

/// The factories that a record names, as [`factories`] gives those of a
/// question about it. `record` is [`Also::Record`] or [`Also::RecordOn`].
pub fn record_factories(record: Also<'_>) -> Result<BTreeSet<FactoryName>, Unread> {
    let all = of_record(told(record)?.no, record)?;
    if all.is_empty() {
        return Err(Unread);
    }
    Ok(all)
}

/// What lets `who`, who `reads` the factories so, undo the record: only one
/// who may read them all.
pub fn readable_record(
    record: Also<'_>,
    reads: &BTreeMap<FactoryName, Reads>,
    who: &Login,
) -> Option<Readable> {
    let all = record_factories(record).ok()?;
    let yes = all.iter().all(|f| reads.get(f) == Some(&Reads::Yes));
    yes.then_some(Readable {
        what: Thing::Record(told(record).ok()?.no),
        who: who.clone(),
    })
}

fn told(also: Also<'_>) -> Result<&Record, Unread> {
    match also {
        Also::Record(r) | Also::RecordOn(r, _) => Ok(r),
        Also::Request(_) | Also::Named(_) => Err(Unread),
    }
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
