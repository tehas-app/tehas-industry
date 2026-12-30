//! One turn of the loop (spec, "The loop"): ask every factory for its
//! status, read what each has spent of its token budget, decide each pool,
//! and set the limits that changed or are due.
//!
//! The clock comes in, and what to keep comes back in `Memory`: the caller
//! saves it and sleeps. The factories are the only thing the turn reads
//! itself: the budgets' totals come in as one typed answer of the
//! [`Ledger`] port, whose adapter reads the gateway's records and the files
//! beside them, and the disk guard's hold comes in beside `--state`.
//! Both are read outside the decision, which stays pure. The alerts are
//! decided here too, as pure as the decision (`alerts::observe`); writing
//! them is the caller's.
//!
//! After the limits, the turn decides the refreshes to ask the factories
//! for, from the last read of their pull requests (`control::refresh`).
//! The caller sends them off the turn ([`send_refreshes`]), on a task of
//! their own, and a later turn keeps what they answered. So no ask, however
//! slow, delays this turn or the next one's limits.
//!
//! The turn keeps what it read of each factory and the limits it set
//! (`Memory`'s events state). The caller then raises the events they hold
//! ([`raise_events`]), after the limits, so a slow listener holds none back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use crate::control::refresh::{self as refreshes, Answer as RefreshAnswer, Ask};
use crate::control::{
    Answer, LIMIT_FOR, PERIOD, ReadFrom, Sent, Stands, limit_known, limit_to_send, observe, stands,
    theirs,
};
use decision::{Allowance, DiskHold, Seconds, State, Theirs, Why};
use factory_api::{Limit, RefreshAsk, Status};
use futures_util::FutureExt as _;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use settings::{Budget, Settings};

use factory_api::factory::{Backend, Factory, HistoryFailure, REFRESH_TIMEOUT};
use wire::disk::Hold;
use wire::events::{Dispatcher, Event, Source};
use wire::events::{LimitSource, Witness, ordered};

use crate::alerts;
use crate::reviews;
use crate::usage;

/// What one factory or pool spent, and what was said when it could not be
/// read: `None` is not zero, and a budget set with no total to compare is
/// spent.
struct Spent {
    tokens: Option<u64>,
    /// What the records file said when it did not read, for the log.
    problem: Option<String>,
}

/// Whether the spent read asks for a factory's records or a pool's: the
/// records file keeps a name for each of the two, and nothing keeps a
/// factory's name from being a pool's name too (`usage::spent_from`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum AsPool {
    Factory,
    Pool,
}

/// How often the loop asks a factory it already manages what it runs. The
/// answer is not part of the decision; it is what makes a machine that runs
/// something other than its `factory.toml` tag visible.
pub const API_EVERY: Seconds = 300;

/// The longest one flight of refresh asks waits on the factories'
/// answers. The asks run off the turn, so this bounds only how long new
/// asks wait: while a flight is out, no other is decided. It leaves the
/// first ask its whole `REFRESH_TIMEOUT`. An ask the bound cuts
/// short is no answer, not a failed try, and is made again at the next
/// read.
pub const REFRESH_WITHIN: Duration = Duration::from_secs(REFRESH_TIMEOUT.as_secs() + 5);

/// The longest a turn waits on the limit of a factory whose status is stale
/// or says it is held until cleared. The turn sends no limit before every
/// factory answered, so one that hangs on this read holds the others up for
/// this long and no longer.
pub const LIMIT_WITHIN: Duration = Duration::from_secs(10);

/// What the loop keeps between turns.
#[derive(Debug, Default)]
pub struct Memory {
    pub saved: Saved,
    /// The machine's CPUs, as the loop's caller read them for this turn:
    /// the ceiling of a pool that sets none ([`settings::Pool::decision`]).
    /// 0 when they could not be read, which leaves such a pool 1.
    pub cpus: u32,
    /// The last limit each factory took.
    pub sent: BTreeMap<String, Sent>,
    /// Each limit sent to a factory that may still last, taken or not: one
    /// whose send failed may have arrived. Only its expiry takes it out.
    may_last: BTreeMap<String, Vec<Sent>>,
    /// The time of the loop's first turn. What it sent before a restart is
    /// not known, so for as long as a limit may last after it, no increase
    /// goes beside a factory it cannot read.
    started: Option<Seconds>,
    /// The factories industry manages, from their answer to `tehas api
    /// --json`. Only an answer that lacks a needed feature takes one out: a
    /// turn that could not read a factory says nothing about what it can do,
    /// and must not cost it its limit.
    pub managed: BTreeMap<String, bool>,
    /// The last problem logged for each factory, so a factory that stays
    /// down is logged once.
    pub problem: BTreeMap<String, String>,
    /// The factories stale or held until cleared whose own limit did not
    /// read, so the loop goes by their status's copy: said once until one
    /// reads again. Kept apart from `problem`, which says stale or held.
    limit_unread: BTreeSet<String>,
    /// What each factory may do under a limit with an end time that industry
    /// did not set, as last read, and when that limit ends: a factory that
    /// does not answer is still counted at it until then, and one that goes
    /// by its status's copy still holds it.
    theirs: BTreeMap<String, (Theirs, chrono::DateTime<chrono::Utc>)>,
    /// The last drift logged for each factory, so a factory that stays off
    /// its tag is logged once. Drift keeps its own state: the status phase
    /// clears `problem` every turn, and a drift outlasts a turn.
    pub drift: BTreeMap<String, String>,
    /// The last allowance logged for each factory.
    pub allowed: BTreeMap<String, Allowance>,
    /// A token-budget problem already said for a name whose standing problem
    /// is the status read's, so it is said once and not every turn. Said as
    /// its own line: only the status read says a factory is down or answers
    /// again, and it keeps the factory's one standing problem.
    pub budget_said: BTreeMap<String, String>,
    /// The span (day or month) a name's requests of unread usage were last
    /// said for, so a budget that counts them says so once a span.
    pub budget_unknown: BTreeMap<String, String>,
    /// The factories held by their pool's budget, said once, whether or not
    /// their own budget holds them too. The allowance gives one reason for
    /// both budgets, and this says the pool's is one of them. It is not a problem of the factory: that is the
    /// status read's, which would clear it and say it again every turn.
    pub pool_held: BTreeSet<String>,
    /// The factories reported stuck, said once: room, issues in line and
    /// every slot they could use, and no start for longer than their pool's
    /// `stuck_after`. Kept apart from `problem` for the same reason as
    /// `pool_held`.
    pub stuck: BTreeSet<String>,
    /// What each factory said of itself on the turn the decision last read
    /// it, so the snapshot can show what the decision saw. None for one that
    /// did not answer or answered stale, which is what the decision saw too.
    pub reported: BTreeMap<String, decision::Report>,
    /// What each factory said it runs on this turn's fresh status read, for
    /// the snapshot. None for one that did not answer, answered stale or
    /// runs a tehas that does not say: unknown, never a guess.
    pub versions: BTreeMap<String, factory_api::Versions>,
    /// What each factory last said of its adapter row, from
    /// `tehas plugin --json`, asked beside the api question on the same
    /// cadence (#2506). Absent for a factory never asked, which the
    /// snapshot says as not asked. A factory that refuses the read or
    /// prints no row keeps what it said: the read changes nothing on the
    /// factory and its failure is no fault of the loop.
    pub adapter: BTreeMap<String, wire::AdapterRow>,
    /// Whether the disk guard holds every factory, as this turn read its
    /// finding. None when the loop has no `--state` to find it beside.
    pub disk: Option<Hold>,
    /// The factories whose status answered this turn: they are sent
    /// their alerts (`alerts::write_all`).
    pub answered: BTreeSet<String>,
    /// The last problem sending each factory's alerts, said once.
    pub unwritten: BTreeMap<String, String>,
    /// The last read of each factory's pull requests awaiting review, for
    /// its `wip`. The caller reads them before the turn (`reviews::Reader`).
    pub reviews: BTreeMap<String, crate::reviews::Read>,
    /// The issues each factory ran on the last status that answered: a
    /// read of its pull requests starts its `ran` from them.
    pub running_issues: BTreeMap<String, BTreeSet<u64>>,
    /// Why a factory with a `wip` has no count of pull requests awaiting
    /// review, said once while it lasts.
    pub reviews_said: BTreeMap<String, String>,
    /// The time of the read of each factory's pull requests its refreshes
    /// were last decided from: each read is decided once.
    pub refresh_decided: BTreeMap<String, Seconds>,
    /// The last refresh warning said for each factory, said once while it
    /// lasts.
    pub refresh_said: BTreeMap<String, String>,
    /// Why a managed factory has no read of its pull requests, said once
    /// while it lasts, and that it ended.
    pub refresh_unread: BTreeMap<String, String>,
    /// The refresh asks decided and not yet kept: due to be sent, out on
    /// their own task, or answered. One at a time.
    pub refresh_flight: Option<Flight>,
    /// The start order each factory said it holds on the last status that
    /// answered: the issues it lets start, or None when it holds no order
    /// with `--only` and any ready issue may start. A factory not here was
    /// never read, which reads as None.
    pub orders: BTreeMap<String, Option<BTreeSet<u64>>>,
    /// The refreshes the overlap hold keeps from being asked, decided from
    /// each factory's last read of its pull requests (tehas-industry#824).
    pub refresh_held: BTreeMap<String, Vec<refreshes::Held>>,
    /// What the events are raised from between turns ([`raise_events`]).
    events: EventsState,
}

/// What [`raise_events`] keeps in memory; the witness itself is saved.
#[derive(Debug, Default)]
struct EventsState {
    /// What this turn read of each factory and the limit it set. Emptied at
    /// the start of each turn.
    polled: BTreeMap<String, Polled>,
    /// When each factory's history was last read for its events.
    history_read: BTreeMap<String, Seconds>,
    /// The factories whose history did not read, said once until it reads
    /// again.
    history_unread: BTreeSet<String>,
}

/// What one turn read of a factory, and the limit it set there.
#[derive(Clone, Debug, Default)]
struct Polled {
    /// The cycles a fresh status said run; none when the turn read no fresh
    /// status, as for a stale factory that was still sent a limit.
    running: Option<Vec<factory_api::Running>>,
    /// The limit the turn read, and where from.
    limit: Option<(Limit, LimitSource)>,
    /// The limit the turn set with `tehas limit set`, once the factory took
    /// it.
    set: Option<factory_api::LimitSet>,
}

/// One turn's refresh asks, from the turn that decides them to the turn
/// that keeps their answers.
#[derive(Debug)]
pub struct Flight {
    /// When they were decided: the records take this time.
    at: Seconds,
    stage: Stage,
}

#[derive(Debug)]
enum Stage {
    Due(Vec<(String, Vec<Ask>)>),
    Out(tokio::task::JoinHandle<Vec<Landed>>),
    Back(Result<Vec<Landed>, String>),
}

/// One factory's answers, and the ask the bound cut short, if any.
type Landed = (String, Vec<RefreshAnswer>, Option<Ask>);

impl Memory {
    /// The issues of each factory no refresh may meet: those running on its
    /// last status and those its start order lets start. A read of its pull
    /// requests reads their bodies.
    pub fn busy_issues(&self) -> BTreeMap<String, BTreeSet<u64>> {
        let mut out = self.running_issues.clone();
        for (name, order) in &self.orders {
            out.entry(name.clone())
                .or_default()
                .extend(order.iter().flatten().copied());
        }
        out
    }

