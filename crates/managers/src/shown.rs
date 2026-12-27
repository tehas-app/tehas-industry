//! What a page gets of the question that waits. The caller reads which
//! repositories the person may read between [`candidate`] and [`shown`].

use std::collections::{BTreeMap, BTreeSet, HashSet};

use messages::{FactoryName, TicketRef};
use serde::Serialize;
use tehas_ports::TicketKey;

use crate::caller::seat;
use crate::{About, Audience, Manager, Matter, Question, QuestionNo, Subject, next};

/// Whether a person may read a factory's repository, as the caller read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    Yes,
    No,
    /// The code host could not tell.
    Unread,
}

/// A right was not read, so nothing can be said of the question. That is no
/// refusal of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;

/// What a page gets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Shown {
    /// The questions that wait, with the one that is shown.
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

/// How many questions wait for `to`, with the one of [`candidate`].
pub fn waiting(open: &[Question], to: &Audience, aside: &HashSet<QuestionNo>) -> usize {
    open.iter().filter(|q| waits(q, to, aside)).count()
}

fn waits(q: &Question, to: &Audience, aside: &HashSet<QuestionNo>) -> bool {
    q.to == *to && q.ended.is_none() && !aside.contains(&q.no)
}

/// The factories that `q`, and the matter it is about, name. The caller reads
/// for each whether the person may read its repository. A factory that only
/// the words of the question name is not among them, nor one that only a
/// message or a record it is about names.
pub fn factories(q: &Question, matter: Option<&Matter>) -> BTreeSet<FactoryName> {
    let mut all: BTreeSet<FactoryName> = q.blocks.iter().map(|t| t.factory.clone()).collect();
    if let Audience::Factory(factory) = &q.to {
        all.insert(factory.clone());
    }
    all.extend(q.from.as_ref().and_then(of_manager));
    all.extend(of_about(&q.about));
    if let Some(m) = matter {
        all.extend(of_manager(&m.manager));
        all.extend(of_subject(&m.on));
    }
    all
}

fn of_manager(who: &Manager) -> Option<FactoryName> {
    match who {
        Manager::Project(factory) => Some(factory.clone()),
        Manager::Program => None,
    }
}

fn of_about(about: &About) -> Option<FactoryName> {
    match about {
        About::Refused { by, .. } => Some(by.factory.clone()),
        About::Matter(_) | About::Overdue(_) | About::Rounds(_) => None,
    }
}

fn of_subject(on: &Subject) -> Option<FactoryName> {
    match on {
        Subject::Ticket { ticket, .. } => Some(ticket.factory.clone()),
        Subject::Change { factory, .. } | Subject::Order { factory, .. } => Some(factory.clone()),
        Subject::Mode { manager, .. } => of_manager(manager),
        Subject::About(about) => of_about(about),
        Subject::Between { .. } => None,
    }
}

/// What a person gets of `q`, one of `waiting`. `matter` is the one it is
/// about, and `reads` has every factory of [`factories`]: without either,
/// nothing can be said. `may_answer` is whether the person may answer it at
/// all.
pub fn shown(
    q: &Question,
    matter: Option<&Matter>,
    waiting: usize,
    may_answer: bool,
    reads: &BTreeMap<FactoryName, Reads>,
) -> Result<Shown, Unread> {
    if let About::Matter(no) = q.about
        && matter.is_none_or(|m| m.no != no)
    {
        return Err(Unread);
    }
    let kept = kept_back(&factories(q, matter), reads)?;
    Ok(Shown {
        waiting,
        may_answer: may_answer && kept.is_none(),
        question: kept.is_none().then(|| in_words(q)),
        kept_back: kept,
    })
}

/// Why a question that names these factories is not shown to one who `reads`
/// so. This is the one place that says who may see a question of more than
/// one factory: only who may read them all.
fn kept_back(
    named: &BTreeSet<FactoryName>,
    reads: &BTreeMap<FactoryName, Reads>,
) -> Result<Option<&'static str>, Unread> {
    let mut kept = None;
    for factory in named {
        match reads.get(factory) {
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
