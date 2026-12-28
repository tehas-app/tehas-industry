//! Who and what a message can name. A name is a part of the industry, never
//! a session: it stays the same when a session starts again.

use queue::login::{is_login_or_bot, same_login};
use tehas_ports::TicketKey;

/// A message's id, as the store gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(pub u64);

/// A factory's name in the settings. The settings own the rule for a name,
/// so this holds the text it is given: the caller takes it from there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactoryName(String);

impl FactoryName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A person's login on the code host. Two are equal when they are one
/// account, whatever their case.
#[derive(Clone, Debug)]
pub struct Login(String);

impl Login {
    /// None for a text that cannot be a login.
    pub fn new(login: &str) -> Option<Self> {
        is_login_or_bot(login).then(|| Self(login.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl PartialEq for Login {
    fn eq(&self, other: &Self) -> bool {
        same_login(&self.0, &other.0)
    }
}

impl Eq for Login {}

/// A ticket of one factory.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TicketRef {
    pub factory: FactoryName,
    pub ticket: TicketKey,
}

/// The kinds of message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A short text, shown as data.
    Note,
    /// A ticket asks another factory for a change.
    Request,
    /// What became of a request.
    Answer,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Note, Kind::Request, Kind::Answer];

    /// The word a setting and a stored message name it by.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Note => "note",
            Kind::Request => "request",
            Kind::Answer => "answer",
        }
    }

    /// None for a word that names no kind: the caller refuses it.
    pub fn of(word: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == word)
    }
}