    /// What the overlap hold reads of `name`'s line, with the bodies `read`
    /// holds.
    fn line(&self, name: &str, read: &reviews::Read) -> refreshes::Line {
        let running = self.running_issues.get(name);
        let order = self.orders.get(name).cloned().flatten();
        let busy = |issue: u64, ordered: bool| refreshes::Busy {
            issue,
            ordered,
            paths: read.bodies.get(&issue).cloned(),
        };
        let mut busy_issues: Vec<refreshes::Busy> = running
            .into_iter()
            .flatten()
            .map(|&n| busy(n, false))
            .collect();
        busy_issues.extend(
            order
                .iter()
                .flatten()
                .filter(|n| running.is_none_or(|r| !r.contains(n)))
                .map(|&n| busy(n, true)),
        );
        refreshes::Line {
            busy: busy_issues,
            ordered: order.is_some(),
        }
    }

    /// The factories industry manages, whose refreshes it schedules
    /// (tehas-industry#1041).
    pub fn managed_names(&self) -> BTreeSet<String> {
        self.managed
            .iter()
            .filter(|(_, m)| **m)
            .map(|(n, _)| n.clone())
            .collect()
    }
}

/// What survives a restart of the loop.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// Each pool's decision state: the held clocks.
    pub pools: BTreeMap<String, State>,
    /// Each factory's running cycles from its last answer, so a factory
    /// that does not answer after a restart still counts them.
    pub running: BTreeMap<String, u32>,
    /// Each factory's sandboxes running from its last answer, kept as
    /// `running` is, since each takes a cycle's room in the pool (#1848).
    /// Default, so a file an older loop left still loads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sandboxes: BTreeMap<String, u32>,
    /// What each factory last reported it runs, from `tehas api --json`.
    /// A factory that reports no tag is installed from an untagged
    /// checkout, which is not drift, and such a report takes away the one it
    /// replaces. Default, so the saved file an older loop left still loads
    /// after an upgrade and the held clocks survive.
    #[serde(default)]
    pub installed: BTreeMap<String, String>,
    /// When each factory was last asked, whether it answered or not.
    #[serde(default)]
    pub asked: BTreeMap<String, Seconds>,
    /// What each factory's alerts are decided from, and the alerts that
    /// hold (tehas-industry#470).
    #[serde(default)]
    pub alerts: BTreeMap<String, alerts::Watch>,
    /// Each factory's refresh asks, by pull request, so a restart does not
    /// ask again at a head it asked for (`control::refresh`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refreshes: BTreeMap<String, refreshes::Records>,
    /// Each factory's `demand.refreshHold` while it says something, and
    /// since when, so `industry status` warns of one that lasts
    /// (tehas-industry#1042).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refresh_holds: BTreeMap<String, RefreshHold>,
    /// What each factory's events are decided from: the history cursor, the
    /// events raised and the last limit known, so a restart neither misses
    /// the lines written meanwhile nor raises an event twice.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub witness: BTreeMap<String, Witness>,
    /// The gaps in the gateway's records the loop has seen waiting to be
    /// reconciled, kept until `gaps.jsonl` shows each one reconciled, so a
    /// gap the file loses still holds the budgets (tehas-industry#2211).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<gateway::records::Gap>,
}

/// A factory's `demand.refreshHold`, and when the loop first read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshHold {
    pub text: String,
    pub since: Seconds,
}

/// The loop's `--state`, with the disk guard's hold the caller read beside
/// it for this turn. The guard's finding is provision's to read
/// (`provision::disk::hold_beside`), so the hold comes in, and so do the
/// upgrades' marks (`provision::lifecycle::upgrade_marked`).
#[derive(Clone, Debug)]
pub struct StateDir<'a> {
    pub path: &'a Path,
    pub disk: Hold,
    /// The factories under an upgrade's mark, or whose mark did not read,
    /// this turn. A factory left out carries no mark.
    pub upgrades: BTreeMap<String, Upgrading>,
}

/// What the caller read of a factory's upgrade mark. Either way the
/// factory gets no limit: an upgrade drains it and runs `tehas update`,
/// which keeps its status stale, and a limit sent then would replace the
/// drain. What it runs still counts at its pool's ceiling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Upgrading {
    /// An upgrade's mark is on the factory's machine.
    Marked,
    /// The mark did not read, in these words: it may be on.
    Unread(String),
}

impl Upgrading {
    /// The line said once while it holds.
    fn line(&self, name: &str) -> String {
        let way = format!(
            "`industry factory upgrade {name}` finishes it, `industry factory undrain {name}` clears it"
        );
        match self {
            Upgrading::Marked => format!("under an upgrade, no limit sent: {way}"),
            Upgrading::Unread(why) => format!(
                "its upgrade mark does not read ({why}), so it may be under an upgrade: no limit sent; {way}"
            ),
        }
    }
}

/// Which hold of the disk guard `d` is, none where it holds nothing.
fn disk_hold(d: &Hold) -> Option<DiskHold> {
    d.holding.then_some(match &d.fs {
        _ if d.stale => DiskHold::Silent,
        Some(_) => DiskHold::Full,
        None => DiskHold::Unread,
    })
}

