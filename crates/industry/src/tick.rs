//! One turn of the loop (spec, "The loop"): ask every factory for its
//! status, decide each pool, and set the limits that changed or are due.
//!
//! The clock comes in, and what to keep comes back in `Memory`: the caller
//! saves it and sleeps.

use std::collections::{BTreeMap, BTreeSet};

use control::{Answer, Sent, limit_to_send, observe};
use decision::{Allowance, Seconds, State, Why};
use factory_api::{Api, Status};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use settings::Settings;

use crate::backend::{Backend, Output};

/// How often the loop asks a factory it already manages what it runs. The
/// answer is not part of the decision; it is what makes a machine that runs
/// something other than its `factory.toml` tag visible.
pub const API_EVERY: Seconds = 300;

/// What the loop keeps between turns.
#[derive(Debug, Default)]
pub struct Memory {
    pub saved: Saved,
    /// The last limit each factory took.
    pub sent: BTreeMap<String, Sent>,
    /// The factories industry manages, from their answer to `tehas api
    /// --json`. Only an answer that lacks a needed feature takes one out: a
    /// turn that could not read a factory says nothing about what it can do,
    /// and must not cost it its limit.
    pub managed: BTreeMap<String, bool>,
    /// The last problem logged for each factory, so a factory that stays
    /// down is logged once.
    pub problem: BTreeMap<String, String>,
    /// The last drift logged for each factory, so a factory that stays off
    /// its tag is logged once. Drift keeps its own state: the status phase
    /// clears `problem` every turn, and a drift outlasts a turn.
    pub drift: BTreeMap<String, String>,
    /// The last allowance logged for each factory.
    pub allowed: BTreeMap<String, Allowance>,
}

/// What survives a restart of the loop.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// Each pool's decision state: the held clocks.
    pub pools: BTreeMap<String, State>,
    /// Each factory's running cycles from its last answer, so a factory
    /// that does not answer after a restart still counts them.
    pub running: BTreeMap<String, u32>,
    /// What each factory last reported it runs, from `tehas api --json`.
    /// A factory that reports no tag is installed from an untagged
    /// checkout, which is not drift, and such a report takes away the one it
    /// replaces. Default, so a saved file written before this existed still
    /// loads and the held clocks survive.
    #[serde(default)]
    pub installed: BTreeMap<String, String>,
    /// When each factory was last asked, whether it answered or not.
    #[serde(default)]
    pub asked: BTreeMap<String, Seconds>,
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
    let api = join_all(due_api.iter().map(|n| ask_api(backend, n))).await;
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
                } else if !unreadable.contains(name) {
                    clear(&mut log, memory, name);
                }
                statuses.insert(name, s);
            }
            Err(e) => note(&mut log, memory, name, format!("no status: {e}")),
        }
    }

    // Decide each pool.
    let mut allowances: BTreeMap<String, Allowance> = BTreeMap::new();
    for (pool_name, pool) in &settings.pools {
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
                observe(&f.name, f.priority, answer, known)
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
    memory.saved.installed.retain(|n, _| known(n));
    memory.saved.asked.retain(|n, _| known(n));
    memory.managed.retain(|n, _| known(n));
    memory.sent.retain(|n, _| known(n));
    memory.problem.retain(|n, _| known(n));
    memory.drift.retain(|n, _| known(n));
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
/// `settings::is_tag`: a factory installed from a checkout reports a commit,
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

/// Whether `tag` is fit to keep: one line, no longer than `REPORTED_MAX`
/// characters, and with no control character in it. Holding no control
/// character is what makes it one line.
fn usable_tag(tag: &str) -> bool {
    tag.chars().count() <= REPORTED_MAX && !tag.chars().any(char::is_control)
}

/// Run `tehas api --json` and say what the factory reports it runs.
async fn ask_api<B: Backend>(backend: &B, name: &str) -> Result<Runs, AskFailed> {
    let args = ["api", "--json"].map(str::to_owned);
    let out: Output = backend
        .run(name, &args)
        .await
        .map_err(|e| AskFailed::Unreadable(e.to_string()))?;
    if !out.ok() {
        return Err(AskFailed::Unreadable(out.failure()));
    }
    let text =
        String::from_utf8(out.stdout).map_err(|_| AskFailed::Unreadable("not UTF-8".to_owned()))?;
    let api = Api::parse(&text).map_err(|e| AskFailed::Unreadable(e.to_string()))?;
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
    let args = ["status", "--json"].map(str::to_owned);
    backend
        .run(name, &args)
        .await
        .map_err(|e| e.to_string())?
        .status()
}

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
