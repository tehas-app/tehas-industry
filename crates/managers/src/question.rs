//! What a person is asked, one question at a time.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

use messages::{FactoryName, Login, TicketRef};
use queue::login::is_login;
use tehas_ports::At;

use crate::{About, Did, Manager, Matter, QuestionNo, Record, Refusal};

/// The choices a question may have.
pub const CHOICES: std::ops::RangeInclusive<usize> = 2..=4;

/// Whose list a question stands on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Audience {
    /// Those who may approve work in this factory.
    Factory(FactoryName),
    /// The people the settings name for the whole industry.
    Industry,
}

impl Audience {
    /// Who answers this manager.
    pub fn of(manager: &Manager) -> Audience {
        match manager {
            Manager::Project(factory) => Audience::Factory(factory.clone()),
            Manager::Program => Audience::Industry,
        }
    }
}

/// A question to a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub no: QuestionNo,
    pub about: About,
    pub to: Audience,
    /// The manager that asks. None when the industry does.
    pub from: Option<Manager>,
    pub ask: String,
    pub choices: Vec<String>,
    /// The recommended choice, by its place.
    pub recommend: usize,
    /// The choice that agrees to the matter, by its place. Only a question
    /// about a matter has one.
    pub agrees: Option<usize>,
    /// Why that choice is recommended.
    pub reason: String,
    /// The tickets that wait for the answer.
    pub blocks: HashSet<TicketRef>,
    pub asked: At,
    /// When a person first saw it.
    pub shown: Option<At>,
    pub ended: Option<At>,
}

/// What the caller read of a person. A right that was not read is no right.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    /// Whether the person may approve work, for each factory that was asked.
    pub approves: BTreeMap<FactoryName, bool>,
    /// Whether the settings name the person for the whole industry.
    pub industry: Option<bool>,
}

/// Whether `q` can be put to a person.
pub fn check_question(q: &Question) -> Result<(), Refusal> {
    let words: HashSet<&str> = q.choices.iter().map(|c| c.trim()).collect();
    if !CHOICES.contains(&q.choices.len()) || words.len() < q.choices.len() || words.contains("") {
        return Err(Refusal::BadChoices);
    }
    if q.recommend >= q.choices.len() {
        return Err(Refusal::NoRecommendation);
    }
    if q.ask.trim().is_empty() || q.reason.trim().is_empty() {
        return Err(Refusal::Empty);
    }
    let agreement = match q.agrees {
        Some(choice) => matches!(q.about, About::Matter(_)) && choice < q.choices.len(),
        None => !matches!(q.about, About::Matter(_)),
    };
    if agreement {
        Ok(())
    } else {
        Err(Refusal::BadAgreement)
    }
}

/// The question that is shown to `to` now. One that was shown stays until it
/// ends. Else it is the one most tickets wait for, then the oldest, then the
/// one with the lowest number.
pub fn next<'a>(open: &'a [Question], to: &Audience) -> Option<&'a Question> {
    let mine = || open.iter().filter(|q| q.to == *to && q.ended.is_none());
    let shown = mine().filter(|q| q.shown.is_some());
    shown
        .min_by_key(|q| (q.shown, q.no))
        .or_else(|| mine().min_by_key(|q| (Reverse(q.blocks.len()), q.asked, q.no)))
}

/// Whether the person `who`, with these rights, may answer `q`. An app is no
/// person, though its login compares equal to one.
pub fn may_answer(q: &Question, who: &Login, rights: &Rights) -> bool {
    let right = match &q.to {
        Audience::Factory(factory) => rights.approves.get(factory).copied(),
        Audience::Industry => rights.industry,
    };
    is_login(who.as_str()) && right == Some(true)
}

/// What a person's press on this choice of `q` did. `matter` is the one the
/// question is about, if it is about one. Only the choice that agrees decides
/// it: every other one is a no.
pub fn chosen(q: &Question, matter: Option<&Matter>, choice: usize) -> Result<Did, Refusal> {
    if choice >= q.choices.len() {
        return Err(Refusal::NoSuchChoice);
    }
    match (&q.about, matter) {
        (About::Matter(no), Some(m)) if m.no == *no => Ok(if q.agrees == Some(choice) {
            Did::Action(m.action)
        } else {
            Did::Refuse(m.action)
        }),
        (About::Matter(_), _) | (_, Some(_)) => Err(Refusal::NotItsMatter),
        (_, None) => Ok(Did::Answer(choice)),
    }
}

/// What a person is asked after the cycle on `by` refused what `record` told
/// it, with the records after that one. None once the decision was taken
/// back.
pub fn disputed(by: &TicketRef, record: &Record, later: &[Record]) -> Option<About> {
    let taken_back = later.iter().any(|l| l.did == Did::Undo(record.no));
    (!taken_back).then(|| About::Refused {
        by: by.clone(),
        record: record.no,
    })
}