/// Run one turn at `now`. Returns the lines to log. `state` is the loop's
/// `--state`: with no `[gateway] records` the budgets' records file is the
/// one the gateway's unit writes, found from it as the gate finds it.
/// `ledger` answers what the budgets have spent; the loop's caller gives
/// the real one ([`crate::usage_db::UsageDb`]), asked only when some
/// factory or pool has a budget.
pub async fn tick<B: Backend + Sync>(
    backend: &B,
    settings: &Settings,
    state: Option<StateDir<'_>>,
    ledger: &dyn Ledger,
    memory: &mut Memory,
    now: Seconds,
) -> Vec<String> {
    let began = tokio::time::Instant::now();
    let mut log = Vec::new();
    let names: Vec<&str> = settings.factories.keys().map(String::as_str).collect();
    memory.events.polled.clear();

    // When industry first meets a factory it asks what the factory speaks,
    // and manages none that lacks what it needs. A factory it manages is
    // asked again every API_EVERY, so what it runs can be compared with
    // what its factory.toml says, and every turn while the two differ: an
    // upgrade that worked clears its drift in one turn, not in API_EVERY.
    let due_api: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| {
            memory.managed.get(*n) != Some(&true)
                || off_tag(memory, settings, n)
                || memory
                    .saved
                    .asked
                    .get(*n)
                    .is_none_or(|at| now - at >= API_EVERY)
        })
        .collect();
    // The adapter row each factory runs is asked beside the api question,
    // on the same cadence and in the same step (#2506), so a factory that
    // hangs holds the turn for one run timeout, not one per read. The ask
    // reads nothing and writes nothing on the factory, and a factory that
    // refuses it says so until the tehas release that answers it: not the
    // loop's fault, and no problem to say.
    let (api, adapter) = futures_util::future::join(
        join_all(due_api.iter().map(|n| ask_api(backend, n))),
        join_all(due_api.iter().map(|n| ask_adapter(backend, n))),
    )
    .await;
    for (name, row) in due_api.iter().zip(adapter) {
        memory.adapter.insert((*name).to_owned(), row);
    }
    // A factory this turn could not be read is not answering again yet.
    let mut unreadable = BTreeSet::new();
    for (name, answer) in due_api.iter().zip(api) {
        memory.saved.asked.insert((*name).to_owned(), now);
        match answer {
            Ok(runs) => {
                // The last report is what drift compares with, so a report
                // of no tag replaces the one before it. A stale tag kept
                // forever would claim drift for a factory that answers
                // `api --json` with none, and keep asking it every turn.
                match runs {
                    Runs::Tag(tag) => {
                        memory.saved.installed.insert((*name).to_owned(), tag);
                    }
                    Runs::None => {
                        memory.saved.installed.remove(*name);
                    }
                    Runs::Unusable => {
                        // Kept out of what the loop saves, so it reaches no
                        // journal line, no `status.json` and no page.
                        memory.saved.installed.remove(*name);
                        note(
                            &mut log,
                            memory,
                            name,
                            "reports a tag industry cannot use".to_owned(),
                        );
                    }
                }
                memory.managed.insert((*name).to_owned(), true);
            }
            Err(AskFailed::Lacks(e)) => {
                note(&mut log, memory, name, format!("not managed: {e}"));
                memory.managed.insert((*name).to_owned(), false);
            }
            Err(AskFailed::Unreadable(e)) => {
                note(&mut log, memory, name, format!("no api answer: {e}"));
                unreadable.insert(*name);
                // Nothing the factory said about itself. A factory not known
                // good is not made good by a failure to read it.
                memory.managed.entry((*name).to_owned()).or_insert(false);
            }
        }
    }

    // A machine that runs something other than its factory.toml tag is
    // drift to catch, not a fact to display. Say it once while it lasts.
    for f in settings.factories.values() {
        let drift = match memory.saved.installed.get(&f.name) {
            Some(runs) if runs != &f.tag => Some(format!(
                "{}: last reported running {runs}, factory.toml says {}: industry factory upgrade {}",
                f.name, f.tag, f.name
            )),
            _ => None,
        };
        match drift {
            Some(line) => {
                if memory.drift.get(&f.name) != Some(&line) {
                    log.push(line.clone());
                    memory.drift.insert(f.name.clone(), line);
                }
            }
            None => {
                memory.drift.remove(&f.name);
            }
        }
    }

    // A factory refused for its own files is read as one that did not
    // answer: what it ran still counts, it gets no limit, and the one it
    // holds expires.
    for (name, problems) in &settings.refused {
        if settings.factories.contains_key(name) {
            note(
                &mut log,
                memory,
                name,
                format!("refused, no limit sent: {}", problems.join("; ")),
            );
        }
    }
    // Only a managed factory's status is read; any other counts as down.
    let managed: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| memory.managed.get(*n) == Some(&true) && !settings.refused.contains_key(*n))
        .collect();
    let answers = join_all(managed.iter().map(|n| read_status(backend, n))).await;
    // The factories under an upgrade's mark. They get no limit, whatever
    // their status says, and are not asked for their limit.
    let upgrades: &BTreeMap<String, Upgrading> = &state
        .as_ref()
        .map(|st| st.upgrades.clone())
        .unwrap_or_default();
    // The status is a file the factory's poll publishes, so its copy of the
    // limit is from the last poll. Whether a factory is held is read from the
    // limit itself, as drain and undrain read it, or the loop would overwrite
    // a drain made since the last poll (AGENTS.md rule 2) or go on holding a
    // factory undrained since.
    //
    // A limit that a person sets after this read and before the turn's send
    // is still replaced: `tehas limit set` takes no condition, and neither
    // it nor a later read says what it replaced. The window is
    // the rest of these reads, the decision and, for a factory not reduced,
    // the reductions sent first.
    let limits = join_all(managed.iter().zip(&answers).map(|(n, a)| async move {
        let ask = a
            .as_ref()
            .map_or(LimitAsk::No, |s| limit_ask(s, upgrades.contains_key(*n)));
        match ask {
            LimitAsk::No => OwnLimit::NotAsked,
            LimitAsk::Needed => match read_limit(backend, n).await {
                Ok(l) => OwnLimit::Read(l),
                Err(e) => OwnLimit::Withheld(e),
            },
            LimitAsk::OrCopy => {
                match tokio::time::timeout(LIMIT_WITHIN, read_limit(backend, n)).await {
                    Ok(Ok(l)) => OwnLimit::Read(l),
                    Ok(Err(e)) => OwnLimit::GoByCopy(e),
                    Err(_) => OwnLimit::GoByCopy(format!("no answer in {LIMIT_WITHIN:?}")),
                }
            }
        }
    }))
    .await;
    let mut statuses: BTreeMap<&str, Status> = BTreeMap::new();
    // The factories whose limit the loop leaves alone, and why.
    let mut standing: BTreeMap<&str, Stands> = BTreeMap::new();
    memory.versions.clear();
    for ((name, answer), limit) in managed.iter().zip(answers).zip(limits) {
        match answer {
            Ok(mut s) => {
                if let Some(v) = s.versions.as_ref().filter(|_| !s.stale) {
                    memory
                        .versions
                        .insert((*name).to_owned(), usable_versions(v));
                }
                let mut limit_from = LimitSource::Status;
                // The copy can be older than a limit read since, which holds
                // until its end.
                let known = match &limit {
                    OwnLimit::GoByCopy(_) => memory
                        .theirs
                        .get(*name)
                        .map(|(_, until)| *until)
                        .filter(|until| until.timestamp() > now),
                    _ => None,
                };
                match limit {
                    // tehas gives the status's copy no time of writing, so
                    // the order of the reads says which is newer: the limit
                    // was asked for after the status had answered. The
                    // decision and the send both go by it.
                    OwnLimit::Read(l) => {
                        s.limit = l;
                        limit_from = LimitSource::Limit;
                        if memory.limit_unread.remove(*name) {
                            log.push(format!("{name}: its own limit read again"));
                        }
                    }
                    // A factory whose hold cannot be read may hold a drain:
                    // it counts as down, gets no limit, and its last one
                    // expires.
                    OwnLimit::Withheld(e) => {
                        note(
                            &mut log,
                            memory,
                            name,
                            format!("no limit read: {e}; no limit sent"),
                        );
                        continue;
                    }
                    // Said once while it lasts, whatever the next failure is.
                    OwnLimit::GoByCopy(e) => {
                        if memory.limit_unread.insert((*name).to_owned()) {
                            log.push(format!(
                                "{name}: its own limit not read: {e}; going by its status's copy"
                            ));
                        }
                    }
                    OwnLimit::NotAsked => {}
                }
                let read_from = match limit_from {
                    LimitSource::Limit => ReadFrom::Factory,
                    LimitSource::Status => ReadFrom::Copy,
                };
                let left = match (stands(&s.limit, read_from, now), known) {
                    (None | Some(Stands::Until(_)), Some(until)) => Some(Stands::Until(until)),
                    (left, _) => left,
                };
                if let Some(left) = left {
                    standing.insert(name, left);
                    // The factory no longer holds what was sent last, so its
                    // next limit is due as soon as this one is gone.
                    memory.sent.remove(*name);
                }
                match left {
                    _ if known.is_some() => {}
                    Some(Stands::Until(until)) if !upgrades.contains_key(*name) => {
                        let running = memory.saved.running.get(*name).copied().unwrap_or(0);
                        memory
                            .theirs
                            .insert((*name).to_owned(), (theirs(&s, running), until));
                    }
                    _ => {
                        memory.theirs.remove(*name);
                    }
                }
                if let Some(u) = upgrades.get(*name) {
                    note(&mut log, memory, name, u.line(name));
                } else if let Some(why) = problem(s.stale, left) {
                    note(&mut log, memory, name, why);
                } else if !s.lists_every_cycle() {
                    note(&mut log, memory, name, CYCLES_UNREAD.to_owned());
                } else if !unreadable.contains(name) {
                    clear(&mut log, memory, name);
                }
                // A stale status says nothing new, for the events as for the
                // alerts.
                if !s.stale {
                    memory.events.polled.insert(
                        (*name).to_owned(),
                        Polled {
                            // A cycle not in a list that is not whole may run on.
                            running: s.lists_every_cycle().then(|| s.running.clone()),
                            limit: Some((s.limit.clone(), limit_from)),
                            set: None,
                        },
                    );
                }
                statuses.insert(name, s);
            }
            Err(e) => {
                let line = match upgrades.get(*name) {
                    Some(u) => u.line(name),
                    None => format!("no status: {e}"),
                };
                note(&mut log, memory, name, line);
            }
        }
    }

    // The alerts, from what each factory said this turn. A status that did
    // not read or is stale says nothing new: the alerts that held, hold.
    memory.answered = statuses.keys().map(|n| (*n).to_owned()).collect();
    for (name, s) in &statuses {
        let Some(f) = settings.factories.get(*name) else {
            continue;
        };
        if s.stale {
            continue;
        }
        // A poll that could not read the queue says nothing of the hold.
        if let Some(d) = &s.demand {
            let text = d.refresh_hold.as_deref().filter(|t| !t.trim().is_empty());
            // One line: status shows it in a row of its own.
            match text.map(crate::alerts::message_text) {
                Some(text) => {
                    let since = memory
                        .saved
                        .refresh_holds
                        .get(*name)
                        .filter(|h| h.text == text)
                        .map_or(now, |h| h.since);
                    memory
                        .saved
                        .refresh_holds
                        .insert((*name).to_owned(), RefreshHold { text, since });
                }
                None => {
                    memory.saved.refresh_holds.remove(*name);
                }
            }
        }
        let links = alerts::Links {
            repo: &f.repo,
            domain: f.domain.as_deref(),
        };
        let prev = memory.saved.alerts.remove(*name).unwrap_or_default();
        let next = alerts::observe(
            &prev,
            s,
            standing.get(name).copied(),
            name,
            &f.alerts,
            &links,
            now,
        );
        for change in alerts::changes(&prev.alerts, &next.alerts) {
            log.push(change.line(name));
        }
        memory.saved.alerts.insert((*name).to_owned(), next);
    }

    // What each factory has spent of its budget, and what its pool has.
    // Read outside the decision, which stays pure (AGENTS.md rule 4): the
    // totals come in as one typed answer of the ledger, whose adapter reads
    // the gateway's state directory: `[gateway] records`, or else the one
    // beside the loop's state that the gateway's unit writes, its
    // `usage.db` and the gateway's `live.json`. A budget set and totals that
    // cannot be read count as spent: industry starts nothing it cannot pay
    // for (AGENTS.md rule 2), and the factory keeps what runs.
    let spent = spent_totals(
        settings,
        state.as_ref().map(|s| s.path),
        now,
        ledger,
        &mut log,
        memory,
    );

    // The disk guard's finding, read outside the decision as the totals are.
    // While its hold is on, or cannot be shown off, every factory gets a
    // limit of 0: no new cycle starts, and what runs keeps running.
    let disk = state.map(|st| st.disk);
    let disk_held = disk.as_ref().and_then(disk_hold);
    if let Some(d) = &disk {
        match (memory.disk.as_ref().and_then(disk_hold), disk_held) {
            (None, Some(_)) => log.push(format!(
                "disk: hold on, every factory gets a limit of 0: {}",
                d.why
            )),
            (Some(_), None) => log.push(format!("disk: hold lifted: {}", d.why)),
            // By the reason alone: its words have an age that grows each turn.
            (Some(was), Some(is)) if was != is => {
                log.push(format!("disk: hold goes on for another reason: {}", d.why));
            }
            _ => {}
        }
    }
    memory.disk = disk;

    // Decide each pool.
    let mut allowances: BTreeMap<String, Allowance> = BTreeMap::new();
    for (pool_name, pool) in &settings.pools {
        let pool_spent = at_budget(pool_name, AsPool::Pool, &pool.budget, &spent);
        let factories: Vec<decision::Factory> = settings
            .factories
            .values()
            .filter(|f| &f.pool == pool_name)
            .map(|f| {
                let known = memory.saved.running.get(&f.name).copied().unwrap_or(0);
                let answer = match statuses.get(f.name.as_str()) {
                    Some(s) => Answer::Status(s),
                    None => Answer::None,
                };
                let own = at_budget(&f.name, AsPool::Factory, &f.budget, &spent);
                pool_holds(&mut log, memory, &f.name, pool_name, pool_spent);
                let mut seen = observe(&f.name, f.priority, answer, known, own || pool_spent);
                if statuses
                    .get(f.name.as_str())
                    .is_none_or(|s| s.sessions.is_none())
                {
                    seen.sandboxes = memory.saved.sandboxes.get(&f.name).copied().unwrap_or(0);
                }
                seen.disk_held = disk_held;
                // One read this turn has what it read, one not read what it
                // last showed, while that lasts.
                seen.theirs = memory
                    .theirs
                    .get(&f.name)
                    .filter(|(_, until)| {
                        statuses.contains_key(f.name.as_str()) || until.timestamp() > now
                    })
                    .map(|(t, _)| *t);
                seen.wip = f.wip;
                // The issues running now; the last ones known when the
                // factory did not answer, as `known` is for the count, and beside
                // those listed when it could not read them all.
                let status = statuses.get(f.name.as_str());
                let mut issues: BTreeSet<u64> = status
                    .into_iter()
                    .flat_map(|s| s.running.iter().map(|r| r.issue))
                    .collect();
                if status.is_none_or(|s| !s.lists_every_cycle()) {
                    issues.extend(memory.running_issues.get(&f.name).into_iter().flatten());
                }
                if let Some(r) = memory.reviews.get_mut(&f.name) {
                    r.ran.extend(issues.iter().copied());
                }
                memory.running_issues.insert(f.name.clone(), issues.clone());
                if let Some(s) = statuses.get(f.name.as_str()) {
                    memory.orders.insert(f.name.clone(), only_order(s));
                }
                let read = memory.reviews.get(&f.name);
                seen.waiting_review = reviews::waiting(read, now, &issues);
                let why = (f.wip.is_some() && seen.waiting_review.is_none())
                    .then(|| reviews::unread_why(read, now));
                reviews_say(&mut log, memory, &f.name, why);
                seen
            })
            .collect();
        for f in &factories {
            memory.saved.running.insert(f.name.clone(), f.running);
            if f.sandboxes == 0 {
                memory.saved.sandboxes.remove(&f.name);
            } else {
                memory.saved.sandboxes.insert(f.name.clone(), f.sandboxes);
            }
            match &f.report {
                Some(r) => memory.reported.insert(f.name.clone(), r.clone()),
                None => memory.reported.remove(&f.name),
            };
        }
        let previous = memory
            .saved
            .pools
            .get(pool_name)
            .cloned()
            .unwrap_or_default();
        let decision = decision::decide(&pool.decision(memory.cpus), &factories, &previous, now);
        for f in &factories {
            let stuck_for = decision
                .state
                .factories
                .get(&f.name)
                .map_or(0, |s| s.stuck_for);
            stuck_says(
                &mut log,
                memory,
                &f.name,
                decision.stuck.contains(&f.name).then_some(stuck_for),
            );
        }
        memory.saved.pools.insert(pool_name.clone(), decision.state);
        allowances.extend(decision.allowances);
    }

    // Forget what belongs to factories and pools that are gone.
    let known = |n: &String| settings.factories.contains_key(n);
    memory.saved.running.retain(|n, _| known(n));
    memory.saved.sandboxes.retain(|n, _| known(n));
    memory
        .saved
        .pools
        .retain(|p, _| settings.pools.contains_key(p));
    memory.saved.installed.retain(|n, _| known(n));
    memory.saved.asked.retain(|n, _| known(n));
    memory.saved.alerts.retain(|n, _| known(n));
    memory.unwritten.retain(|n, _| known(n));
    memory.managed.retain(|n, _| known(n));
    memory.adapter.retain(|n, _| known(n));
    memory.sent.retain(|n, _| known(n));
    memory.may_last.retain(|n, _| known(n));
    memory.problem.retain(|n, _| known(n));
    memory.limit_unread.retain(|n| known(n));
    memory.theirs.retain(|n, _| known(n));
    memory.drift.retain(|n, _| known(n));
    memory.allowed.retain(|n, _| known(n));
    memory.pool_held.retain(|n| known(n));
    memory.stuck.retain(|n| known(n));
    memory.reported.retain(|n, _| known(n));
    memory.reviews.retain(|n, _| known(n));
    memory.running_issues.retain(|n, _| known(n));
    memory.reviews_said.retain(|n, _| known(n));
    memory.saved.refreshes.retain(|n, _| known(n));
    memory.saved.refresh_holds.retain(|n, _| known(n));
    memory.refresh_decided.retain(|n, _| known(n));
    memory.refresh_said.retain(|n, _| known(n));
    memory.refresh_unread.retain(|n, _| known(n));
    memory.orders.retain(|n, _| known(n));
    memory.refresh_held.retain(|n, _| known(n));
    memory.saved.witness.retain(|n, _| known(n));
    memory.events.history_read.retain(|n, _| known(n));
    memory.events.history_unread.retain(|n| known(n));

    for (name, a) in &allowances {
        if memory.allowed.get(name) != Some(a) {
            log.push(format!("{name}: {}", allowance_text(a)));
            memory.allowed.insert(name.clone(), *a);
        }
    }

    // Set the limits that changed or are due. A factory that is not managed
    // gets none: it did not say it takes one. Nor does one whose status was
    // not read this turn, as it may hold a drain that a limit would undo;
    // its last limit expires and it starts nothing. Nor one whose limit
    // stands ([`Stands`]), nor one under an upgrade's mark: what it runs
    // still counts, and what a limit industry did not set lets it start is
    // in its allowance.
    let due: Vec<(&String, factory_api::LimitSet)> = allowances
        .iter()
        .filter(|(n, _)| memory.managed.get(*n) == Some(&true))
        .filter(|(n, _)| !upgrades.contains_key(n.as_str()))
        .filter(|(n, _)| statuses.contains_key(n.as_str()) && !standing.contains_key(n.as_str()))
        .filter_map(|(n, a)| Some((n, limit_to_send(a, memory.sent.get(n).copied(), now)?)))
        .collect();
    // A factory reduced keeps its last limit until the reduction is
    // confirmed, so reductions go first and the rest fit what they left.
    let held: BTreeMap<&str, u32> = statuses
        .iter()
        .filter(|(n, _)| !memory.theirs.contains_key(**n))
        .filter_map(|(n, s)| Some((*n, holds(&s.limit, now)?)))
        .collect();
    let (first, mut rest): (Vec<_>, Vec<_>) = due
        .into_iter()
        .partition(|(n, l)| is_reduction(l.cycles, held.get(n.as_str()).copied()));
    let results = set_limits(backend, &first, began).await;
    let (confirmed, unconfirmed): (Vec<_>, Vec<_>) = first
        .iter()
        .zip(&results)
        .partition(|(_, (r, _))| r.is_ok());
    let confirmed: BTreeMap<&str, u32> = confirmed
        .into_iter()
        .map(|((n, l), _)| (n.as_str(), l.cycles))
        .collect();
    let unconfirmed: BTreeSet<&str> = unconfirmed
        .into_iter()
        .map(|((n, _), _)| n.as_str())
        .collect();
    record_limits(&mut log, memory, now, &first, results, &BTreeSet::new());
    // A factory sent nothing in `rest` keeps the limit it has, so the cut
    // cannot land on it. A factory read counts at the limit its status
    // shows; one not read at the limits sent to it that may still last.
    let sending: BTreeSet<&str> = rest.iter().map(|(n, _)| n.as_str()).collect();
    let may_last = |n: &str| {
        memory
            .may_last
            .get(n)
            .and_then(|l| l.iter().filter_map(|s| lasting(*s, now)).max())
    };
    let places: BTreeMap<&str, Place> = settings
        .factories
        .keys()
        .map(|n| {
            let n = n.as_str();
            let (role, holds) = if sending.contains(n) {
                (Role::Sent, held.get(n).copied())
            } else if unconfirmed.contains(n) {
                (Role::Unconfirmed, held.get(n).copied())
            } else if let Some(&cycles) = confirmed.get(n) {
                // One with issues in line may start on its old limit before
                // the new one lands, so its slot waits for the next read.
                let in_line = statuses
                    .get(n)
                    .and_then(|s| s.demand.as_ref())
                    .is_some_and(|d| d.waiting > 0);
                if in_line {
                    (Role::Lowered, held.get(n).copied())
                } else {
                    (Role::Kept, Some(cycles))
                }
            } else if statuses.contains_key(n) {
                (Role::Kept, held.get(n).copied())
            } else {
                (Role::Unread, may_last(n))
            };
            let place = Place {
                wanted: allowances.get(n).map_or(0, |a| a.cycles),
                holds,
                running: memory.saved.running.get(n).copied().unwrap_or(0),
                role,
            };
            (n, place)
        })
        .collect();
    let starting = now - *memory.started.get_or_insert(now) <= Seconds::from(LIMIT_FOR) + PERIOD;
    let cut = fit_limits(
        settings,
        memory.cpus,
        &allowances,
        &places,
        starting,
        &mut rest,
        &mut log,
    );
    let results = set_limits(backend, &rest, began).await;
    record_limits(&mut log, memory, now, &rest, results, &cut);
    log.extend(land_refreshes(settings, memory));
    if memory.refresh_flight.is_none() {
        decide_refreshes(settings, memory, now, &mut log);
    }
    log
}

