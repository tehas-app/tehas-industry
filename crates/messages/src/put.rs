//! A message as it is put: who says what to whom.

use tehas_ports::NotValid;

use crate::{Body, FactoryName, Kind, Login, TicketRef};

/// Who put a message. The caller sets it from how the message came in, and
/// never from what the message says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sender {
    /// The cycle that works on this ticket.
    Cycle(TicketRef),
    Millwright(FactoryName),
    ProjectManager(FactoryName),
    ProgramManager,
    /// A person who signed in, on the pages of this factory.
    Person {
        login: Login,
        at: FactoryName,
    },
    /// A person on the industry's host.
    Operator,
    Industry,
}

impl Sender {
    /// The factory it speaks from.
    pub fn factory(&self) -> Option<&FactoryName> {
        match self {
            Sender::Cycle(TicketRef { factory, .. })
            | Sender::Millwright(factory)
            | Sender::ProjectManager(factory)
            | Sender::Person { at: factory, .. } => Some(factory),
            Sender::ProgramManager | Sender::Operator | Sender::Industry => None,
        }
    }
}

/// Who a message is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Receiver {
    Factory(FactoryName),
    Ticket(TicketRef),
    ProgramManager,
    Operator,
}

/// The sender's own key for "the same message again".
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key(String);

impl Key {
    /// The key, when it is 1 to 128 ASCII letters, digits, `-`, `_`, `.` and
    /// `:`, as a sender of the chat gives one.
    pub fn new(key: impl Into<String>) -> Result<Self, NotValid> {
        let key = key.into();
        let ok = (1..=128).contains(&key.len())
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b));
        if ok {
            Ok(Self(key))
        } else {
            Err(NotValid {
                what: "message key",
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A message somebody puts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Put {
    pub by: Sender,
    pub to: Receiver,
    /// The ticket it is about. For a request it is the ticket that asks.
    pub about: Option<TicketRef>,
    pub key: Option<Key>,
    pub body: Body,
}

impl Put {
    pub fn kind(&self) -> Kind {
        self.body.kind()
    }
}
