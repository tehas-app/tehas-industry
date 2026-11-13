//! A factory's refresh asks, as the snapshot carries them
//! (tehas-industry#1042): what industry asked of each conflicting pull
//! request and what came of it, and what the factory says holds a refresh.
//! The millwright's takeover reads the asks from `industry status --json`.

use serde::{Deserialize, Serialize};

use crate::Seconds;

/// One factory's refreshes. Default, so a snapshot written before this
/// existed still reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refreshes {
    /// The last ask of each pull request at its current head, by number.
    #[serde(default)]
    pub asks: Vec<Ask>,
    /// The factory's `demand.refreshHold`, while it says something.
    #[serde(default)]
    pub hold: Option<Hold>,
}

/// The last ask for one pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub pr: u64,
    pub head_sha: String,
    /// When the factory first took or declined an ask at this head. A failed
    /// ask never starts it.
    pub since: Seconds,
    /// When the last ask was answered.
    pub at: Seconds,
    /// `asked` (the factory wrote the request), `declined` (it said why it
    /// does not refresh it) or `retry` (the ask failed and is made again).
    pub outcome: String,
    /// The factory's reason for a decline, or why an ask failed.
    #[serde(default)]
    pub why: Option<String>,
}

impl Ask {
    /// The factory took the ask or answered it with a reason: industry did
    /// its part at this head.
    pub fn answered(&self) -> bool {
        self.outcome == "asked" || self.outcome == "declined"
    }
}

/// What the factory says holds a refresh, and since when the loop read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub text: String,
    pub since: Seconds,
    /// It has held for longer than industry lets it pass unsaid, and
    /// `industry status` warns of it.
    #[serde(default)]
    pub lasts: bool,
}
