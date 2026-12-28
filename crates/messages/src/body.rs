//! What each kind of message says, and the check of it before anything else
//! looks at the message.

use crate::{Id, Kind, Limit, Seconds};

/// The longest note, in characters.
pub const NOTE_MAX: usize = 2_000;
/// The longest text of a request, in characters.
pub const REQUEST_MAX: usize = 16_000;
/// The longest text of an answer, in characters: a note's.
pub const ANSWER_MAX: usize = NOTE_MAX;

/// When what a request asks for is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoneWhen {
    /// Its change is merged.
    Merged,
    /// A release holds its change.
    Released,
}

/// What a message says, by its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Note {
        text: String,
    },
    Request {
        /// What a cycle needs to know to build it.
        text: String,
        done: DoneWhen,
        /// Asks for the front of the receiver's queue. It is about order
        /// alone, and the receiver's settings say whether it is heard.
        express: bool,
    },
    Answer {
        /// The request it answers.
        request: Id,
        text: String,
    },
}

impl Body {
    pub fn kind(&self) -> Kind {
        match self {
            Body::Note { .. } => Kind::Note,
            Body::Request { .. } => Kind::Request,
            Body::Answer { .. } => Kind::Answer,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Body::Note { text } | Body::Request { text, .. } | Body::Answer { text, .. } => text,
        }
    }
}

/// Why a message is refused. It repeats nothing of the message's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The body is another kind's.
    WrongBody,
    /// The text says nothing.
    Empty,
    /// The text is longer than this many characters.
    TooLong(usize),
    /// The text holds what looks like a token, a key or a password.
    HoldsSecret,
    /// It would name a repository that is private or not known where others
    /// can read it.
    NamesPrivate,
    /// The sender put another message under this key.
    KeyTaken,
    /// The receiver does not take it from this sender. The one word for every
    /// cause, so that it tells nobody which one it was.
    NotTaken,
    /// It would be refused for one of the sides that were not both read. It
    /// is not kept: the message waits, and is asked again.
    SideNotRead,
    /// A factory asks itself, by its name or by its repository: that is an
    /// issue.
    OwnFactory,
    /// It is to be done when released, and nothing reads yet whether a
    /// release holds a change.
    NoReleaseYet,
    /// A request that names no ticket that asks.
    NoTicket,
    /// The ticket's request to this receiver, this one, is still open.
    StillOpen(Id),
    /// The receiver said no to this request, and only a person asks again.
    SaidNo(Id),
    /// One message too many.
    TooMany {
        limit: Limit,
        /// When it may be put again. None when it waits on others and not on
        /// the clock.
        again: Option<Seconds>,
    },
}

/// Whether `body` can be the body of a message of `kind`.
pub fn check_body(kind: Kind, body: &Body) -> Result<(), Refusal> {
    if body.kind() != kind {
        return Err(Refusal::WrongBody);
    }
    let most = match kind {
        Kind::Note => NOTE_MAX,
        Kind::Request => REQUEST_MAX,
        Kind::Answer => ANSWER_MAX,
    };
    let text = body.text();
    if text.trim().is_empty() {
        return Err(Refusal::Empty);
    }
    if text.chars().count() > most {
        return Err(Refusal::TooLong(most));
    }
    if redact::holds_secret(text).is_some() {
        return Err(Refusal::HoldsSecret);
    }
    Ok(())
}
