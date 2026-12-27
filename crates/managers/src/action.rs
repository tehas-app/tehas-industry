//! What a manager can do, and what always goes to a person.

use std::fmt;

use crate::{Manager, Subject};

/// One kind of thing a manager can do. What always goes to a person has no
/// value here, so no record can say that a manager did it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    /// Asks on a ticket for what is missing.
    AskDetails,
    /// Answers a question about facts in the repository.
    AnswerFact,
    AcceptRequest,
    DeclineRequest,
    /// Sends a request back for a better text.
    ReturnRequest,
    /// Orders the work of one factory.
    OrderFactory,
    /// Orders the requests between factories.
    OrderBetween,
    /// Plans who uses the shared machine when.
    PlanMachine,
}

impl Action {
    pub const ALL: [Action; 8] = [
        Action::AskDetails,
        Action::AnswerFact,
        Action::AcceptRequest,
        Action::DeclineRequest,
        Action::ReturnRequest,
        Action::OrderFactory,
        Action::OrderBetween,
        Action::PlanMachine,
    ];

    /// The word the settings name it by.
    pub fn as_str(self) -> &'static str {
        match self {
            Action::AskDetails => "ask-details",
            Action::AnswerFact => "answer-fact",
            Action::AcceptRequest => "accept-request",
            Action::DeclineRequest => "decline-request",
            Action::ReturnRequest => "return-request",
            Action::OrderFactory => "order-factory",
            Action::OrderBetween => "order-between",
            Action::PlanMachine => "plan-machine",
        }
    }

    /// The furthest mode the settings may give it. A no to another factory
    /// makes that factory's ticket wait, so a person agrees to each one.
    pub fn at_most(self) -> Mode {
        match self {
            Action::DeclineRequest => Mode::Propose,
            Action::AskDetails
            | Action::AnswerFact
            | Action::AcceptRequest
            | Action::ReturnRequest
            | Action::OrderFactory
            | Action::OrderBetween
            | Action::PlanMachine => Mode::Decide,
        }
    }
}

/// What always goes to a person. No setting takes one of these words: they
/// are here for a clear refusal, and for the list a manager reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PersonOnly {
    /// Keys, logins and accounts.
    Access,
    /// Money and paid services.
    Money,
    /// A release, and a merge that publishes one by itself.
    Publish,
    Merge,
    Licence,
    /// Making something public or private.
    Visibility,
    /// The data of a real installation.
    RealData,
    /// Deleting what someone else made.
    DeleteOthers,
    /// Loosening a check, or waiving a repository's own rule for a merge.
    LoosenCheck,
    /// What a manager may do.
    ChangeCharter,
    /// Starting work on a ticket no person approved.
    StartWork,
}

impl PersonOnly {
    /// The whole list, and the one place it is kept.
    pub const ALL: [PersonOnly; 11] = [
        PersonOnly::Access,
        PersonOnly::Money,
        PersonOnly::Publish,
        PersonOnly::Merge,
        PersonOnly::Licence,
        PersonOnly::Visibility,
        PersonOnly::RealData,
        PersonOnly::DeleteOthers,
        PersonOnly::LoosenCheck,
        PersonOnly::ChangeCharter,
        PersonOnly::StartWork,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PersonOnly::Access => "access",
            PersonOnly::Money => "money",
            PersonOnly::Publish => "publish",
            PersonOnly::Merge => "merge",
            PersonOnly::Licence => "licence",
            PersonOnly::Visibility => "visibility",
            PersonOnly::RealData => "real-data",
            PersonOnly::DeleteOthers => "delete-others",
            PersonOnly::LoosenCheck => "loosen-check",
            PersonOnly::ChangeCharter => "change-charter",
            PersonOnly::StartWork => "start-work",
        }
    }
}

/// How far a manager may go with an action, the least first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// It does not do it.
    Off,
    /// It asks a person each time.
    #[default]
    Propose,
    /// It does it, and a person can undo it.
    Decide,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Off, Mode::Propose, Mode::Decide];

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Propose => "propose",
            Mode::Decide => "decide",
        }
    }

    /// None for a word that names no mode: the caller refuses it.
    pub fn of(word: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.as_str() == word)
    }
}

/// Why a word names no action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAction {
    Unknown,
    /// It names what always goes to a person.
    PersonOnly(PersonOnly),
}

impl fmt::Display for NoAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoAction::Unknown => f.write_str("no manager has such an action"),
            NoAction::PersonOnly(what) => {
                write!(f, "{} always goes to a person", what.as_str())
            }
        }
    }
}

impl std::error::Error for NoAction {}

/// The action `word` names.
pub fn action(word: &str) -> Result<Action, NoAction> {
    if let Some(action) = Action::ALL.into_iter().find(|a| a.as_str() == word) {
        return Ok(action);
    }
    let only = PersonOnly::ALL.into_iter().find(|p| p.as_str() == word);
    Err(only.map_or(NoAction::Unknown, NoAction::PersonOnly))
}

/// Whether `action` is one of this manager's.
pub fn belongs(action: Action, to: &Manager) -> bool {
    match action {
        Action::AskDetails | Action::AnswerFact => true,
        Action::AcceptRequest
        | Action::DeclineRequest
        | Action::ReturnRequest
        | Action::OrderFactory => matches!(to, Manager::Project(_)),
        Action::OrderBetween | Action::PlanMachine => *to == Manager::Program,
    }
}

/// Whether `who` may do `action` on `on` at all, in any mode: the action is
/// its own, `on` is what such an action is on, and a project manager keeps to
/// its own factory.
pub fn fits(who: &Manager, action: Action, on: &Subject) -> bool {
    let (sort, factory) = match on {
        Subject::Ticket { ticket, .. } => (
            matches!(
                action,
                Action::AskDetails
                    | Action::AnswerFact
                    | Action::AcceptRequest
                    | Action::DeclineRequest
                    | Action::ReturnRequest
            ),
            Some(&ticket.factory),
        ),
        Subject::Change { factory, .. } => (
            matches!(action, Action::AskDetails | Action::AnswerFact),
            Some(factory),
        ),
        Subject::Order { factory, .. } => (action == Action::OrderFactory, Some(factory)),
        Subject::Between { .. } => (
            matches!(action, Action::OrderBetween | Action::PlanMachine),
            None,
        ),
        Subject::Mode { .. } | Subject::About(_) => (false, None),
    };
    let its_own = match who {
        Manager::Project(own) => factory.is_none_or(|f| f == own),
        Manager::Program => true,
    };
    sort && its_own && belongs(action, who)
}
