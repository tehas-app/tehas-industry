//! Who and what a message can name. A name is a part of the industry, never
//! a session: it stays the same when a session starts again.

use queue::login::{is_login, is_login_or_bot, is_name};
use tehas_ports::TicketKey;

/// A message's id, as the store gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(pub u64);

/// A factory's name in the settings, by their rule for a name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactoryName(String);

impl FactoryName {
    /// None for a text that the settings take for no name.
    pub fn new(name: &str) -> Option<Self> {
        is_name(name).then(|| Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A login on the code host. Two are equal when they are the same name in any
/// case. `acme` and `acme[bot]` are two accounts, a person's and an app's, so
/// neither has the other's rights, although the rest of the industry folds
/// them ([`queue::login::same_login`]). An app whose `[bot]` was left out
/// looks like a person here: whoever makes a [`crate::Sender::Person`] or a
/// [`crate::Press`] asks the code host for the kind of the account.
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

    /// Whether it is written as an app's.
    pub(crate) fn is_app(&self) -> bool {
        !is_login(&self.0)
    }
}

impl PartialEq for Login {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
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
