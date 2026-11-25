//! GitHub as the operator's laptop asks it: the push of the moved tags to
//! the settings repository (`push_moved`), with the token `gh` is signed in
//! with here. The token travels only through git's askpass, never in an
//! argument, an environment value, a log or a file (AGENTS.md rule 5).

pub use crate::push::{ASKPASS, MovedFactory, PushError, PushOutcome, branch, push_moved};

/// `gh auth token`'s arguments.
pub fn token_read() -> Vec<String> {
    vec!["auth".to_owned(), "token".to_owned()]
}

/// A token is one word of visible ascii.
pub fn is_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic())
}
