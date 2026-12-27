//! What a refusal says to the one who sent the message.

use crate::{Limit, Refusal, Visibility};

/// One sentence. A sender on a public repository, or on one that was not
/// read, hears the same for all that hangs on the other side.
pub fn says(refusal: &Refusal, sender: Option<Visibility>) -> &'static str {
    let hidden = "That factory takes no messages from here.";
    let private = sender == Some(Visibility::Private);
    match refusal {
        Refusal::SideNotRead if private => {
            "One of the two repositories could not be read, so it is tried again."
        }
        Refusal::NamesPrivate if private => {
            "The text names a private repository, and others can read that factory's."
        }
        Refusal::NotTaken | Refusal::SideNotRead | Refusal::NamesPrivate => hidden,
        Refusal::WrongBody => "The body is of another kind of message.",
        Refusal::Empty => "The message says nothing.",
        Refusal::TooLong(_) => "The text is too long.",
        Refusal::HoldsSecret => "The text holds what looks like a token, a key or a password.",
        Refusal::KeyTaken => "Another message was sent under this key.",
        Refusal::OwnFactory => "That is this factory's own repository: file an issue.",
        Refusal::NoReleaseYet => "A request can wait for a merge, and not for a release yet.",
        Refusal::NoTicket => "A request names the ticket that waits for it.",
        Refusal::StillOpen(_) => "This ticket has an open request to that factory.",
        Refusal::SaidNo(_) => "That factory said no to this request, and only a person asks again.",
        Refusal::TooMany { limit, .. } => match limit {
            Limit::NotesAnHour => "Too many notes in an hour.",
            Limit::NotesWaiting => "Too many notes wait for that factory.",
            Limit::RequestsOpen => "Too many requests to that factory are open.",
            Limit::RequestsADay => "Too many requests in a day.",
        },
    }
}
