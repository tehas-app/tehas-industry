//! The workshop's parts as the liveness check found them, and its changes.

use serde::{Deserialize, Serialize};

use crate::Seconds;

/// A part went failing or came back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub at: Seconds,
    pub part: String,
    /// The factory whose chat hears of it; none for all of them.
    pub factory: Option<String>,
    pub failing: bool,
    pub text: String,
}

/// One part as `industry status` and the landing page show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub factory: Option<String>,
    /// Since when it has failed; none while it works.
    pub failing_since: Option<Seconds>,
    pub why: Option<String>,
}
