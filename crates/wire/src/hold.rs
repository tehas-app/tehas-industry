//! A person's drain or stop of a factory, as the snapshot carries it.

use serde::{Deserialize, Serialize};

/// Who drained or stopped a factory, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// When the hold began, an ISO time in UTC. A stop keeps the time of
    /// the drain before it: the factory has been held since then.
    pub since: String,
    pub by: String,
    #[serde(default)]
    pub reason: Option<String>,
    /// The machine is stopped too, not only drained.
    #[serde(default)]
    pub stopped: bool,
}

impl Hold {
    /// The note as `industry status` and the sweep print it, after `held`.
    pub fn line(&self) -> String {
        let what = if self.stopped { "stopped" } else { "drained" };
        let why = self.reason.as_deref().unwrap_or("no reason given");
        format!("{what} since {} by {}: {why}", self.since, self.by)
    }
}
