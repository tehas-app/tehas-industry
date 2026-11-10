//! A factory's alerts, as the snapshot carries them (tehas-industry#470).

use serde::{Deserialize, Serialize};

use crate::Seconds;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Paused,
    Frozen,
    HeldByOne,
    Liveness,
}

impl Kind {
    /// The kind as the file and the journal name it.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Paused => "paused",
            Kind::Frozen => "frozen",
            Kind::HeldByOne => "held-by-one",
            Kind::Liveness => "liveness",
        }
    }
}

/// One alert: its kind, since when its condition holds (seconds since the
/// epoch), what it says for a person, and where to look.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub kind: Kind,
    pub since: Seconds,
    pub text: String,
    pub link: String,
}

impl Alert {
    /// Two alerts are the same alert when they are of one kind and point at
    /// one place: a factory can be held by two tickets at once, each its own
    /// alert, while its text may change from turn to turn (how much waits).
    pub fn key(&self) -> (Kind, &str) {
        (self.kind, &self.link)
    }
}
