//! What the rules say to a message.

use crate::Refusal;

/// Whether a message is taken. Taken means delivered: it starts no work,
/// approves nothing and merges nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Take,
    /// It waits until a person presses.
    AskPerson(Why),
    Refuse(Refusal),
}

/// Why a message waits for a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The request came through the asked factory already.
    ComesBack,
    /// The request came through as many factories as it may.
    LongChain,
    /// Words of a private repository would stand on a public one.
    PrivateToPublic,
    /// An agent asks for work in another factory.
    AgentsAsk,
    /// A side is private, or was not read.
    PrivateSide,
    /// A side works on another repository than when the message was put, or
    /// it was not known then which one that is.
    OtherRepository,
    /// It is a person's own message, and they did not press for this text, or
    /// not for repositories that are read by these.
    PressedOther,
}
