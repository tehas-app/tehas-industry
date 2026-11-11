//! The scoring pass (spec, "Two models"): the queued cycles, oldest merge
//! first, each read through the factory API and GitHub, scored against the
//! rubrics that apply to its factory, under the day's token limit.
//!
//! The rubrics are the shipped ones, built into the binary, so the rubric
//! commit kept with each score is the release's and a malformed file fails
//! the gate, not a host. The factory API and GitHub are traits, so the tests
//! use fakes.
//!
//! A factory or GitHub that does not answer leaves that factory's cycles
//! queued for the next pass, and the other factories go on. A model that
//! does not answer ends the pass with the cycle still queued: the gateway is
//! the same for every factory.

use std::collections::BTreeSet;
use std::future::Future;

use model_client::Prompt;
use rubrics::{Rubric, RubricSet};
use serde_json::Value;

use crate::decide;
use crate::finder::Target;
use crate::record::{self, Cycle, Pr};
use crate::score::{self, Keep};
use crate::store::Store;

/// The industry release this binary belongs to.
pub const RELEASE: &str = env!("INDUSTRY_VERSION");

/// The rubric files shipped in `skills/industrial-engineer/rubrics`, by
/// file name. A test keeps this list the same as the folder.
pub const SHIPPED: &[(&str, &str)] = &[
    (
        "efficiency.md",
        include_str!("../../../skills/industrial-engineer/rubrics/efficiency.md"),
    ),
    (
        "redundant-tests.md",
        include_str!("../../../skills/industrial-engineer/rubrics/redundant-tests.md"),
    ),
    (
        "verbosity.md",
        include_str!("../../../skills/industrial-engineer/rubrics/verbosity.md"),
    ),
];

/// The shipped rubrics, checked as a set.
pub fn shipped() -> Result<RubricSet, rubrics::Error> {
    let mut set = Vec::new();
    for (file, text) in SHIPPED {
        let r = rubrics::parse(text).map_err(|e| rubrics::Error {
            file: Some((*file).to_owned()),
            reason: e.reason,
        })?;
        set.push(((*file).to_owned(), r));
    }
    RubricSet::new(set)
}

/// The rubric commit kept with each score: the release's tag, since the
/// rubrics are built into it.
pub fn rubric_commit() -> String {
    format!("v{RELEASE}")
}

/// The most cycles one pass scores, so a pass ends and the finder runs
/// again in between.
pub const PASS_MAX: usize = 50;

/// The reason of a cycle no shipped rubric applies to.
pub const NO_RUBRIC: &str = "no rubric applies to the factory's traits";

/// One factory's API, for what a cycle's record needs.
pub trait CycleApi {
    /// The `session` object of `factory_session` for the session `id`.
    fn session(&self, id: &str) -> impl Future<Output = Result<Value, String>>;
    /// The last `bytes` of the session's log `word`, masked.
    fn log_tail(
        &self,
        id: &str,
        word: &str,
        bytes: usize,
    ) -> impl Future<Output = Result<String, String>>;
}

/// GitHub, read only, for a cycle's pull request.
pub trait PullApi {
    /// Pull request `number` of `repo`, its files and review comments.
    fn pull(&self, repo: &str, number: u64) -> impl Future<Output = Result<Pr, String>>;
}

/// One factory the pass scores.
pub struct Factory<'a, A> {
    pub target: &'a Target,
    /// Its `MW_TRAITS`, which pick its rubrics.
    pub traits: &'a [String],
    pub api: &'a A,
}

/// What one scoring pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Cycles scored, each against every rubric that applies.
    pub scored: usize,
    /// Cycles recorded unscored because no rubric applies.
    pub unscored: usize,
    /// Why queued cycles were not scored: the day's token limit.
    pub held: Option<String>,
    /// A model that did not answer, which ended the pass.
    pub stopped: Option<String>,
    /// Factories, or GitHub for one, that could not be read, with why.
    pub failed: Vec<String>,
}

/// The two models.
pub struct Models<'a, S, C> {
    pub scorer: &'a S,
    pub checker: &'a C,
}

/// Scores queued cycles of `factories`, oldest merge first, until the queue
/// is empty, the day's `limit` of tokens is spent, a model does not answer,
/// or [`PASS_MAX`] cycles are done.
pub async fn pass<A: CycleApi>(
    store: &mut Store,
    github: &impl PullApi,
    factories: &[Factory<'_, A>],
    models: &Models<'_, impl Prompt, impl Prompt>,
    set: &RubricSet,
    limit: u64,
    now: i64,
) -> Result<Report, String> {
    let mut report = Report::default();
    let mut down: BTreeSet<String> = BTreeSet::new();
    let keep_base = rubric_commit();
    for _ in 0..PASS_MAX {
        let spent = store.spent(decide::utc_day(now))?;
        let queue: Vec<decide::Queued> = store
            .queued()?
            .into_iter()
            .filter(|q| !down.contains(&q.factory))
            .filter(|q| factories.iter().any(|f| f.target.name == q.factory))
            .collect();
        let pick = decide::pick(&queue, now, spent, limit);
        let Some((name, pr)) = pick.next else {
            report.held = pick.held.map(str::to_owned);
            break;
        };
        let Some(f) = factories.iter().find(|f| f.target.name == name) else {
            break;
        };
        let rubrics: Vec<&Rubric> = set.select(f.traits).map_err(|e| format!("{name}: {e}"))?;
        if rubrics.is_empty() {
            store.unscored(&name, pr, NO_RUBRIC)?;
            report.unscored += 1;
            continue;
        }
        let cycle = match read(store, github, f, pr).await {
            Ok(c) => c,
            Err(e) => {
                report.failed.push(format!("{name} #{pr}: {e}"));
                down.insert(name);
                continue;
            }
        };
        let keep = Keep {
            rubric_commit: keep_base.clone(),
            context: record::context(&cycle.session, f.traits, RELEASE),
            run_seconds: record::run_seconds(&cycle.session),
            tokens: record::tokens(&cycle.session),
        };
        let rec = record::build(&cycle);
        match score::score_cycle(
            store,
            models.scorer,
            models.checker,
            &name,
            pr,
            &rubrics,
            &rec,
            &keep,
            now,
        )
        .await
        {
            Ok(_) => report.scored += 1,
            Err(e) => {
                report.stopped = Some(e);
                break;
            }
        }
    }
    Ok(report)
}

/// Reads one queued cycle: its session, the end of its console when the
/// session still has one, and its pull request.
async fn read<A: CycleApi>(
    store: &Store,
    github: &impl PullApi,
    f: &Factory<'_, A>,
    pr: u64,
) -> Result<Cycle, String> {
    let c = store
        .cycle(&f.target.name, pr)?
        .ok_or("the cycle is not in the store")?;
    let id = c.session.ok_or("the queued cycle names no session")?;
    let session = f.api.session(&id).await?;
    if !session.is_object() {
        return Err(format!("factory_session {id}: no session in the answer"));
    }
    let log = if record::has_log(&session, record::LOG) {
        Some(f.api.log_tail(&id, record::LOG, record::LOG_BYTES).await?)
    } else {
        None
    };
    let pr = github
        .pull(&f.target.repo, pr)
        .await
        .map_err(|e| format!("GitHub: {e}"))?;
    Ok(Cycle {
        issue: c.issue,
        session,
        log,
        pr,
    })
}
