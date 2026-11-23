//! What industry raises from its polls of one factory: the witness rules of
//! tehas's events spec, kept per factory. Pure: the loop reads the factory
//! and passes the answers and the time in; this says which events they
//! hold and keeps what it needs to say it once.
//!
//! - **Pull first.** Every event comes from a read of the factory API.
//! - **Once.** A (name, key) pair already raised for the factory and its
//!   `store` is dropped. A new `store` empties the seen set.
//! - **Order.** By `at`, then by the order within a cycle: started, parked,
//!   asked, ended.
//! - **Gaps.** History numbers each line it writes (the last part of its
//!   `cursor`). A number missing between the kept cursor and a line read is
//!   a line trimmed before industry read it: reported, and no event.
//! - **The limit is compared.** A change of its presence, `cycles`, `plan`
//!   or `reason` is an event; `until` and an expiry are not.

use std::collections::BTreeSet;

use factory_api::{Cycle, CycleKind, History, Limit, LimitSet, Running};
use serde::{Deserialize, Serialize};

use super::{
    At, CycleEnded, CycleParked, CycleStarted, Event, Key, LimitChanged, LimitState, Name, Payload,
};

/// The most (name, key) pairs kept per factory. The oldest by `at` go
/// first: a cycle's events are all raised within a few polls of its end, and
/// the history cursor keeps a line from being read twice.
pub const SEEN_MAX: usize = 512;

/// What industry keeps of one factory between polls.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Witness {
    /// The factory's store, from `tehas api --json`. None until the factory
    /// prints one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    store: Option<String>,
    /// The cursor of the last history line read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    seen: BTreeSet<Seen>,
    /// The cycles running at the last status, by key.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    running: BTreeSet<Key>,
    /// The last limit industry knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit: Option<Known>,
}

/// An event raised: ordered by its time, so the oldest is dropped first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Seen {
    #[serde(with = "super::rfc3339")]
    at: At,
    name: Name,
    key: Key,
}

/// The limit as industry last knew it, with what is compared.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    state: LimitState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cycles: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plan: Option<bool>,
    /// None when the read did not say: `status --json` gives the limit
    /// without its reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<Option<String>>,
}

impl Known {
    /// Whether `next` is another limit. A reason one side does not say is
    /// not compared.
    fn differs(&self, next: &Known) -> bool {
        let reason = match (&self.reason, &next.reason) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        };
        self.state.presence() != next.state.presence()
            || self.cycles != next.cycles
            || self.plan != next.plan
            || reason
    }

    /// The reason as last said, keeping the old one when `next` does not say.
    fn merged(self, next: Known) -> Known {
        Known {
            reason: next.reason.or(self.reason),
            ..next
        }
    }
}

impl LimitState {
    /// Whether there is a limit: none, unreadable, or one. An expiry keeps
    /// the limit; time passing changes nothing a person wrote.
    fn presence(self) -> u8 {
        match self {
            LimitState::None => 0,
            LimitState::Unreadable => 1,
            LimitState::Ok | LimitState::Expired => 2,
        }
    }
}

/// What a status read holds.
#[derive(Debug, Default)]
pub struct Started {
    pub events: Vec<Event>,
    /// A cycle running at the last status is not running now: its history
    /// line is worth reading.
    pub left: bool,
}

/// What a history read holds.
#[derive(Debug, Default)]
pub struct Lines {
    pub events: Vec<Event>,
    /// The lines trimmed before industry read them.
    pub gaps: Vec<Gap>,
    /// The work lines that cannot be raised: no readable start, end or
    /// outcome to key and fill them.
    pub unkeyed: u32,
    /// The first read: its lines set the cursor and raise nothing.
    pub first: bool,
}

/// Lines missing from history: every number after `after` and before
/// `before`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    pub after: u64,
    pub before: u64,
}