/// Send each limit, all at once. Each result comes with the whole seconds
/// from `began`, the turn's start, to when its send returned.
async fn set_limits<B: Backend + Sync>(
    backend: &B,
    limits: &[(&String, factory_api::LimitSet)],
    began: tokio::time::Instant,
) -> Vec<(Result<(), String>, Seconds)> {
    join_all(limits.iter().map(|(name, limit)| async move {
        let result = match Factory::new(backend, name.as_str()).limit_set(limit) {
            Some(asked) => match asked.run().await {
                Ok(out) if out.ok() => Ok(()),
                Ok(out) => Err(out.failure()),
                Err(e) => Err(e.to_string()),
            },
            None => Err("tehas would refuse this limit".to_owned()),
        };
        let returned = Seconds::try_from(began.elapsed().as_secs()).unwrap_or(Seconds::MAX);
        (result, returned)
    }))
    .await
}

/// Keep what was set. A limit not set, or `cut` below the allowance, is
/// not kept as sent, so it is sent again next turn. Until then the factory
/// keeps its last limit, which expires.
///
/// A limit lands before its send returns, so it may last from then: that
/// is when it is counted from. It is due again from the turn's `now`, the
/// earlier of the two.
fn record_limits(
    log: &mut Vec<String>,
    memory: &mut Memory,
    now: Seconds,
    limits: &[(&String, factory_api::LimitSet)],
    results: Vec<(Result<(), String>, Seconds)>,
    cut: &BTreeSet<String>,
) {
    for ((name, limit), (result, returned)) in limits.iter().zip(results) {
        let may_last = memory.may_last.entry((*name).clone()).or_default();
        may_last.retain(|s| lasting(*s, now).is_some());
        may_last.push(Sent {
            cycles: limit.cycles,
            plan: limit.plan,
            at: now.saturating_add(returned),
        });
        match result {
            Ok(()) => {
                if cut.contains(*name) {
                    memory.sent.remove(*name);
                } else {
                    memory.sent.insert(
                        (*name).clone(),
                        Sent {
                            cycles: limit.cycles,
                            plan: limit.plan,
                            at: now,
                        },
                    );
                }
                memory.events.polled.entry((*name).clone()).or_default().set = Some(limit.clone());
            }
            Err(e) => {
                memory.sent.remove(*name);
                log.push(format!("{name}: limit not set: {e}"));
            }
        }
    }
}

/// Cut the limits in `rest` to what each pool's ceiling leaves beside the
/// factories sent nothing, and say why. Returns the factories cut. While
/// the loop is `starting`, a pool with a factory not read gets no increase.
fn fit_limits(
    settings: &Settings,
    cpus: u32,
    allowances: &BTreeMap<String, Allowance>,
    places: &BTreeMap<&str, Place>,
    starting: bool,
    rest: &mut [(&String, factory_api::LimitSet)],
    log: &mut Vec<String>,
) -> BTreeSet<String> {
    let mut cut = BTreeSet::new();
    for (pool_name, pool) in &settings.pools {
        // The decision's order: the waiting limit, then priority.
        let mut order: Vec<(&settings::Factory, &Allowance, Place)> = settings
            .factories
            .values()
            .filter(|f| &f.pool == pool_name)
            .filter_map(|f| {
                let a = allowances.get(&f.name)?;
                Some((f, a, *places.get(f.name.as_str())?))
            })
            .collect();
        order.sort_by_key(|(f, a, _)| {
            (
                std::cmp::Reverse(a.why == Why::WaitingLimit),
                std::cmp::Reverse(f.priority),
                f.name.as_str(),
            )
        });
        let in_order: Vec<Place> = order.iter().map(|(_, _, p)| *p).collect();
        let hold = starting && in_order.iter().any(|p| p.role == Role::Unread);
        let fitted = fit(pool.decision(cpus).ceiling, &in_order, hold);
        for ((f, a, _), cycles) in order.iter().zip(fitted) {
            if cycles >= a.cycles {
                continue;
            }
            let Some((_, limit)) = rest.iter_mut().find(|(n, _)| **n == f.name) else {
                continue;
            };
            limit.cycles = cycles;
            limit.reason = Some(Why::PoolFull.reason().to_owned());
            log.push(format!(
                "{}: limit held at {cycles}: {}",
                f.name,
                held_by(&order, hold)
            ));
            cut.insert(f.name.clone());
        }
    }
    cut
}

/// What a cut waits for: the factories sent nothing that keep more than
/// the decision gave them, by why, and on a start `hold` every one not read.
fn held_by(order: &[(&settings::Factory, &Allowance, Place)], hold: bool) -> String {
    let names = |role: Role, all: bool| -> Option<String> {
        let names: Vec<String> = order
            .iter()
            .filter(|(_, _, p)| p.role == role && (all || p.keeps() > p.planned()))
            .map(|(f, _, _)| format!("{}'s", f.name))
            .collect();
        (!names.is_empty()).then(|| names.join(" and "))
    };
    let unread = if hold {
        "status not read since the loop started"
    } else {
        "status not read"
    };
    [
        (Role::Unconfirmed, false, "reduction not confirmed"),
        (Role::Lowered, false, "reduction not yet shown"),
        (Role::Unread, hold, unread),
        (Role::Kept, false, "limit not yet expired"),
    ]
    .into_iter()
    .filter_map(|(role, all, why)| Some(format!("{} {why}", names(role, all)?)))
    .collect::<Vec<_>>()
    .join(" and ")
}

