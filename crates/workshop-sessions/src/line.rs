//! What the page shows: one line of a factory's conversation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The model's reply text.
    Millwright,
    /// What the administrator typed.
    Admin,
    /// An event millwright was handed and said something about.
    Factory,
    /// Events that needed nothing, counted.
    Folded,
    /// Millwright is at work ("Reading #943").
    Working,
    /// A reply that asks a person for something.
    Question,
    /// A quiet note from industry-workshop itself, such as a restart.
    Note,
    /// A message from a sender, a program with a key of its own. Never the
    /// administrator's: `from` names it.
    Sender,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub kind: Kind,
    pub text: String,
    /// GitHub issue and pull request URLs a Question offers as buttons.
    pub links: Vec<String>,
    pub at: i64,
    /// The sender's name on a `Sender` line, and the GitHub login of who
    /// sent an `Admin` line, where the chat has a sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}
