//! Whether a factory's concierge may be open. Pure: what was seen goes in and
//! a state comes out (AGENTS rule 4 holds for this decision too). It is open
//! only while all of these hold (spec, "The gate"):
//!
//! 1. A stranger can see the repository.
//! 2. The key sees no tool beyond what the dashboard shows.
//! 3. The factory says the repository the settings say.

/// The tools a dashboard key has. A key that lists any other is too wide.
pub const ALLOWED: [&str; 4] = [
    "factory_status",
    "factory_issues",
    "factory_endings",
    "factory_stats",
];

/// How long an open gate lives on answers that cannot be read.
const UNKNOWN_SECS: i64 = 1800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Public,
    Private,
    /// An answer that could not be read, or no answer.
    Unknown,
}

/// One round's answers. None is an answer that could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub repo: Seen,
    pub tools: Option<Vec<String>>,
    pub repo_said: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Open { checked: i64 },
    Closed { why: String, since: i64 },
}

impl Default for State {
    /// Every factory starts closed.
    fn default() -> State {
        State::Closed {
            why: "unchecked".to_owned(),
            since: 0,
        }
    }
}

fn closed(state: &State, why: &str, now: i64) -> State {
    let since = match state {
        State::Closed { since, .. } => *since,
        State::Open { .. } => now,
    };
    State::Closed {
        why: why.to_owned(),
        since,
    }
}

/// The state after `look`. What is known to be wrong closes at once, whatever
/// else is unknown. Only a whole good answer opens or renews.
pub fn next(state: &State, look: &Look, want_repo: &str, now: i64) -> State {
    if look.repo == Seen::Private {
        return closed(state, "private", now);
    }
    if let Some(tools) = &look.tools
        && !tools.iter().all(|t| ALLOWED.contains(&t.as_str()))
    {
        return closed(state, "scope", now);
    }
    // GitHub's names do not care for case.
    if let Some(said) = &look.repo_said
        && !said.eq_ignore_ascii_case(want_repo)
    {
        return closed(state, "repository", now);
    }
    if look.repo == Seen::Public && look.tools.is_some() && look.repo_said.is_some() {
        return State::Open { checked: now };
    }
    match state {
        State::Open { checked } if now - checked <= UNKNOWN_SECS => state.clone(),
        State::Open { .. } => closed(state, "unknown", now),
        State::Closed { .. } => state.clone(),
    }
}