/// One factory of a pool as its limits are fitted under the ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    /// The cycles its allowance gives it.
    wanted: u32,
    /// The cycles of the limit it holds now, while that lasts.
    holds: Option<u32>,
    /// The cycles it runs.
    running: u32,
    role: Role,
}

/// Whether the loop sends a factory a limit in `rest`, and if not, why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// Sent a limit in `rest`, which may be cut.
    Sent,
    /// Sent a reduction this turn that was not confirmed.
    Unconfirmed,
    /// Sent a reduction this turn that was confirmed, with issues in line:
    /// it counts at the limit it held until a read shows the new one.
    Lowered,
    /// Not read this turn: down, refused or not managed. It may hold the
    /// last limit sent to it.
    Unread,
    /// Read and sent nothing more: its reduction was confirmed, its limit
    /// is fresh, or it is not the loop's to replace.
    Kept,
}

impl Place {
    /// The cycles it may run once this turn's limits are set, before a cut.
    /// One sent nothing keeps what it holds and what it runs.
    fn keeps(&self) -> u32 {
        match self.role {
            Role::Sent => self.planned(),
            _ => self.planned().max(self.holds.unwrap_or(0)),
        }
    }

    /// The cycles the decision gave it room for.
    fn planned(&self) -> u32 {
        self.wanted.max(self.running)
    }
}

/// The cycles of `limit` while it lasts at `now`. One held until cleared is
/// left alone, and is not industry's to count. One with an end time that
/// industry did not set is counted in the allowance, not here.
fn holds(limit: &Limit, now: Seconds) -> Option<u32> {
    let lasts = limit.state == factory_api::LimitState::Ok
        && limit.until.is_some_and(|u| u.timestamp() > now);
    lasts.then_some(limit.cycles).flatten()
}

/// The cycles of a limit `sent` while it lasts at `now`.
/// It counts one turn past its `--for`, for a clock a little off; one sent
/// at a time ahead of `now` counts too.
fn lasting(sent: Sent, now: Seconds) -> Option<u32> {
    (now - sent.at <= Seconds::from(LIMIT_FOR) + PERIOD).then_some(sent.cycles)
}

/// Whether a limit of `cycles` gives fewer than the factory holds now.
fn is_reduction(cycles: u32, holds: Option<u32>) -> bool {
    holds.is_some_and(|h| cycles < h)
}

/// The cycles each factory of a pool may be sent, in the decision's order.
///
/// The decision counts free slots from what runs. A factory sent nothing
/// this turn keeps the limit it holds until that expires: one whose
/// reduction was not confirmed, one not read, one whose limit is fresh.
/// What those keep above what the decision gave them is taken back from
/// the limits being sent, the last in the order first, and none below what
/// it holds or runs now. What is still over then, as when the ceiling was
/// lowered while a reduction failed, is cut from them below what they hold,
/// to what they run, so their old limits are not renewed. A factory sent
/// nothing is never cut. Only that excess is cut; a pool over its ceiling by
/// what runs is the decision's to hold. On a start `hold` every limit being
/// sent is cut to its floor.
fn fit(ceiling: u32, places: &[Place], hold: bool) -> Vec<u32> {
    let planned: u64 = places.iter().map(|p| u64::from(p.planned())).sum();
    let keeps: u64 = places.iter().map(|p| u64::from(p.keeps())).sum();
    let mut over = keeps.saturating_sub(planned.max(u64::from(ceiling)));
    let mut out: Vec<u32> = places.iter().map(|p| p.wanted).collect();
    for (p, cycles) in places.iter().zip(out.iter_mut()).rev() {
        if p.role != Role::Sent {
            continue;
        }
        let floor = p.holds.unwrap_or(0).max(p.running).min(p.wanted);
        let cut = if hold {
            p.wanted - floor
        } else {
            u32::try_from(over.min(u64::from(p.wanted - floor))).unwrap_or(0)
        };
        *cycles -= cut;
        over = over.saturating_sub(u64::from(cut));
    }
    for (p, cycles) in places.iter().zip(out.iter_mut()).rev() {
        if over == 0 {
            break;
        }
        if p.role != Role::Sent {
            continue;
        }
        let floor = p.running.min(*cycles);
        let cut = u32::try_from(over.min(u64::from(*cycles - floor))).unwrap_or(0);
        *cycles -= cut;
        over -= u64::from(cut);
    }
    out
}

/// Raise the events this turn's reads hold, through `events`, and say what
/// the log needs: the lines missing from a factory's history and the
/// listeners that failed. The turn keeps its reads in `memory` for this.
///
/// A factory's history is read when a cycle it ran at the last status is
/// gone, so its end is raised in the turn that sees it, and at least every
/// [`API_EVERY`] for a cycle that started and ended between two turns. Its
/// first read only sets where the next one starts: what ended before
/// industry watched is not news.
///
/// The factory's store is asked for before that, and before a start is raised.
/// Another store under the name numbers its cycles again, so it is watched as a
/// new factory is, and the log says so.
pub async fn raise_events<B: Backend + Sync>(
    backend: &B,
    memory: &mut Memory,
    now: Seconds,
    events: &Dispatcher,
) -> Vec<String> {
    let mut log = Vec::new();
    let Some(at) = chrono::DateTime::from_timestamp(now, 0) else {
        return log;
    };
    let polled = std::mem::take(&mut memory.events.polled);
    let stores = named_stores(backend, memory, &polled, now).await;
    // The starts first: a cycle gone since the last status makes its
    // history due now.
    let mut found: BTreeMap<&String, Vec<Event>> = BTreeMap::new();
    let mut due: Vec<(&String, Option<String>)> = Vec::new();
    for (name, p) in &polled {
        let w = memory.saved.witness.entry(name.clone()).or_default();
        let another = match stores.get(name) {
            Some(Some(store)) => w.store(store),
            Some(None) => {
                w.store_unnamed();
                false
            }
            None => false,
        };
        if another {
            log.push(format!(
                "{name}: its state store is another one than before, so its cycles are watched from here on; none that ended in it before this is an event"
            ));
        }
        let started = p
            .running
            .as_deref()
            .map(|r| w.running(r))
            .unwrap_or_default();
        let stale = history_stale(&memory.events, name, now);
        if p.running.is_some() && (started.left || stale || another) {
            due.push((name, w.cursor().map(str::to_owned)));
        }
        found.insert(name, started.events);
    }
    let reads = join_all(due.iter().map(|(name, cursor)| async move {
        Factory::new(backend, name)
            .history_read(cursor.as_deref())
            .await
    }))
    .await;
    let mut histories: BTreeMap<&String, Result<factory_api::History, HistoryFailure>> =
        due.iter().map(|(n, _)| *n).zip(reads).collect();
    for (name, p) in &polled {
        let w = memory.saved.witness.entry(name.clone()).or_default();
        let mut found = found.remove(name).unwrap_or_default();
        match histories.remove(name) {
            Some(Ok(h)) => {
                memory.events.history_read.insert(name.clone(), now);
                if memory.events.history_unread.remove(name) {
                    log.push(format!("{name}: history read again"));
                }
                let lines = w.history(&h);
                for g in &lines.gaps {
                    log.push(format!(
                        "{name}: history lines {} to {} were trimmed before industry read them; no event for them",
                        g.after + 1,
                        g.before - 1
                    ));
                }
                if lines.unkeyed > 0 {
                    log.push(format!(
                        "{name}: {} history lines have no cycle id, start, end, how, end word or outcome; no event for them",
                        lines.unkeyed
                    ));
                }
                found.extend(lines.events);
                ordered(&mut found);
            }
            // Said once while it lasts, whatever the next failure is; asked
            // again after API_EVERY.
            Some(Err(e)) => {
                memory.events.history_read.insert(name.clone(), now);
                if memory.events.history_unread.insert(name.clone()) {
                    log.push(format!("{name}: history not read for its events: {e}"));
                }
            }
            None => {}
        }
        if let Some((limit, from)) = &p.limit {
            found.extend(w.limit_read(limit, *from, at));
        }
        if let Some(set) = &p.set {
            found.extend(w.limit_set(set, at));
        }
        let Ok(source) = Source::new(name) else {
            continue;
        };
        for event in found {
            let Some(env) = wire::events::envelope(event) else {
                continue;
            };
            let env = env.from(source.clone());
            for f in events.raise_envelope(&env).faults {
                log.push(format!(
                    "WARN {name}: listener {} failed on {} {}: {}",
                    f.listener,
                    env.event.name().as_str(),
                    env.key.as_str(),
                    f.why
                ));
            }
        }
    }
    log
}

/// Whether `name`'s history was not read for its events for [`API_EVERY`].
fn history_stale(events: &EventsState, name: &str, now: Seconds) -> bool {
    let read = events.history_read.get(name);
    read.is_none_or(|t| now - t >= API_EVERY)
}

/// The store each factory names now, of those whose status shows other cycles
/// than the last or whose history is due: None for one that does not answer or
/// names none, which is not another store.
async fn named_stores<B: Backend + Sync>(
    backend: &B,
    memory: &Memory,
    polled: &BTreeMap<String, Polled>,
    now: Seconds,
) -> BTreeMap<String, Option<String>> {
    let ask = polled.iter().filter(|(name, p)| {
        let Some(running) = &p.running else {
            return false;
        };
        let moved = match memory.saved.witness.get(*name) {
            Some(w) => w.moved(running),
            None => true,
        };
        moved || history_stale(&memory.events, name, now)
    });
    let answers = ask.map(|(name, _)| async move {
        let api = Factory::new(backend, name).api_read().await.ok();
        let store = api.and_then(|api| api.store_id().map(str::to_owned));
        (name.clone(), store)
    });
    join_all(answers).await.into_iter().collect()
}

/// The issues `status`'s start order lets start, or None when it holds no
/// order with `--only` in force: then any ready issue may start. An order in
/// a state industry does not know is not known to be in force, so it reads
/// as none: any ready issue may start, and a refresh with paths is held.
fn only_order(status: &factory_api::Status) -> Option<BTreeSet<u64>> {
    let o = status.order.as_ref()?;
    (o.state == factory_api::OrderState::Ok && o.only == Some(true))
        .then(|| o.issues.iter().copied().collect())
}

/// Whether the turn asks a factory for its own limit beside its status, and
/// what a read that fails means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LimitAsk {
    /// Under an upgrade's mark, or in a state industry does not know: the
    /// factory gets no limit anyway.
    No,
    /// The status says the factory is free. Unread, it may hold a drain, so
    /// it gets no limit.
    Needed,
    /// The status is stale or says held until cleared. Unread, the loop goes
    /// by the status's copy.
    OrCopy,
}

