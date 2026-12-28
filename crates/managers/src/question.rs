//! What a person is asked, one question at a time.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

use messages::{FactoryName, Login, TicketRef};
use tehas_ports::At;

use crate::record::{Stage, stands};
use crate::{
    About, Did, Holds, Manager, Matter, MatterState, Now, QuestionNo, Record, Refusal, fits,
    is_person,
};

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

/// A person's press on a question, with what the caller read for it.
#[derive(Clone, Copy, Debug)]
pub struct Press<'a> {
    pub who: &'a Login,
    pub rights: &'a Rights,
    /// The choice, by its place.
    pub choice: usize,
    /// What the matter's subject reads as now. A question of no matter has
    /// no use for it.
    pub now: &'a Now,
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
    let of_matter = matches!(q.about, About::Matter(_));
    let agreement = match q.agrees {
        Some(choice) => of_matter && choice < q.choices.len(),
        None => !of_matter,
    };
    if !agreement {
        return Err(Refusal::BadAgreement);
    }
    let audience = match &q.from {
        Some(manager) => q.to == Audience::of(manager),
        None => !of_matter,
    };
    if audience {
        Ok(())
    } else {
        Err(Refusal::WrongAudience)
    }
}

/// The question of `open` that is shown to `to` now. One that was shown stays until it
/// ends. Else it is the one most tickets wait for, then the oldest, then the
/// one with the lowest number.
pub fn next<'a>(
    open: impl IntoIterator<Item = &'a Question>,
    to: &Audience,
) -> Option<&'a Question> {
    let mine = open
        .into_iter()
        .filter(|q| q.to == *to && q.ended.is_none());
    mine.min_by_key(|q| {
        let unseen = q.shown.is_none();
        let order = unseen.then_some((Reverse(q.blocks.len()), q.asked));
        (unseen, q.shown, order, q.no)
    })
}

/// Whether `who` is a person who answers for `manager`, by these rights. Who
/// may answer its questions may also undo its decisions, and give back what
/// stepped back: this is the one place that says who.
pub fn answers_for(who: &Login, rights: &Rights, manager: &Manager) -> bool {
    has_right(who, rights, &Audience::of(manager))
}

pub(crate) fn has_right(who: &Login, rights: &Rights, to: &Audience) -> bool {
    let right = match to {
        Audience::Factory(factory) => rights.approves.get(factory).copied(),
        Audience::Industry => rights.industry,
    };
    is_person(who) && right == Some(true)
}

/// Whether the person `who`, with these rights, may answer `q`: one that can
/// be put and has not ended. An app is no person.
pub fn may_answer(q: &Question, who: &Login, rights: &Rights) -> bool {
    q.ended.is_none() && check_question(q).is_ok() && has_right(who, rights, &q.to)
}

/// What a press on `q` did, or why it does nothing. `matter` is the one the
/// question is about, if it is about one. Only the choice that agrees decides
/// it: every other one is a no.
pub fn chosen(q: &Question, matter: Option<&Matter>, press: &Press) -> Result<Did, Refusal> {
    let choice = press.choice;
    if choice >= q.choices.len() {
        return Err(Refusal::NoSuchChoice);
    }
    check_question(q)?;
    if q.ended.is_some() {
        return Err(Refusal::Ended);
    }
    if !may_answer(q, press.who, press.rights) {
        return Err(Refusal::MayNotAnswer);
    }
    match (&q.about, matter) {
        (About::Matter(no), Some(m)) if m.no == *no && asks(q, m) => {
            if m.state != MatterState::Proposed {
                Err(Refusal::Ended)
            } else if stands(&m.on, press.now, Stage::Proposed) != Holds::Yes {
                Err(Refusal::Changed)
            } else if q.agrees == Some(choice) {
                Ok(Did::Action(m.action))
            } else {
                Ok(Did::Refuse(m.action))
            }
        }
        (About::Matter(_), _) | (_, Some(_)) => Err(Refusal::NotItsMatter),
        (_, None) => Ok(Did::Answer(choice)),
    }
}

/// Whether the manager that asks `q` is the one of `m`, and may want it.
fn asks(q: &Question, m: &Matter) -> bool {
    m.question == Some(q.no)
        && q.from.as_ref() == Some(&m.manager)
        && fits(&m.manager, m.action, &m.on)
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
