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
//!   `cursor`, `factory_api::cursor_seq`). A number missing between the kept cursor and a line read is
//!   a line trimmed before industry read it: reported, and no event.
//! - **The limit is compared.** A change of its presence, `cycles`, `plan`
//!   or `reason` is an event; `until` and an expiry are not.

use std::collections::BTreeSet;

use super::{BlueprintNo, ChangeNo, Login};
use chrono::{DateTime, Utc};
use factory_api::{Cycle, CycleKind, History, KnownLimitState, Limit, LimitSet, Running};
use serde::{Deserialize, Serialize};

use super::{
    At, CycleEnded, CycleId, CycleParked, CycleStarted, End, Event, How, Key, LimitChanged,
    LimitState, Name, Payload, RunnerWord,
};

/// A time as the factory API's readers give it.
type Time = DateTime<Utc>;

/// `t` in the events' whole seconds.
fn at(t: Time) -> At {
    At::new(t.timestamp())
}

/// The most (name, key) pairs kept per factory. The oldest by `at` go
/// first: a cycle's events are all raised within a few polls of its end, and
/// the history cursor keeps a line from being read twice.
pub(crate) const SEEN_MAX: usize = 512;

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
    /// Whether history was read once. Kept apart from the cursor: a first
    /// read that finds no line leaves no cursor, and the next read's lines
    /// are news.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    read: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    seen: BTreeSet<Seen>,
    /// The cycles running at the last status, by key.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    running: BTreeSet<Key>,
    /// The last limit industry knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit: Option<Known>,
    /// The factory named no store when it was last asked. Not kept: the store is
    /// asked for before anything is raised, also after a restart.
    #[serde(skip)]
    unnamed: bool,
}

/// An event raised: ordered by its time, so the oldest is dropped first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Seen {
    #[serde(with = "super::rfc3339")]
    at: At,
    name: Name,
    key: Key,
    /// Raised while the factory named no store, so it may be of another one than
    /// the store known then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unnamed: bool,
}

/// The limit as industry last knew it, with what is compared.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    state: KnownLimitState,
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
        presence(self.state) != presence(next.state)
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

/// Whether there is a limit: none, unreadable, or one. An expiry keeps the
/// limit; time passing changes nothing a person wrote.
fn presence(state: KnownLimitState) -> u8 {
    match state {
        KnownLimitState::None => 0,
        KnownLimitState::Unreadable => 1,
        KnownLimitState::Ok | KnownLimitState::Expired => 2,
    }
}

/// When a limit change is keyed: on the time industry set it, or on the
/// poll that observed it.
#[derive(Clone, Copy)]
enum When {
    Set(Time),
    Observed(Time),
}

/// tehas's word of a limit state industry knows.
fn limit_state(s: KnownLimitState) -> LimitState {
    match s {
        KnownLimitState::None => LimitState::None,
        KnownLimitState::Ok => LimitState::Ok,
        KnownLimitState::Expired => LimitState::Expired,
        KnownLimitState::Unreadable => LimitState::Unreadable,
    }
}

