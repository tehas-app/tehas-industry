//! A factory's refresh asks, as the snapshot carries them
//! (tehas-industry#1042): what industry asked of each conflicting pull
//! request and what came of it, and what the factory says holds a refresh.
//! The millwright's takeover reads the asks from `industry status --json`,
//! and the workshop's overlap hold the asks still pending
//! (tehas-industry#824).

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
    /// Each pull request the loop asks no refresh for because its paths
    /// may meet an issue that runs or the start order lets start, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<Held>,
}

/// How long after the loop asked for a refresh the workshop counts it as
/// asked: twice [`decision::RECHECK`], after which the loop asks again
/// while the pull request still conflicts. An ask the factory dropped
/// stops holding after it.
pub const ASKED_HOLDS: Seconds = 2 * decision::RECHECK;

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
    pub outcome: AskOutcome,
    /// The factory's reason for a decline, or why an ask failed.
    #[serde(default)]
    pub why: Option<String>,
}

/// What came of the last ask, as the snapshot spells it. The loop is the
/// one writer, and the schema closes the set at these three words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskOutcome {
    /// `asked`: the factory wrote the request.
    Asked,
    /// `declined`: the factory said why it does not refresh it.
    Declined,
    /// `retry`: the ask failed and is made again.
    Retry,
}

impl Ask {
    /// The factory took the ask or answered it with a reason: industry did
    /// its part at this head.
    pub fn answered(&self) -> bool {
        matches!(self.outcome, AskOutcome::Asked | AskOutcome::Declined)
    }

    /// The factory took the ask within [`ASKED_HOLDS`] of `now`, so a
    /// refresh may be about to change the pull request's paths. An ask from
    /// later than `now` counts, so a clock set back never lets an issue
    /// start beside it.
    pub fn pending(&self, now: Seconds) -> bool {
        self.outcome == AskOutcome::Asked && (self.at > now || now - self.at < ASKED_HOLDS)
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
