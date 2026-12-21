//! The workshop's parts as the liveness check found them, and its changes,
//! and the beat each factory's session writes, which the check reads.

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

/// The liveness file of one factory's session, `liveness/<factory>.json`
/// in the workshop's state directory (spec `2026-11-06-liveness.md`). The
/// workshop's session writes it and the loop's liveness check reads it
/// through Incus. Each time is in seconds since the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beat {
    /// When the first session since the last pass started: a pass's age
    /// counts from here until a pass ends. A restart keeps it.
    pub started: Seconds,
    /// When the last pass settled, whatever it found. A restart keeps it.
    pub pass: Option<Seconds>,
    /// Since when an administrator's message has waited for pi's answer.
    /// A restart keeps it.
    pub waiting: Option<Seconds>,
}