/// Where a limit read came from, which says whether it shows the reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitSource {
    /// `tehas limit --json`, with the reason.
    Limit,
    /// The copy in `status --json`, which gives no reason.
    Status,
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

    /// Take the store the factory names, and say whether it is another one.
    /// Another store numbers its cycles again, so the seen set, the cursor and
    /// the running cycles are emptied. What was raised since a store was last
    /// named stays seen: it may be of the store named now, and is raised once.
    /// The first store named is no other: what was kept before is taken to be its
    /// own.
    pub fn store(&mut self, store: &str) -> bool {
        let another = self.store.as_deref().is_some_and(|s| s != store);
        if another {
            self.seen.retain(|s| s.unnamed);
            self.cursor = None;
            self.read = false;
            // The status read that follows replaces these; emptied, they claim no
            // cycle of the other store until then.
            self.running.clear();
        }
        self.store = Some(store.to_owned());
        self.unnamed = false;
        if self.seen.iter().any(|s| s.unnamed) {
            let named = |s| Seen {
                unnamed: false,
                ..s
            };
            self.seen = std::mem::take(&mut self.seen)
                .into_iter()
                .map(named)
                .collect();
        }
        another
    }

    /// The factory was asked for its store and named none. That is not another
    /// one, and what is raised until one is named may be of either.
    pub fn store_unnamed(&mut self) {
        self.unnamed = true;
    }

    /// Whether a status read shows other cycles than the last one: what
    /// [`Witness::running`] would then raise is of the store the factory has
    /// now, so its store is asked for first.
    pub fn moved(&self, running: &[Running]) -> bool {
        let keys = running.iter().filter_map(started).map(|p| p.key());
        keys.collect::<BTreeSet<_>>() != self.running
    }

    /// The cycles first seen running in a status read.
    pub fn running(&mut self, running: &[Running]) -> Started {
        let mut events: Vec<Event> = Vec::new();
        let mut now = BTreeSet::new();
        for r in running {
            let Some(p) = started(r) else {
                continue;
            };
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
        let first = !self.read;
        self.read = true;
        let mut out = Lines::default();
        let mut last = self.cursor.as_deref().and_then(factory_api::cursor_seq);
        for line in &history.cycles {
            let Some(seq) = line.cursor.as_deref().and_then(factory_api::cursor_seq) else {
                if line.kind == CycleKind::Work && !first {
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
            if first || line.kind != CycleKind::Work {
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
        if let Some(next) = history
            .next
            .as_deref()
            .filter(|n| factory_api::cursor_seq(n) > last)
        {
            self.cursor = Some(next.to_owned());
        }
        ordered(&mut out.events);
        out
    }

    /// The limit a read from `from` showed at `seen`. The first limit known
    /// raises nothing; a limit in a state industry does not know is passed
    /// over.
    pub fn limit_read(&mut self, limit: &Limit, from: LimitSource, seen: Time) -> Option<Event> {
        let state = KnownLimitState::try_from(limit.state).ok()?;
        let next = Known {
            state,
            cycles: limit.cycles,
            plan: limit.plan,
            reason: (from == LimitSource::Limit).then(|| limit.reason.clone()),
        };
        self.limit_known(next, limit.until, When::Observed(seen))
    }

    /// The limit industry set at `at` with `tehas limit set`.
    pub fn limit_set(&mut self, set: &LimitSet, at: Time) -> Option<Event> {
        let next = Known {
            state: KnownLimitState::Ok,
            cycles: Some(set.cycles),
            plan: Some(set.plan),
            reason: Some(set.reason.clone()),
        };
        let until = at.checked_add_signed(chrono::Duration::seconds(i64::from(set.for_seconds)));
        self.limit_known(next, until, When::Set(at))
    }

    fn limit_known(&mut self, next: Known, until: Option<Time>, when: When) -> Option<Event> {
        let Some(prev) = self.limit.take() else {
            self.limit = Some(next);
            return None;
        };
        let changed = prev.differs(&next);
        let next = prev.merged(next);
        let event = changed.then(|| {
            let state = limit_state(next.state);
            let mut c = match when {
                When::Set(t) => LimitChanged::written(at(t), state),
                When::Observed(t) => LimitChanged::observed(at(t), state),
            };
            c.cycles = next.cycles;
            c.plan = next.plan;
            c.until = until.filter(|_| presence(next.state) == 2).map(at);
            c.reason = next.reason.clone().flatten();
            c.into()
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
            unnamed: self.unnamed,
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
            Event::FactoryLimitChanged(p) => self.first_time(p),
            _ => false,
        }
    }
}

/// The start of a cycle a status shows running, None when it cannot be keyed.
fn started(r: &Running) -> Option<CycleStarted> {
    started_of(r.issue, r.since, r.cycle.as_deref(), r.how, r.by.as_deref())
}

/// `cycle.started` of the cycle of `issue` that started at `started`, with
/// its id and how and by whom it started as the factory printed them. A
/// start built from `status --json` and one from its history line carry
/// the same fields, so they make the same key, the cycle id. None when the
/// factory printed no cycle id or no `how`: tehas 2.0 prints both. None
/// for a running cycle whose start the factory did not print either: its
/// age is unknown, and a start with no time is no fact (tehas-industry#2838).
pub(crate) fn started_of(
    issue: u64,
    started: Option<Time>,
    cycle: Option<&str>,
    how: Option<factory_api::How>,
    by: Option<&str>,
) -> Option<CycleStarted> {
    let mut s = CycleStarted::new(
        CycleId::read(cycle?)?,
        BlueprintNo::new(issue)?,
        at(started?),
        how_of(how?),
    );
    s.by = by.map(Login::new);
    Some(s)
}

/// The events a work line of history witnesses, in the order within a
/// cycle: started, parked (if it parked), ended. None for a line with no
/// cycle id, start, end, end word or outcome to build them from.
pub fn line_events(line: &Cycle) -> Option<Vec<Event>> {
    let started = line.started?;
    let ended = line.ended?;
    let outcome = line.outcome.clone()?;
    let parked = line.parked.unwrap_or(false);
    let cycle = CycleId::read(line.cycle.as_deref()?)?;
    let blueprint = BlueprintNo::new(line.issue)?;
    // The end word tehas decided, from its closed set; a word that is not
    // in it is no end, as tehas's spec says a reader takes it.
    let end: End = line.end.as_deref().and_then(word)?;
    let change = line.change.and_then(ChangeNo::new);
    let runner = |w: &Option<String>| w.as_deref().and_then(|w| RunnerWord::new(w).ok());
    let mut events: Vec<Event> = vec![
        started_of(
            line.issue,
            Some(started),
            line.cycle.as_deref(),
            line.how,
            line.by.as_deref(),
        )?
        .into(),
    ];
    // A parked line whose end does not stop for a person raises no park.
    if parked && let Some(stop) = end.stop() {
        let mut p = CycleParked::new(cycle, blueprint, at(ended), stop);
        p.step = runner(&line.step);
        p.cap = runner(&line.cap);
        p.park_reason = runner(&line.park_reason);
        p.failure_kind = runner(&line.failure_kind);
        p.failure_cause = runner(&line.failure_cause);
        p.provider = line.provider.unwrap_or(false);
        p.repeat = line.repeat.and_then(std::num::NonZeroU32::new);
        p.change = change;
        events.push(p.into());
    }
    let mut e = CycleEnded::new(cycle, blueprint, at(started), at(ended), end, outcome);
    e.recorded = line.recorded.map(at);
    e.status = line.status.and_then(|s| u8::try_from(s).ok());
    e.parked = parked;
    e.signalled = line.signalled.unwrap_or(false);
    e.change = change;
    events.push(e.into());
    Some(events)
}

/// How a cycle started, as factory-api read it, in the events' words.
fn how_of(h: factory_api::How) -> How {
    use factory_api::How as F;
    match h {
        F::Approved => How::Approved,
        F::Refresh => How::Refresh,
        F::OutageRetry => How::OutageRetry,
        F::Millwright => How::Millwright,
        F::Host => How::Host,
        F::Reply => How::Reply,
        F::Answer => How::Answer,
        F::Hand => How::Hand,
        _ => How::Unknown,
    }
}

/// A word of a closed set as its type reads it, or none.
fn word<'a, T: Deserialize<'a>>(w: &'a str) -> Option<T> {
    let d = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(w);
    T::deserialize(d).ok()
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
    events.sort_by_key(|e| (time_of(e), rank(e)));
}

/// The time an event is keyed on, or none for an unknown one.
fn time_of(e: &Event) -> Option<At> {
    match e {
        Event::CycleStarted(p) => Some(p.at()),
        Event::CycleParked(p) => Some(p.at()),
        Event::QuestionAsked(p) => Some(p.at()),
        Event::CycleEnded(p) => Some(p.at()),
        Event::FactoryLimitChanged(p) => Some(p.at()),
        _ => None,
    }
}
