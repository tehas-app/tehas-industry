//! One turn of the loop (spec, "The loop"): ask every factory for its
//! status, read what each has spent of its token budget, decide each pool,
//! and set the limits that changed or are due.
//!
//! The clock comes in, and what to keep comes back in `Memory`: the caller
//! saves it and sleeps. The gateway's records file is the only thing read
//! here besides the factories themselves, and it is read outside the
//! decision, which stays pure.

use std::collections::BTreeMap;

use control::{Answer, Sent, limit_to_send, observe};
use decision::{Allowance, Seconds, State, Why};
use factory_api::{Api, Status};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use settings::{Budget, Settings};

use crate::backend::{Backend, Output};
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
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AsPool {
    Factory,
    Pool,
}

/// What the loop keeps between turns.
#[derive(Debug, Default)]
pub struct Memory {
    pub saved: Saved,
    /// The last limit each factory took.
    pub sent: BTreeMap<String, Sent>,
    /// The factories that passed `tehas api --json`. The check is made
    /// again for every other factory each turn, and once per factory after
    /// a restart.
    pub managed: BTreeMap<String, bool>,
    /// The last problem logged for each factory, so a factory that stays
    /// down is logged once.
    pub problem: BTreeMap<String, String>,
    /// The last allowance logged for each factory.
    pub allowed: BTreeMap<String, Allowance>,
    /// A token-budget problem already said for a name whose standing problem
    /// is the status read's, so it is said once and not every turn. Said as
    /// its own line: only the status read says a factory is down or answers
    /// again, and it keeps the factory's one standing problem.
    budget_said: BTreeMap<String, String>,
}

impl Memory {
    /// The loop's memory, with a saved state read back from the loop's own
    /// directory. The rest, including what the budgets' read holds back,
    /// starts empty.
    pub fn restored(saved: Saved) -> Memory {
        Memory {
            saved,
            ..Memory::default()
        }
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
}

/// Run one turn at `now`. Returns the lines to log.
pub async fn tick<B: Backend + Sync>(
    backend: &B,
    settings: &Settings,
    memory: &mut Memory,
    now: Seconds,
) -> Vec<String> {
    let mut log = Vec::new();
    let names: Vec<&str> = settings.factories.keys().map(String::as_str).collect();

    // When industry first meets a factory it asks what the factory speaks,
    // and manages none that lacks what it needs.
    let unchecked: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| memory.managed.get(*n) != Some(&true))
        .collect();
    let api = join_all(
        unchecked
            .iter()
            .map(|n| ask(backend, n, &["api", "--json"])),
    )
    .await;
    for (name, answer) in unchecked.iter().zip(api) {
        let checked = answer.and_then(|text| {
            let api = Api::parse(&text).map_err(|e| e.to_string())?;
            api.check_manageable().map_err(|e| e.to_string())
        });
        if let Err(e) = &checked {
            note(&mut log, memory, name, format!("not managed: {e}"));
        }
        memory.managed.insert((*name).to_owned(), checked.is_ok());
    }

