//! A sandbox's one rule for life (#1849, tehas-docs
//! `outputs/2026-11-26-sandbox-spec.md` section 6): it lives while it is
//! used, and after `[sandbox] idle` with no use it is saved and removed.
//! And the rescue branches a save leaves, kept until the person's next
//! login names them. Pure: the caller passes the clock and what the front
//! door saw.

use std::collections::BTreeMap;

use decision::Seconds;
use serde::{Deserialize, Serialize};

/// What the front door (#1847) saw of a sandbox's use, from herdr.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Use {
    /// The last typing or output in any of its panes. None: none seen.
    pub last: Option<Seconds>,
    /// An agent in it that herdr reports as working or blocked, now.
    pub busy: bool,
}

/// What the rule says of a sandbox now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    Lives,
    /// No use for `idle` or more: save it and remove it.
    Idle,
}

/// The rule: a sandbox that started at `since` lives while it is used.
/// Being detached does not count against it; an agent at work or blocked
/// keeps it. Otherwise it is idle once `idle` has passed since its last
/// use, or since it started when no use was seen. A clock that went back
/// is read as no time passed.
pub fn life(idle: Seconds, since: Seconds, used: Use, now: Seconds) -> Life {
    if used.busy {
        return Life::Lives;
    }
    let from = used.last.map_or(since, |last| last.max(since));
    if now.saturating_sub(from) >= idle {
        Life::Idle
    } else {
        Life::Lives
    }
}

/// What a save of an idle sandbox pushed as the person: the rescue branch
/// and every branch that went with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rescue {
    /// `sandbox/<login>/<date>`, the changes and stashes as one commit.
    pub branch: String,
    pub pushed: Vec<String>,
}

/// The rescues waiting for each person's next login, by factory and login.
/// The caller keeps them between turns.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rescues(BTreeMap<String, BTreeMap<String, Rescue>>);

impl Rescues {
    /// Keep `rescue` for `login`'s next sandbox on `factory`, in place of
    /// one kept before.
    pub fn keep(&mut self, factory: &str, login: &str, rescue: Rescue) {
        self.0
            .entry(factory.to_owned())
            .or_default()
            .insert(login.to_owned(), rescue);
    }

    /// The rescue waiting for `login` on `factory`, taken: it is named once.
    pub fn take(&mut self, factory: &str, login: &str) -> Option<Rescue> {
        let logins = self.0.get_mut(factory)?;
        let rescue = logins.remove(login);
        if logins.is_empty() {
            self.0.remove(factory);
        }
        rescue
    }
}