/// What came of [`LimitAsk`].
enum OwnLimit {
    NotAsked,
    /// The limit the factory obeys.
    Read(Limit),
    /// It did not read, in these words, and the factory gets no limit.
    Withheld(String),
    /// It did not read, in these words, and the status's copy stands.
    GoByCopy(String),
}

/// Whether to ask the factory of `status` for its own limit; `marked` is
/// one under an upgrade's mark.
fn limit_ask(status: &Status, marked: bool) -> LimitAsk {
    if marked {
        LimitAsk::No
    } else if status.stale || status.limit.lasts() {
        LimitAsk::OrCopy
    } else if limit_known(&status.limit) {
        LimitAsk::Needed
    } else {
        LimitAsk::No
    }
}

/// What is said of a factory whose status lists some of its cycles only.
const CYCLES_UNREAD: &str = "it could not read all of its running cycles; the last ones known count too, and it starts none";

/// The problem of a factory that answered: its status is `stale`, its limit
/// is `left` as it is, or both. None when the loop may send it an allowance.
fn problem(stale: bool, left: Option<Stands>) -> Option<String> {
    let left = left.map(|s| match s {
        Stands::Unknown => {
            "its limit is in a state industry does not know; no limit sent".to_owned()
        }
        Stands::Cleared => "held until cleared, by a drain or a person; no limit sent".to_owned(),
        Stands::Until(until) => format!(
            "under a limit industry did not set, until {}; no limit sent",
            wire::stamp(until.timestamp())
        ),
        Stands::Unreadable => "it cannot read its limit file, so it starts nothing; no limit sent: `tehas limit clear` on the factory ends it".to_owned(),
    });
    match (stale, left) {
        (true, Some(left)) => Some(format!("stale; {left}")),
        (true, None) => Some("stale".to_owned()),
        (false, left) => left,
    }
}

/// Decide the refreshes to ask each managed factory for, from its newest
/// read of pull requests, once per read. They wait in
/// [`Memory::refresh_flight`] for [`send_refreshes`].
fn decide_refreshes(settings: &Settings, memory: &mut Memory, now: Seconds, log: &mut Vec<String>) {
    let mut plans: Vec<(String, Vec<Ask>)> = Vec::new();
    for name in settings.factories.keys() {
        if memory.managed.get(name) != Some(&true) {
            continue;
        }
        let Some(read) = memory.reviews.get(name) else {
            continue;
        };
        // A read with no count is no list: past one page, or no answer.
        // Nothing else asks for this factory's refreshes, so say so.
        if reviews::fresh(Some(read), now).is_none() {
            let why = reviews::unread_why(Some(read), now);
            if memory.refresh_unread.get(name) != Some(&why) {
                log.push(format!(
                    "{name}: pull requests not read: {why}; no refresh asked until they are"
                ));
                memory.refresh_unread.insert(name.clone(), why);
            }
            continue;
        }
        if memory.refresh_unread.remove(name).is_some() {
            log.push(format!("{name}: pull requests read again; refreshes asked"));
        }
        if memory
            .refresh_decided
            .get(name)
            .is_some_and(|at| *at >= read.at)
        {
            continue;
        }
        memory.refresh_decided.insert(name.clone(), read.at);
        let records = memory.saved.refreshes.remove(name).unwrap_or_default();
        let line = memory.line(name, read);
        let d = refreshes::decide(&read.pulls, &records, &line, now);
        let before = memory.refresh_held.remove(name).unwrap_or_default();
        for h in d.held.iter().filter(|h| !before.contains(h)) {
            log.push(format!("{name}: {}", h.says()));
        }
        if !d.held.is_empty() {
            memory.refresh_held.insert(name.clone(), d.held);
        }
        if !d.records.is_empty() {
            memory.saved.refreshes.insert(name.clone(), d.records);
        }
        if !d.asks.is_empty() {
            plans.push((name.clone(), d.asks));
        }
    }
    if !plans.is_empty() {
        memory.refresh_flight = Some(Flight {
            at: now,
            stage: Stage::Due(plans),
        });
    }
}

/// Send the refresh asks the last turn decided, on a task of their own, so
/// the loop goes on at once. A factory's asks go one after another and
/// stop at the first broken command or at [`REFRESH_WITHIN`]; factories are
/// asked side by side. A later turn keeps the answers.
pub fn send_refreshes<B: Backend + Clone + Send + Sync + 'static>(
    backend: &B,
    memory: &mut Memory,
) {
    let Some(flight) = &mut memory.refresh_flight else {
        return;
    };
    let Stage::Due(plans) = &mut flight.stage else {
        return;
    };
    let plans = std::mem::take(plans);
    let backend = backend.clone();
    flight.stage = Stage::Out(tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + REFRESH_WITHIN;
        let answers = join_all(
            plans
                .iter()
                .map(|(name, asks)| ask_refreshes(&backend, name, asks, deadline)),
        )
        .await;
        plans
            .into_iter()
            .zip(answers)
            .map(|((name, _), (answers, cut))| (name, answers, cut))
            .collect()
    }));
}

/// Wait for the refresh asks out, if any, to answer: for a loop that runs
/// one turn, so it keeps them before it ends.
pub async fn wait_refreshes(memory: &mut Memory) {
    if let Some(flight) = &mut memory.refresh_flight
        && let Stage::Out(task) = &mut flight.stage
    {
        flight.stage = Stage::Back(task.await.map_err(|e| e.to_string()));
    }
}

/// Keep what the refresh asks answered, once they are back, and the lines
/// to log. Asks still out are left to a later turn.
pub fn land_refreshes(settings: &Settings, memory: &mut Memory) -> Vec<String> {
    let mut log = Vec::new();
    let Some(flight) = &mut memory.refresh_flight else {
        return log;
    };
    if let Stage::Out(task) = &mut flight.stage
        && task.is_finished()
    {
        let back = task.now_or_never().map_or_else(
            || Err("the asks did not end".to_owned()),
            |r| r.map_err(|e| e.to_string()),
        );
        flight.stage = Stage::Back(back);
    }
    let at = flight.at;
    let landed = match &mut flight.stage {
        Stage::Back(back) => std::mem::replace(back, Ok(Vec::new())),
        Stage::Due(_) | Stage::Out(_) => return log,
    };
    memory.refresh_flight = None;
    let landed = match landed {
        Ok(landed) => landed,
        Err(e) => {
            log.push(format!(
                "refresh asks stopped: {e}; asked again at the next read"
            ));
            return log;
        }
    };
    for (name, answers, cut) in landed {
        // A factory taken out of the settings while its asks were out.
        if !settings.factories.contains_key(&name) {
            continue;
        }
        for a in &answers {
            log.push(format!("{name}: {}", refresh_line(a)));
        }
        if let Some(ask) = cut {
            log.push(format!(
                "{name}: refresh ask of #{} at {} had no answer within {REFRESH_WITHIN:?}; asked again at the next read",
                ask.pr,
                refreshes::short(&ask.head_sha)
            ));
        }
        let records = memory.saved.refreshes.remove(&name).unwrap_or_default();
        let (records, warnings) = refreshes::settle(&records, &answers, at);
        if !records.is_empty() {
            memory.saved.refreshes.insert(name.clone(), records);
        }
        match warnings.last() {
            Some(last) => {
                if memory.refresh_said.get(&name) != Some(last) {
                    for w in &warnings {
                        log.push(format!("{name}: {w}"));
                    }
                    memory.refresh_said.insert(name.clone(), last.clone());
                }
            }
            None => {
                memory.refresh_said.remove(&name);
            }
        }
    }
    log
}

/// Why a factory of tehas 2.4 is not asked for a refresh, for a person.
const NO_SPEC: &str = "its issue has no one `pi-spec v1` block, without which the factory refreshes nothing; a person resolves the conflict";

/// Send `asks` to one factory in turn, until one is broken or `deadline`
/// passes. An ask whose issue has no spec block is declined here where the
/// factory needs one, and is not sent. The answers, and the ask the deadline cut short, if any. That
/// one and those not sent have no answer and are decided again at the next
/// read.
async fn ask_refreshes<B: Backend>(
    backend: &B,
    name: &str,
    asks: &[Ask],
    deadline: tokio::time::Instant,
) -> (Vec<RefreshAnswer>, Option<Ask>) {
    let factory = Factory::new(backend, name);
    let mut out = Vec::new();
    // Whether the factory needs the block, asked once and only where it matters.
    let mut lean = None;
    for ask in asks {
        if !ask.spec {
            if lean.is_none() {
                let Ok(api) = tokio::time::timeout_at(deadline, factory.api_read()).await else {
                    return (out, Some(ask.clone()));
                };
                lean = Some(
                    api.map(|a| a.has(factory_api::LEAN))
                        .map_err(|e| e.to_string()),
                );
            }
            // The factory takes such an ask and drops it at its poll, so it
            // is not sent: one that is taken holds every issue whose paths
            // meet the pull request's.
            let kept = match &lean {
                Some(Ok(true)) => Some((RefreshAsk::Declined(NO_SPEC.to_owned()), NO_SPEC)),
                Some(Err(e)) => Some((RefreshAsk::Retry, e.as_str())),
                _ => None,
            };
            if let Some((result, said)) = kept {
                out.push(RefreshAnswer {
                    ask: ask.clone(),
                    result,
                    said: said.to_owned(),
                });
                continue;
            }
        }
        let Ok(answer) = tokio::time::timeout_at(deadline, factory.refresh(ask.pr)).await else {
            return (out, Some(ask.clone()));
        };
        let (result, said) = match answer {
            Err(e) => (RefreshAsk::Retry, e.to_string()),
            Ok(o) => match o.status {
                Some(code) => (RefreshAsk::read(code, &o.stdout, &o.stderr), o.failure()),
                None => (RefreshAsk::Retry, o.failure()),
            },
        };
        let broken = matches!(result, RefreshAsk::Broken(_));
        out.push(RefreshAnswer {
            ask: ask.clone(),
            result,
            said,
        });
        if broken {
            break;
        }
    }
    (out, None)
}

/// One answer to a refresh ask, for the log.
fn refresh_line(a: &RefreshAnswer) -> String {
    let at = refreshes::short(&a.ask.head_sha);
    let pr = a.ask.pr;
    match &a.result {
        RefreshAsk::Written => format!("asked for the refresh of #{pr} at {at}"),
        RefreshAsk::Declined(why) => {
            let why = bounded::quoted(why);
            format!("refresh of #{pr} at {at} declined: {why}")
        }
        RefreshAsk::Retry => format!("refresh ask of #{pr} at {at} failed: {}", a.said),
        RefreshAsk::Broken(_) => format!("refresh ask of #{pr} at {at} broken: {}", a.said),
        _ => format!(
            "refresh ask of #{pr} at {at} answered in a way industry does not know: {}",
            a.said
        ),
    }
}

/// Why `tehas api --json` did not say what the factory speaks. `Lacks` is the
/// factory's own answer about itself, and the only one that leaves it
/// unmanaged: a factory industry cannot read keeps the managed value it had,
/// so a turn that read nothing does not cost it its limit.
enum AskFailed {
    /// The call failed, the exit was non-zero, the output was not UTF-8, or
    /// the JSON did not parse.
    Unreadable(String),
    /// It answered, and the answer lacks a feature managing it needs.
    Lacks(String),
}