    // Only a managed factory's status is read; any other counts as down.
    let managed: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| memory.managed.get(*n) == Some(&true))
        .collect();
    let answers = join_all(managed.iter().map(|n| read_status(backend, n))).await;
    let mut statuses: BTreeMap<&str, Status> = BTreeMap::new();
    for (name, answer) in managed.iter().zip(answers) {
        match answer {
            Ok(s) => {
                if s.stale {
                    note(&mut log, memory, name, "stale".to_owned());
                } else if s.limit.lasts() {
                    note(
                        &mut log,
                        memory,
                        name,
                        "held until cleared, by a drain or a person; no limit sent".to_owned(),
                    );
                } else {
                    clear(&mut log, memory, name);
                }
                statuses.insert(name, s);
            }
            Err(e) => note(&mut log, memory, name, format!("no status: {e}")),
        }
    }

    // What each factory has spent of its budget, and what its pool has.
    // Read outside the decision, which stays pure (AGENTS.md rule 4): the
    // totals come from the gateway's records file, whose path is
    // `[gateway] records` in the settings. A budget set and totals that
    // cannot be read count as spent: industry starts nothing it cannot pay
    // for (AGENTS.md rule 2), and the factory keeps what runs.
    let spent = spent_totals(settings, now, &mut log, memory);

    // Decide each pool.
    let mut allowances: BTreeMap<String, Allowance> = BTreeMap::new();
    for (pool_name, pool) in &settings.pools {
        // Which of the two budgets held a factory is said apart from the
        // allowance: the pool's own budget can hold a factory that is under
        // its own, and `token budget spent` alone would not tell an operator
        // which of the two to look at. A name with no budget of its own is
        // held by its pool's alone.
        let holds = |name: &str| {
            let none = settings::Budget::default();
            let own = settings.factories.get(name).map_or(&none, |f| &f.budget);
            at_budget(pool_name, AsPool::Pool, &pool.budget, &spent)
                && !at_budget(name, AsPool::Factory, own, &spent)
        };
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
                let budget_spent = [
                    (&f.name, AsPool::Factory, &f.budget),
                    (pool_name, AsPool::Pool, &pool.budget),
                ]
                .iter()
                .any(|(name, kind, budget)| at_budget(name, *kind, budget, &spent));
                let factory = observe(&f.name, f.priority, answer, known, budget_spent);
                if holds(&f.name) {
                    note(
                        &mut log,
                        memory,
                        &factory.name,
                        format!("{pool_name}'s token budget spent: no new cycle"),
                    );
                }
                factory
            })
            .collect();
        for f in &factories {
            memory.saved.running.insert(f.name.clone(), f.running);
        }
        let previous = memory
            .saved
            .pools
            .get(pool_name)
            .cloned()
            .unwrap_or_default();
        let decision = decision::decide(&pool.decision(), &factories, &previous, now);
        memory.saved.pools.insert(pool_name.clone(), decision.state);
        allowances.extend(decision.allowances);
    }

    // Forget what belongs to factories and pools that are gone.
    let known = |n: &String| settings.factories.contains_key(n);
    memory.saved.running.retain(|n, _| known(n));
    memory
        .saved
        .pools
        .retain(|p, _| settings.pools.contains_key(p));
    memory.managed.retain(|n, _| known(n));
    memory.sent.retain(|n, _| known(n));
    memory.problem.retain(|n, _| known(n));
    memory.allowed.retain(|n, _| known(n));

    for (name, a) in &allowances {
        if memory.allowed.get(name) != Some(a) {
            log.push(format!("{name}: {}", allowance_text(a)));
            memory.allowed.insert(name.clone(), *a);
        }
    }

    // Set the limits that changed or are due. A factory that is not managed
    // gets none: it did not say it takes one. Nor does one whose status was
    // not read this turn, as it may hold a drain that a limit would undo;
    // its last limit expires and it starts nothing. Nor one that holds a
    // limit until cleared.
    let due: Vec<(&String, factory_api::LimitSet)> = allowances
        .iter()
        .filter(|(n, _)| memory.managed.get(*n) == Some(&true))
        .filter(|(n, _)| statuses.get(n.as_str()).is_some_and(|s| !s.limit.lasts()))
        .filter_map(|(n, a)| Some((n, limit_to_send(a, memory.sent.get(n).copied(), now)?)))
        .collect();
    let results = join_all(due.iter().map(|(name, limit)| async move {
        match limit.args() {
            Some(args) => backend.run(name, &args).await.map_err(|e| e.to_string()),
            None => Err("tehas would refuse this limit".to_owned()),
        }
    }))
    .await;
    for ((name, limit), result) in due.iter().zip(results) {
        match result {
            Ok(out) if out.ok() => {
                memory.sent.insert(
                    (*name).clone(),
                    Sent {
                        cycles: limit.cycles,
                        plan: limit.plan,
                        at: now,
                    },
                );
            }
            // Not recorded as sent, so it is tried again next turn. Until
            // then the factory keeps its last limit, which expires.
            Ok(out) => {
                memory.sent.remove(*name);
                log.push(format!("{name}: limit not set: {}", out.failure()));
            }
            Err(e) => {
                memory.sent.remove(*name);
                log.push(format!("{name}: limit not set: {e}"));
            }
        }
    }
    log
}

