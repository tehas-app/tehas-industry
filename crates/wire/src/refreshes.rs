//! A factory's refresh asks, as the snapshot carries them
//! (tehas-industry#1042): what industry asked of each conflicting pull
//! request and what came of it, and what the factory says holds a refresh.
//! The millwright's takeover reads the asks from `industry status --json`,
//! and the workshop's overlap hold the asks still pending
//! (tehas-industry#824).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Seconds;

/// How long `tehasbot refresh --pr N` may take. Its own calls to GitHub wait
/// up to 20 s, and the exec into the machine comes on top. The backend runs
/// the ask with it, and the loop bounds a flight of asks by it.
pub const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);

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
    /// Each pull request the loop asks no refresh for because its paths
    /// may meet an issue that runs or the start order lets start, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<Held>,
}

/// How long after the loop asked for a refresh the workshop counts it as
/// asked: twice the loop's `control::refresh::RECHECK`, which asks again
/// while the pull request still conflicts. An ask the factory dropped
/// stops holding after it.
pub const ASKED_HOLDS: Seconds = 1_200;

/// A refresh the loop holds for the overlap hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub pr: u64,
    /// Why, for a person.
    pub why: String,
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

    /// The factory took the ask within [`ASKED_HOLDS`] of `now`, so a
    /// refresh may be about to change the pull request's paths. An ask from
    /// later than `now` counts, so a clock set back never lets an issue
    /// start beside it.
    pub fn pending(&self, now: Seconds) -> bool {
        self.outcome == "asked" && (self.at > now || now - self.at < ASKED_HOLDS)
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