/// What `tehas api --json` said the factory runs. A report reaches the
/// journal, `status.json`, `industry status` and the landing page, so it is
/// kept only as far as `usable_tag` allows. It is not checked with
/// `queue::milestone::is_tag`: a factory installed from a checkout reports a commit,
/// and that difference is drift worth seeing.
enum Runs {
    /// A tag, fit to keep and to compare with `factory.toml`.
    Tag(String),
    /// Nothing: an answer with no tag, which is how an install from an
    /// untagged checkout answers. Not drift.
    None,
    /// Something that cannot be a tag: not kept, and said once.
    Unusable,
}

/// The most a factory may report it runs, in characters.
const REPORTED_MAX: usize = 64;

/// `v` with each version that is not fit to keep made unknown: the
/// versions reach `status.json` and `industry status` as a tag does.
fn usable_versions(v: &factory_api::Versions) -> factory_api::Versions {
    let keep = |t: &Option<String>| t.clone().filter(|t| usable_tag(t));
    let mut v = v.clone();
    for t in [
        &mut v.platform.release,
        &mut v.platform.latest,
        &mut v.rukas.version,
        &mut v.rukas.latest,
    ] {
        *t = keep(t);
    }
    v
}

/// Whether `tag` is fit to keep: one word ([`bounded::word`]), no longer than
/// `REPORTED_MAX` characters. Lines and pages name it as it is, so it can hold
/// no sentence and no character that hides.
fn usable_tag(tag: &str) -> bool {
    tag.chars().count() <= REPORTED_MAX && bounded::word(tag) == tag
}

/// Run `tehas api --json` and say what the factory reports it runs.
async fn ask_api<B: Backend>(backend: &B, name: &str) -> Result<Runs, AskFailed> {
    // The reader runs the command, reads the answer and says how it failed,
    // naming `tehas api`; what the factory says it runs is judged here,
    // where a tag is kept or not.
    let api = Factory::new(backend, name)
        .api_read()
        .await
        .map_err(|e| AskFailed::Unreadable(e.to_string()))?;
    // An empty report says nothing, which is the same as no tag.
    let runs = match api.tehas.clone() {
        Some(tag) if usable_tag(&tag) => Runs::Tag(tag),
        Some(_) => Runs::Unusable,
        None => Runs::None,
    };
    api.check_manageable()
        .map_err(|e| AskFailed::Lacks(e.to_string()))?;
    Ok(runs)
}

/// Run `tehas plugin --json` and say what the factory reports of its
/// adapter row (#2506). The reader names the command and the way it
/// failed; a report whose tag is not fit to keep is kept out here, as the
/// api tag is, and every reason is made one short line where the row
/// keeps it (`wire::AdapterRow::unreadable`), so nothing unusable reaches
/// `status.json`, `industry status` or a page.
async fn ask_adapter<B: Backend>(backend: &B, name: &str) -> wire::AdapterRow {
    match Factory::new(backend, name).plugin_read().await {
        Ok(Some(row)) => {
            if !usable_tag(&row.tag) {
                return wire::AdapterRow::unreadable(
                    "tehas plugin: the adapter reports a tag industry cannot use".to_owned(),
                );
            }
            wire::AdapterRow::row(
                row.tag,
                row.commit,
                row.asset_sha256,
                row.component_sha256,
                row.state.into(),
            )
        }
        // The factory answered, and said it has no adapter row.
        Ok(None) => wire::AdapterRow::no_row(),
        // It refused the command, printed no answer this reads, or did
        // not run: the true answer until the tehas release that ships the
        // row, with its reason.
        Err(e) => wire::AdapterRow::unreadable(e.to_string()),
    }
}

/// Whether the factory last reported running something other than the tag
/// its `factory.toml` names. One that reports no tag is installed from an
/// untagged checkout, which is not drift.
fn off_tag(memory: &Memory, settings: &Settings, name: &str) -> bool {
    settings.factories.get(name).is_some_and(|f| {
        memory
            .saved
            .installed
            .get(name)
            .is_some_and(|runs| runs != &f.tag)
    })
}

async fn read_status<B: Backend>(backend: &B, name: &str) -> Result<Status, String> {
    Factory::new(backend, name)
        .status()
        .await
        .map_err(|e| e.to_string())?
        .status()
}

/// The factory's limit as `tehas limit --json` shows it. The reader says
/// how the read failed, naming `tehas limit`.
async fn read_limit<B: Backend>(backend: &B, name: &str) -> Result<Limit, String> {
    Factory::new(backend, name)
        .limit_read()
        .await
        .map(|shown| shown.limit)
        .map_err(|e| e.to_string())
}

/// What a problem of the gateway's records file begins with. The status
/// read's problems of a factory live in `Memory::problem` and are its own;
/// the budgets' read keeps its in `Memory::budget_said`, so neither read
/// clears what the other said.
const TOTALS: &str = "token totals: ";

fn note(log: &mut Vec<String>, memory: &mut Memory, name: &str, problem: String) {
    if memory.problem.get(name) != Some(&problem) {
        log.push(format!("{name}: {problem}"));
        memory.problem.insert(name.to_owned(), problem);
    }
}

fn clear(log: &mut Vec<String>, memory: &mut Memory, name: &str) {
    if memory.problem.remove(name).is_some() {
        log.push(format!("{name}: answers again"));
    }
}

/// Say once that a factory with a `wip` has no count of its pull requests
/// awaiting review, `Some` with why, and when it has one again.
fn reviews_say(log: &mut Vec<String>, memory: &mut Memory, name: &str, why: Option<String>) {
    match why {
        Some(why) => {
            if memory.reviews_said.get(name) != Some(&why) {
                log.push(format!(
                    "{name}: pull requests awaiting review not read: {why}; its wip starts nothing new"
                ));
                memory.reviews_said.insert(name.to_owned(), why);
            }
        }
        None => {
            if memory.reviews_said.remove(name).is_some() {
                log.push(format!("{name}: pull requests awaiting review read again"));
            }
        }
    }
}

/// Say once that a factory is held by its pool's budget, and when it no longer
/// is.
fn pool_holds(log: &mut Vec<String>, memory: &mut Memory, name: &str, pool: &str, holds: bool) {
    if holds && memory.pool_held.insert(name.to_owned()) {
        log.push(format!("{name}: {pool}'s token budget spent: no new cycle"));
    } else if !holds && memory.pool_held.remove(name) {
        log.push(format!("{name}: {pool}'s token budget no longer holds it"));
    }
}

/// Say once that a factory is stuck, `Some` with how long it has started
/// nothing, and when it no longer is. Its tehas does not say what holds each
/// issue in line, so the line names the command that does.
fn stuck_says(log: &mut Vec<String>, memory: &mut Memory, name: &str, stuck_for: Option<Seconds>) {
    match stuck_for {
        Some(secs) if memory.stuck.insert(name.to_owned()) => log.push(format!(
            "{name}: stuck: room and issues in line, and nothing started in {secs} s; \
             tehas dispatch --dry-run on it says what each issue waits on"
        )),
        None if memory.stuck.remove(name) => log.push(format!("{name}: no longer stuck")),
        _ => {}
    }
}

/// The budgets' problem of a name read as `kind`: what the gateway's records
/// file said, if anything. `None` when the totals read.
fn budget_problem(spent: &SpentMap, key: &(String, AsPool)) -> Option<String> {
    spent
        .get(key)
        .and_then(|s| s.problem.clone())
        .map(|e| format!("{TOTALS}{e}"))
}

/// What the budgets' read has to say for a name: said once while it lasts,
/// and cleared when the totals read again. It keeps its own line, in its own
/// part of memory: only the status read says a factory is down or answers
/// again, and the two reads must not clear each other's problem. A name with
/// no factory behind it (a pool) has no status, so the totals speak for it
/// and say when they read again.
///
/// A name that is both a factory's and a pool's is said twice, once under
/// each kind: the two have different budgets and so different totals, and
/// one's read failing says nothing about the other's.
fn budget_said(
    log: &mut Vec<String>,
    memory: &mut Memory,
    spent: &SpentMap,
    key: &(String, AsPool),
) {
    let (name, kind) = key;
    // The line a pool's problem is said on names the pool as such, so the
    // factory of the same name neither keeps nor clears it.
    let line = match kind {
        AsPool::Factory => name.clone(),
        AsPool::Pool => format!("pool {name}"),
    };
    match (budget_problem(spent, key), memory.budget_said.get(&line)) {
        (Some(text), Some(seen)) if text == *seen => {}
        (Some(text), _) => {
            log.push(format!("{line}: {text}"));
            memory.budget_said.insert(line, text);
        }
        (None, Some(_)) => {
            memory.budget_said.remove(&line);
            log.push(format!("{line}: token totals read again"));
        }
        (None, None) => {}
    }
}

/// An allowance in a few words, for the log.
pub fn allowance_text(a: &Allowance) -> String {
    format!(
        "{} cycles, plan {}, {}",
        a.cycles,
        if a.plan { "on" } else { "off" },
        a.why.word()
    )
}

/// Does the budget `budget` hold the budgeted thing `name` of the given
/// `kind`? Nothing at all to spend is no budget, whatever the totals say; a
/// total that did not read is spent.
fn at_budget(name: &str, kind: AsPool, budget: &Budget, spent: &SpentMap) -> bool {
    if budget.is_none() {
        return false;
    }
    match spent.get(&(name.to_owned(), kind)).and_then(|s| s.tokens) {
        None => true,
        Some(tokens) => {
            budget.tokens_per_day.is_some_and(|limit| tokens >= limit)
                || budget.tokens_per_month.is_some_and(|limit| tokens >= limit)
        }
    }
}

/// What the budgets are read from: the gateway's totals this month, as one
/// typed answer. The turn asks it at most once, and only when some factory or
/// pool has a budget. Its adapter, [`crate::usage_db::UsageDb`], does the
/// reading and keeps rusqlite on its side. The turn still finds the records
/// file (`usage::records_path`) and passes it in. It takes what the budgets
/// have spent from [`Totals`] (AGENTS.md rule 4); some tests answer with a fake.
pub trait Ledger: Sync {
    /// What each factory and each pool has spent of its tokens this month,
    /// read from the gateway's records at `records` at `at`. Any doubt
    /// (no records file, a line that did not read, a `usage.db` that is not
    /// one, totals still catching up) is `Unreadable`, said as one line: a
    /// budget with totals that cannot be read counts as spent rather than
    /// zero (AGENTS.md rule 2).
    ///
    /// `seen` is the loop's own copy of the gaps in the records waiting to
    /// be reconciled ([`Saved::gaps`]): the ledger adds the gaps it reads
    /// and lets go of those reconciled.
    fn month(
        &self,
        records: &Path,
        at: chrono::DateTime<chrono::Utc>,
        seen: &mut Vec<gateway::records::Gap>,
    ) -> Totals;
}

/// The ledger's answer as the turn sees it: the month's totals, or the one
/// line of why they could not be read.
#[derive(Clone, Debug)]
pub enum Totals {
    Known(usage::Spending),
    Unreadable(String),
}

/// What each name has spent, under the kind it was read as: a factory's
/// records and a pool's are two totals of one name, and a mesh can hold a
/// factory and a pool of the same name (`usage::spent_from`).
type SpentMap = BTreeMap<(String, AsPool), Spent>;

