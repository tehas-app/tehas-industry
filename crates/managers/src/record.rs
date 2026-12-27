//! A decision as a record, and what a receiver checks of it. A message holds
//! a record's number and never the decision: the receiver asks the store for
//! the record and [`holds`] with its own reading.

use messages::{FactoryName, Login, TicketRef};
use queue::{Move, Order, View, keep, settle};
use tehas_ports::{At, ChangeNo, CommitId, NotValid, Sha256};

use crate::sum::sha256;
use crate::{About, Action, Charter, Manager, Mode, QuestionNo, RecordNo, fits, is_person};

/// The longest reason, in characters.
pub const REASON_MAX: usize = 300;

/// Why something was done, in one or two sentences.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reason(String);

impl Reason {
    /// The reason, when it says something in 1 to [`REASON_MAX`] characters.
    pub fn new(text: impl Into<String>) -> Result<Self, NotValid> {
        let text = text.into();
        if !text.trim().is_empty() && text.chars().count() <= REASON_MAX {
            Ok(Self(text))
        } else {
            Err(NotValid { what: "reason" })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Who made a record. [`By::is_person`] tells a person from an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    Manager(Manager),
    /// A person who signed in.
    Person(Login),
    /// The industry's own rule. It only ever steps a manager back.
    Industry,
}

impl By {
    /// Whether a person made it, as [`is_person`] says.
    pub fn is_person(&self) -> bool {
        matches!(self, By::Person(login) if is_person(login))
    }
}

/// The exact thing a record or a matter is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// A ticket with this title and body, as [`ticket_sums`] gives them.
    Ticket {
        ticket: TicketRef,
        title: Sha256,
        body: Sha256,
    },
    /// A change at this commit.
    Change {
        factory: FactoryName,
        change: ChangeNo,
        commit: CommitId,
    },
    /// The order of a factory's work.
    Order {
        factory: FactoryName,
        before: Order,
        moved: Move,
        after: Order,
    },
    /// An order of requests between factories, or a plan of the machine.
    Between { text: Sha256 },
    /// What a manager may do.
    Mode { manager: Manager, action: Action },
    /// What a question was about that belongs to no matter.
    About(About),
}

/// What allowed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Grounds {
    /// The charter's line, and the charter's version.
    Charter { line: String, version: Sha256 },
    /// A person pressed.
    Press {
        login: Login,
        /// None for a press that answers no question.
        question: Option<QuestionNo>,
    },
    /// The industry's own rule.
    Rule,
}

/// What was done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Action(Action),
    /// A person's no to a proposal.
    Refuse(Action),
    /// A person's choice, by its place, on a question of no matter.
    Answer(usize),
    Undo(RecordNo),
    /// A manager's action went back to propose.
    StepBack,
    /// A person ended a step back.
    Restore,
}

/// A decision. The store only ever adds one: none is changed or deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub no: RecordNo,
    pub at: At,
    pub by: By,
    pub did: Did,
    pub on: Subject,
    pub grounds: Grounds,
    /// The manager whose proposal a person answered.
    pub proposed_by: Option<Manager>,
    pub why: Reason,
}

/// The sums of a ticket's title and body, in that order, as a factory takes
/// them of the text a person approved: the title without its line ends and
/// the body without carriage returns. The factory's own functions are not in
/// what industry vendors, so this is a second copy of them.
pub fn ticket_sums(title: &str, body: &str) -> (Sha256, Sha256) {
    let title = title.replace(['\r', '\n'], "");
    (sha256(&title), sha256(&body.replace('\r', "")))
}

/// What the caller reads now of the thing a record or a matter is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Now {
    Read(Subject),
    /// The order of the subject's factory, and its open work.
    Order(Order, View),
    /// It is closed, or not there any more.
    Gone,
    NotRead,
}

/// Whether a decision counts. Only `Yes` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Yes,
    /// It is a person's no.
    Refused,
    /// It decided no action: a choice, an undoing, a change of mode.
    NotAnAction,
    /// This record undid it.
    Undone(RecordNo),
    /// Who made it could not make it, or it names no grounds for it.
    Unfounded,
    /// The thing is another than the one decided on.
    Moved,
    Gone,
    NotRead,
}

/// Whether two orders are the same once both are in step with the open work,
/// as the sync brings the stored one. A ticket that left and came back can
/// still look like a move.
pub fn same_order(a: &Order, b: &Order, view: &View) -> bool {
    in_step(a, view) == in_step(b, view)
}

/// Whether `r` counts, with the records after it and what is there now.
pub fn holds(r: &Record, later: &[Record], now: &Now) -> Holds {
    match r.did {
        Did::Action(_) => {}
        Did::Refuse(_) => return Holds::Refused,
        Did::Answer(_) | Did::Undo(_) | Did::StepBack | Did::Restore => return Holds::NotAnAction,
    }
    // Whoever undid it: an undoing that should not be there is no reason to
    // act on the decision.
    if let Some(undone) = later.iter().find(|l| l.did == Did::Undo(r.no)) {
        return Holds::Undone(undone.no);
    }
    if !founded(r) {
        return Holds::Unfounded;
    }
    stands(&r.on, now, Stage::Done)
}

/// Whether the one who made `r`, a decision or a no, could make it: a manager
/// by its charter, or a person who answered a manager's question.
pub(crate) fn founded(r: &Record) -> bool {
    let (Did::Action(action) | Did::Refuse(action)) = r.did else {
        return false;
    };
    match (&r.by, &r.grounds) {
        (By::Manager(who), Grounds::Charter { line, .. }) => {
            r.did == Did::Action(action)
                && action.at_most() == Mode::Decide
                && *line == Charter::line(who, action)
                && fits(who, action, &r.on)
        }
        (By::Person(who), Grounds::Press { login, question }) => {
            let asked = r.proposed_by.as_ref();
            question.is_some()
                && login == who
                && is_person(login)
                && is_person(who)
                && asked.is_some_and(|m| fits(m, action, &r.on))
        }
        _ => false,
    }
}

/// Whether a subject is about something still to do or already done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// An order is the one before the move.
    Proposed,
    /// An order is the one after the move.
    Done,
}

/// Whether the thing in `on` still is as it was: `Yes`, `Moved`, `Gone` or
/// `NotRead`.
pub(crate) fn stands(on: &Subject, now: &Now, stage: Stage) -> Holds {
    let same = match (on, now) {
        (_, Now::Gone) => return Holds::Gone,
        (_, Now::NotRead) => return Holds::NotRead,
        (Subject::Order { before, after, .. }, Now::Order(order, view)) => {
            let then = match stage {
                Stage::Proposed => before,
                Stage::Done => after,
            };
            same_order(then, order, view)
        }
        // A reading of another sort says nothing of this subject.
        (Subject::Order { .. }, Now::Read(_)) | (_, Now::Order(..)) => return Holds::NotRead,
        (on, Now::Read(read)) => on == read,
    };
    if same { Holds::Yes } else { Holds::Moved }
}

/// `order` as the sync brings it in step with the open work.
pub(crate) fn in_step(order: &Order, view: &View) -> Order {
    settle(&keep(order, view), view)
}
