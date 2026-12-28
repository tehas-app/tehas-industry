//! Whether a message was put before.

use crate::{Id, Kind, Put, Refusal, Sender, State};

/// A message that was taken before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub id: Id,
    pub put: Put,
    /// How far it came, for a request. None while its issue is not filed.
    pub state: Option<State>,
}

/// What a message is beside those before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Again {
    New,
    /// It was put before: this is the first one's id, and nothing is added.
    Same(Id),
    Refused(Refusal),
}

/// What `new` is beside the messages in `before`, the oldest first: the same
/// sender's under its key, and each request of its ticket to its receiver.
pub fn again(new: &Put, before: &[Seen]) -> Again {
    let same_key = |s: &&Seen| new.key.is_some() && s.put.key == new.key && s.put.by == new.by;
    if let Some(first) = before.iter().find(same_key) {
        return if first.put == *new {
            Again::Same(first.id)
        } else {
            Again::Refused(Refusal::KeyTaken)
        };
    }
    if new.kind() != Kind::Request {
        return Again::New;
    }
    if new.about.is_none() {
        return Again::Refused(Refusal::NoTicket);
    }
    let mut asked = before
        .iter()
        .filter(|s| s.put.kind() == Kind::Request)
        .filter(|s| s.put.about == new.about && s.put.to == new.to);
    let open = |s: &&Seen| s.state.as_ref().is_none_or(|state| !state.ended());
    if let Some(open) = asked.clone().find(open) {
        return Again::Refused(Refusal::StillOpen(open.id));
    }
    // The last one alone: a no that a person got past is over.
    match asked.next_back() {
        Some(last)
            if last.state == Some(State::Declined) && !matches!(new.by, Sender::Person { .. }) =>
        {
            Again::Refused(Refusal::SaidNo(last.id))
        }
        _ => Again::New,
    }
}