/// What each factory and each pool with a budget has spent, asked of the
/// [`Ledger`] for the span its budget names. Each (name, kind) is read once
/// a turn; its problem is said once while it lasts, and never over the
/// status read's own problem of a factory.
///
/// The kind is part of the key because the two name spaces are kept apart
/// nowhere else: `settings::is_name` checks a factory's directory and a
/// pool's name with one grammar and nothing compares the two, so a mesh can
/// hold factory `x` and `[pool.x]` at once. A single read under one name
/// would answer for both budgets, which is one budget read as the other and
/// switching itself off.
///
/// With no budget anywhere nothing is read: a mesh that spends no budget
/// needs no totals, and no ledger is asked; a loop keeps deciding when it
/// has no gateway.
fn spent_totals(
    settings: &Settings,
    state: Option<&Path>,
    now: Seconds,
    ledger: &dyn Ledger,
    log: &mut Vec<String>,
    memory: &mut Memory,
) -> SpentMap {
    // One budget per (name, kind): a factory and a pool of one name are two
    // budgets, each read over its own span and its own kind. The day of
    // `now` or the month of it, never both (settings refuses a budget that
    // is both).
    let mut wanted: BTreeMap<(String, AsPool), Span> = BTreeMap::new();
    let mut want = |name: &str, budget: &Budget, as_pool: AsPool| {
        if budget.is_none() {
            return;
        }
        let span = if budget.tokens_per_day.is_some() {
            Span::Day
        } else {
            Span::Month
        };
        wanted.insert((name.to_owned(), as_pool), span);
    };
    for f in settings.factories.values() {
        want(&f.name, &f.budget, AsPool::Factory);
    }
    for (name, pool) in &settings.pools {
        want(name, &pool.budget, AsPool::Pool);
    }
    if wanted.is_empty() {
        memory.budget_said.clear();
        memory.budget_unknown.clear();
        return BTreeMap::new();
    }
    // The span names come from the loop's own clock, and a clock chrono
    // cannot name is no day and no month. Reading anyway would ask for the
    // records of no span at all and report them as a budget not spent,
    // which is the one answer a budget must not get with totals it cannot
    // name (AGENTS.md rule 2): every name with a budget counts as at it.
    let day = usage::day_of(now);
    let month = usage::month_of(now);
    if day.is_empty() || month.is_empty() {
        return spent_map(
            &wanted,
            &Totals::Unreadable("the clock is out of range: no day or month to total".to_owned()),
            &day,
            &month,
            log,
            memory,
        );
    }

    let records = match usage::records_path(
        settings.gateway.as_ref().and_then(|g| g.records.as_deref()),
        state,
    ) {
        Ok(path) => path,
        Err(e) => return spent_map(&wanted, &Totals::Unreadable(e), &day, &month, log, memory),
    };

    let Some(at) = chrono::DateTime::from_timestamp(now, 0) else {
        return spent_map(
            &wanted,
            &Totals::Unreadable("the clock is out of range".to_owned()),
            &day,
            &month,
            log,
            memory,
        );
    };
    spent_map(
        &wanted,
        &ledger.month(&records, at, &mut memory.saved.gaps),
        &day,
        &month,
        log,
        memory,
    )
}

/// The whole turn's budgets, decided from one [`Totals`] and nothing else
/// (AGENTS.md rule 4): every wanted name as spent or not over its own span,
/// its unknown usage said once a span, and its problem said once while it
/// lasts. Pure: the totals come in as the ledger's typed answer, the day
/// and the month as named by the clock that came into the turn, and no
/// file, database or clock is read inside. Totals that cannot be read are
/// spent rather than zero, whatever the reason (AGENTS.md rule 2).
fn spent_map(
    wanted: &BTreeMap<(String, AsPool), Span>,
    totals: &Totals,
    day: &str,
    month: &str,
    log: &mut Vec<String>,
    memory: &mut Memory,
) -> SpentMap {
    let spending = match totals {
        Totals::Unreadable(why) => return failed(wanted, why, log, memory),
        Totals::Known(spending) => spending,
    };
    let mut out: SpentMap = BTreeMap::new();
    for (key, span) in wanted {
        let (name, kind) = key;
        let at = match span {
            Span::Day => day,
            Span::Month => month,
        };
        let as_pool = *kind == AsPool::Pool;
        let unknown = spending.unknown(name, as_pool, at);
        out.insert(
            key.clone(),
            Spent {
                tokens: Some(spending.of(name, as_pool, at)),
                problem: None,
            },
        );
        unknown_said(log, memory, key, at, unknown);
    }
    // The log of the budgets' own problems, once the whole turn's read is
    // known: a name is spoken for by the status read or by these totals,
    // never by both.
    for key in out.keys() {
        budget_said(log, memory, &out, key);
    }
    out
}

/// Say, once a span, that a budget counts requests whose usage the gateway
/// could not read, and at what: a factory held by them is told from one
/// that spent its tokens in counted requests.
fn unknown_said(
    log: &mut Vec<String>,
    memory: &mut Memory,
    key: &(String, AsPool),
    at: &str,
    unknown: u64,
) {
    let (name, kind) = key;
    let line = match kind {
        AsPool::Factory => name.clone(),
        AsPool::Pool => format!("pool {name}"),
    };
    if unknown == 0 || memory.budget_unknown.get(&line).is_some_and(|s| s == at) {
        return;
    }
    log.push(format!(
        "{line}: {unknown} requests in {at} had usage the gateway could not read; \
         the budget counts each as {} tokens",
        usage::UNKNOWN_REQUEST_TOKENS
    ));
    memory.budget_unknown.insert(line, at.to_owned());
}

/// The span a budget is read over: the day or the month of the loop's clock.
#[derive(Clone, Copy)]
enum Span {
    Day,
    Month,
}

/// The unreadable arm of [`spent_map`]: every budget, at its budget, with
/// what was said about the totals. A budget set and a total that cannot be
/// read (no records path, a file that does not read, a clock that names no
/// span, a ledger that says so) is spent rather than zero (AGENTS.md rule
/// 2). Each (name, kind) is said once while it lasts.
fn failed(
    wanted: &BTreeMap<(String, AsPool), Span>,
    why: &str,
    log: &mut Vec<String>,
    memory: &mut Memory,
) -> SpentMap {
    let out: SpentMap = wanted
        .keys()
        .map(|key| {
            (
                key.clone(),
                Spent {
                    tokens: None,
                    problem: Some(why.to_owned()),
                },
            )
        })
        .collect();
    for key in out.keys() {
        budget_said(log, memory, &out, key);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wants(pairs: &[(&str, AsPool, Span)]) -> BTreeMap<(String, AsPool), Span> {
        pairs
            .iter()
            .map(|(name, kind, span)| ((name.to_string(), *kind), *span))
            .collect()
    }

    /// The day and the month the turn of `now` reads its budgets over.
    const DAY: &str = "2026-11-28";
    const MONTH: &str = "2026-11";

    /// Totals that cannot be read are spent, not zero, for every budget
    /// (AGENTS.md rule 2), each said once while it lasts, and every name
    /// says so when its totals read again.
    #[test]
    fn unreadable_totals_put_every_budget_at_its_budget_and_are_said_once() {
        let wanted = wants(&[
            ("a", AsPool::Factory, Span::Day),
            ("main", AsPool::Pool, Span::Month),
        ]);
        let mut log = Vec::new();
        let mut m = Memory::default();
        let why = "the gateway's usage.db is gone";
        let out = spent_map(
            &wanted,
            &Totals::Unreadable(why.to_owned()),
            DAY,
            MONTH,
            &mut log,
            &mut m,
        );
        for key in wanted.keys() {
            let spent = &out[key];
            assert_eq!(spent.tokens, None, "{key:?}: None is not zero");
            assert_eq!(spent.problem.as_deref(), Some(why), "{key:?}");
        }
        assert!(
            log.iter().any(|l| l == &format!("a: {TOTALS}{why}")),
            "{log:?}"
        );
        assert!(
            log.iter()
                .any(|l| l == &format!("pool main: {TOTALS}{why}")),
            "{log:?}"
        );
        // Said once while it lasts: the next turn over the same problem is
        // silent, and still every budget reads as spent.
        let before = log.len();
        let again = spent_map(
            &wanted,
            &Totals::Unreadable(why.to_owned()),
            DAY,
            MONTH,
            &mut log,
            &mut m,
        );
        assert_eq!(log.len(), before, "said once: {log:?}");
        assert_eq!(again[&("a".to_owned(), AsPool::Factory)].tokens, None);
        // When the totals read again, each name says so.
        let read = spent_map(
            &wanted,
            &Totals::Known(usage::Spending::default()),
            DAY,
            MONTH,
            &mut log,
            &mut m,
        );
        assert!(
            log.iter().any(|l| l == "a: token totals read again"),
            "{log:?}"
        );
        assert!(
            log.iter()
                .any(|l| l == "pool main: token totals read again"),
            "{log:?}"
        );
        assert_eq!(read[&("a".to_owned(), AsPool::Factory)].tokens, Some(0));
    }

    /// The decision reads the ledger's answer alone: each name under its
    /// own kind, each budget over its own span, with the requests whose
    /// usage did not read counted and said once a span.
    #[test]
    fn known_totals_are_read_by_kind_and_span_and_unknown_is_said_once() {
        // A mesh can hold factory `main` and `[pool.main]`: one name, two
        // budgets, each read under its own kind and its own span. A row of
        // another month must not answer for the month's budget.
        fn spending() -> usage::Spending {
            let mut s = usage::Spending::default();
            s.add(false, "main", DAY.to_owned(), 900, 0);
            s.add(true, "main", DAY.to_owned(), 10, 2);
            s.add(true, "main", "2026-11-27".to_owned(), 5, 0);
            s.add(true, "main", "2026-10-31".to_owned(), 9_999, 0);
            s
        }
        let wanted = wants(&[
            ("main", AsPool::Factory, Span::Day),
            ("main", AsPool::Pool, Span::Month),
        ]);
        let mut log = Vec::new();
        let mut m = Memory::default();
        let out = spent_map(
            &wanted,
            &Totals::Known(spending()),
            DAY,
            MONTH,
            &mut log,
            &mut m,
        );
        assert_eq!(out[&("main".to_owned(), AsPool::Factory)].tokens, Some(900));
        // The pool's month: the two days of it, and its two requests of
        // unread usage counted as UNKNOWN_REQUEST_TOKENS each. The row of
        // October is no part of it.
        assert_eq!(
            out[&("main".to_owned(), AsPool::Pool)].tokens,
            Some(15 + 2 * usage::UNKNOWN_REQUEST_TOKENS)
        );
        assert_eq!(out[&("main".to_owned(), AsPool::Factory)].problem, None);
        let said = format!(
            "pool main: 2 requests in {MONTH} had usage the gateway could not read; \
             the budget counts each as {} tokens",
            usage::UNKNOWN_REQUEST_TOKENS
        );
        assert!(log.iter().any(|l| l == &said), "{log:?}");
        // Once a span: the next turn over the same totals says it not again.
        let before = log.len();
        spent_map(
            &wanted,
            &Totals::Known(spending()),
            DAY,
            MONTH,
            &mut log,
            &mut m,
        );
        assert_eq!(log.len(), before, "said once a span: {log:?}");
    }
}