impl Witness {
    /// The cursor to read history after, or none for the first read.
    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }

    /// Take the factory's store. Another store numbers its cycles again, so
    /// the seen set, the cursor and the running cycles are emptied.
    pub fn store(&mut self, store: Option<&str>) {
        if self.store.as_deref() != store {
            self.seen.clear();
            self.cursor = None;
            self.running.clear();
            self.store = store.map(str::to_owned);
        }
    }

    /// The cycles first seen running in a status read.
    pub fn running(&mut self, running: &[Running]) -> Started {
        let mut events: Vec<Event> = Vec::new();
        let mut now = BTreeSet::new();
        for r in running {
            let p = started_of(r.issue, r.since);
            now.insert(p.key());
            if self.first_time(&p) {
                events.push(p.into());
            }
        }
        let left = self.running.iter().any(|k| !now.contains(k));
        self.running = now;
        ordered(&mut events);
        Started { events, left }
    }

    /// The events of the history lines read after [`Witness::cursor`], in
    /// the order the store wrote them. The first read only sets the cursor.
    pub fn history(&mut self, history: &History) -> Lines {
        let mut out = Lines {
            first: self.cursor.is_none(),
            ..Lines::default()
        };
        let mut last = self.cursor.as_deref().and_then(seq_of);
        for line in &history.cycles {
            let Some(seq) = line.cursor.as_deref().and_then(seq_of) else {
                if line.kind == CycleKind::Work && !out.first {
                    out.unkeyed += 1;
                }
                continue;
            };
            if last.is_some_and(|l| seq <= l) {
                continue;
            }
            if let Some(l) = last
                && seq > l + 1
            {
                out.gaps.push(Gap {
                    after: l,
                    before: seq,
                });
            }
            last = Some(seq);
            self.cursor.clone_from(&line.cursor);
            if out.first || line.kind != CycleKind::Work {
                continue;
            }
            match line_events(line) {
                Some(events) => {
                    for e in events {
                        if self.first_event(&e) {
                            out.events.push(e);
                        }
                    }
                }
                None => out.unkeyed += 1,
            }
        }
        if let Some(next) = history.next.as_deref().filter(|n| seq_of(n) > last) {
            self.cursor = Some(next.to_owned());
        }
        ordered(&mut out.events);
        out
    }

    /// The limit a read showed at `seen`, from `tehas limit --json` when
    /// `with_reason`, or from `status --json`, which gives no reason. The
    /// first limit known raises nothing; a limit in a state industry does not
    /// know is passed over.
    pub fn limit_read(&mut self, limit: &Limit, with_reason: bool, seen: At) -> Option<Event> {
        let state = state_of(limit)?;
        let next = Known {
            state,
            cycles: limit.cycles,
            plan: limit.plan,
            reason: with_reason.then(|| limit.reason.clone()),
        };
        self.limit_known(next, limit.until, seen)
    }

    /// The limit industry set at `at` with `tehas limit set`.
    pub fn limit_set(&mut self, set: &LimitSet, at: At) -> Option<Event> {
        let next = Known {
            state: LimitState::Ok,
            cycles: Some(set.cycles),
            plan: Some(set.plan),
            reason: Some(set.reason.clone()),
        };
        let until = at.checked_add_signed(chrono::Duration::seconds(i64::from(set.for_seconds)));
        self.limit_known(next, until, at)
    }

    fn limit_known(&mut self, next: Known, until: Option<At>, seen: At) -> Option<Event> {
        let Some(prev) = self.limit.take() else {
            self.limit = Some(next);
            return None;
        };
        let changed = prev.differs(&next);
        let next = prev.merged(next);
        let event = changed.then(|| {
            LimitChanged {
                set: None,
                state: next.state,
                cycles: next.cycles,
                plan: next.plan,
                until: until.filter(|_| next.state.presence() == 2),
                reason: next.reason.clone().flatten(),
                seen: Some(seen),
            }
            .into()
        });
        self.limit = Some(next);
        event
    }

    /// Whether `p` is raised for the first time, which it then is.
    fn first_time<P: Payload>(&mut self, p: &P) -> bool {
        let seen = Seen {
            at: p.at(),
            name: P::NAME,
            key: p.key(),
        };
        if self
            .seen
            .iter()
            .any(|s| s.name == seen.name && s.key == seen.key)
        {
            return false;
        }
        self.seen.insert(seen);
        while self.seen.len() > SEEN_MAX {
            self.seen.pop_first();
        }
        true
    }

    fn first_event(&mut self, e: &Event) -> bool {
        match e {
            Event::CycleStarted(p) => self.first_time(p),
            Event::CycleParked(p) => self.first_time(p),
            Event::QuestionAsked(p) => self.first_time(p),
            Event::CycleEnded(p) => self.first_time(p),
            Event::LimitChanged(p) => self.first_time(p),
            Event::Unknown => false,
        }
    }
}

/// `cycle.started` of the cycle of `issue` that started at `started`. The
/// factory prints neither the cycle id nor how and by whom it started in
/// `status --json` yet, so a start built from status and one built from a
/// history line carry the same fields: those two, and the key they make.
pub fn started_of(issue: u64, started: At) -> CycleStarted {
    CycleStarted {
        cycle: None,
        blueprint: issue,
        started,
        how: None,
        by: None,
    }
}

/// The events a work line of history witnesses, in the order within a
/// cycle: started, parked (if it parked), ended. None for a line with no
/// start, end or outcome to build them from.
pub fn line_events(line: &Cycle) -> Option<Vec<Event>> {
    let started = line.started?;
    let ended = line.ended?;
    let outcome = line.outcome.clone()?;
    let parked = line.parked.unwrap_or(false);
    let mut events: Vec<Event> = vec![started_of(line.issue, started).into()];
    if parked {
        events.push(
            CycleParked {
                cycle: None,
                blueprint: line.issue,
                started,
                at: ended,
                end: None,
                step: line.step.clone(),
                cap: line.cap.clone(),
                park_reason: line.park_reason.clone(),
                failure_kind: line.failure_kind.clone(),
                failure_cause: line.failure_cause.clone(),
                provider: line.provider.unwrap_or(false),
                repeat: line.repeat.and_then(std::num::NonZeroU32::new),
                change: None,
            }
            .into(),
        );
    }
    events.push(
        CycleEnded {
            cycle: None,
            blueprint: line.issue,
            started,
            ended,
            recorded: None,
            end: None,
            outcome,
            status: line.status.and_then(|s| u8::try_from(s).ok()),
            parked,
            signalled: false,
            change: None,
        }
        .into(),
    );
    Some(events)
}

/// The place of a line in the order the store wrote it: the last part of
/// its cursor.
fn seq_of(cursor: &str) -> Option<u64> {
    if !factory_api::cursor_shaped(cursor) {
        return None;
    }
    cursor.rsplit('-').next()?.parse().ok()
}

fn state_of(limit: &Limit) -> Option<LimitState> {
    use factory_api::LimitState as S;
    match limit.state {
        S::None => Some(LimitState::None),
        S::Ok => Some(LimitState::Ok),
        S::Expired => Some(LimitState::Expired),
        S::Unreadable => Some(LimitState::Unreadable),
        _ => None,
    }
}

/// By `at`, then the order within a cycle; the sort is stable, so the read's
/// own order breaks what is left.
pub fn ordered(events: &mut [Event]) {
    fn rank(e: &Event) -> u8 {
        match e.name() {
            Name::CycleStarted => 0,
            Name::CycleParked => 1,
            Name::QuestionAsked => 2,
            Name::CycleEnded => 3,
            _ => 4,
        }
    }
    events.sort_by_key(|e| (e.key_at().map(|(_, at)| at), rank(e)));
}