/// Run `tehas <args>` and return its standard output when it exits 0.
async fn ask<B: Backend>(backend: &B, name: &str, args: &[&str]) -> Result<String, String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let out: Output = backend.run(name, &args).await.map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(out.failure());
    }
    String::from_utf8(out.stdout).map_err(|_| "not UTF-8".to_owned())
}

async fn read_status<B: Backend>(backend: &B, name: &str) -> Result<Status, String> {
    let args = ["status", "--json"].map(str::to_owned);
    backend
        .run(name, &args)
        .await
        .map_err(|e| e.to_string())?
        .status()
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

/// Why a factory got its allowance, in a few words.
pub fn why_text(why: Why) -> &'static str {
    match why {
        Why::Down => "down",
        Why::Paused => "paused",
        Why::NothingWaiting => "nothing waiting",
        Why::AtOwnLimit => "at its own limits",
        Why::AllHands => "another factory is all-hands",
        Why::Given => "given",
        Why::WaitingLimit => "given after the waiting limit",
        Why::Priority => "held for priority",
        Why::PoolFull => "the pool is full",
        Why::BudgetSpent => "token budget spent",
    }
}

/// An allowance in a few words, for the log.
pub fn allowance_text(a: &Allowance) -> String {
    format!(
        "{} cycles, plan {}, {}",
        a.cycles,
        if a.plan { "on" } else { "off" },
        why_text(a.why)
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

/// What each name has spent, under the kind it was read as: a factory's
/// records and a pool's are two totals of one name, and a mesh can hold a
/// factory and a pool of the same name (`usage::spent_from`).
type SpentMap = BTreeMap<(String, AsPool), Spent>;

/// What each factory and each pool with a budget has spent, read from the
/// gateway's records file for the span its budget names. Each (name, kind)
/// is read once a turn; its problem is said once while it lasts, and never
/// over the status read's own problem of a factory.
///
/// The kind is part of the key because the two name spaces are kept apart
/// nowhere else: `settings::is_name` checks a factory's directory and a
/// pool's name with one grammar and nothing compares the two, so a mesh can
/// hold factory `x` and `[pool.x]` at once. A single read under one name
/// would answer for both budgets, which is one budget read as the other and
/// switching itself off.
///
/// With no budget anywhere nothing is read: a mesh that spends no budget
/// needs no totals, and a loop keeps deciding when it has no gateway.
fn spent_totals(
    settings: &Settings,
    now: Seconds,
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
        return failed(
            &wanted,
            "the clock is out of range: no day or month to total",
            log,
            memory,
        );
    }

    let records = match usage::records_path(
        settings.gateway.as_ref().and_then(|g| g.records.as_deref()),
        None,
    ) {
        Ok(path) => path,
        Err(e) => return failed(&wanted, &e, log, memory),
    };

    // At most two reads per name (one per kind), each streaming the file
    // once: a mesh with no shared names reads it once per budgeted name.
    let mut out: SpentMap = BTreeMap::new();
    for (key, span) in &wanted {
        let (name, kind) = key;
        let at = match span {
            Span::Day => &day,
            Span::Month => &month,
        };
        let read = usage::spent(&records, name, at, *kind == AsPool::Pool)
            .map(|tokens| Spent {
                tokens: Some(tokens),
                problem: None,
            })
            .map_err(|e| Spent {
                tokens: None,
                problem: Some(e),
            });
        out.insert(key.clone(), read.unwrap_or_else(|failed| failed));
    }
    // The log of the budgets' own problems, once the whole turn's read is
    // known: a name is spoken for by the status read or by these totals,
    // never by both.
    for key in out.keys() {
        budget_said(log, memory, &out, key);
    }
    out
}

/// The span a budget is read over: the day or the month of the loop's clock.
#[derive(Clone, Copy)]
enum Span {
    Day,
    Month,
}

/// Every budget, at its budget, with what was said about the totals: a
/// budget set and a total that cannot be read (no records path, a file that
/// does not read, a clock that names no span) is spent rather than zero
/// (AGENTS.md rule 2). Each (name, kind) is said once while it lasts.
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
