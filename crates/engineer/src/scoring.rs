//! The scoring pass (spec, "Two models"): the queued cycles, oldest merge
//! first, each read through the factory API and the code host, scored
//! against the rubrics that apply to its factory, under the day's token
//! limit.
//!
//! The rubrics are the shipped ones, built into the binary, so the rubric
//! commit kept with each score is the release's and a malformed file fails
//! the gate, not a host. The factory API is a trait and the code host is
//! read through tehas's ports (`CodeHost::change`, as [`crate::ACTOR`]), so
//! the tests use a fake factory and tehas's fake site.
//!
//! A factory whose session read fails leaves its cycles queued for the next
//! pass, and the other factories go on. A session that fails to read because
//! it is past the factory's 30-day window can never read again: that cycle
//! is recorded unscored and the factory's other cycles go on. A cycle whose pull request cannot be
//! read is left queued and the pass goes on to the next one, so one cycle
//! that never reads does not hold back the newer cycles of its factory. A
//! code host that is spent or does not answer in time leaves the factory's
//! other cycles queued too, said once: asking again in the same pass would
//! meet the same. A pull request past [`record::CHANGE_MAX`] files, reviews
//! or comments is read as its digest and scored on that, so a big one is
//! not cut on every pass. A console that cannot be read is left out of the
//! record. A model that does
//! not answer ends the pass with the cycle still queued: the gateway is the
//! same for every factory.

use std::collections::BTreeSet;
use std::future::Future;
use std::num::NonZeroU32;
use std::sync::Arc;

use factory_api::mcp::SessionDetail;
use model_client::Prompt;
use rubrics::{Rubric, RubricSet};
use tehas_ports::{
    Bound, Change, ChangeFilter, ChangeNo, ChangeStates, Outcome, Site, Unread as Fault,
};

use crate::finder::Target;
use crate::record::{self, Cycle};
use crate::score::{self, Keep};
use crate::store::Store;
use crate::{Said, decide, on_code_host, stops};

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
    RubricSet::from_files(
        SHIPPED
            .iter()
            .map(|(file, text)| ((*file).to_owned(), (*text).to_owned()))
            .collect(),
    )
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
    /// The `session` of `factory_session` for the session `id`.
    fn session(&self, id: &str) -> impl Future<Output = Result<SessionDetail, String>>;
    /// The last `bytes` of the session's log `word`, masked.
    fn log_tail(
        &self,
        id: &str,
        word: &str,
        bytes: usize,
    ) -> impl Future<Output = Result<String, String>>;
}

/// One factory the pass scores.
pub struct Factory<'a, A> {
    pub target: &'a Target,
    /// The site of its project, which its pull requests are read from.
    pub site: &'a Arc<dyn Site>,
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
    /// Factories, or pull requests, that could not be read, with why: one
    /// line for a factory whose code host is spent or does not answer.
    pub failed: Vec<String>,
    /// Cycles scored without their console, which could not be read.
    pub no_log: Vec<String>,
}

/// The two models.
pub struct Models<'a, S, C> {
    pub scorer: &'a S,
    pub checker: &'a C,
}

/// Scores queued cycles of `factories`, oldest merge first, until the queue
/// is empty, the day's `limit` of tokens is spent, a model does not answer,
/// or [`PASS_MAX`] cycles are done. What the code host met goes to `said`.
#[allow(clippy::too_many_arguments)]
pub async fn pass<A: CycleApi>(
    store: &mut Store,
    factories: &[Factory<'_, A>],
    models: &Models<'_, impl Prompt, impl Prompt>,
    set: &RubricSet,
    limit: u64,
    now: i64,
    said: &Said,
) -> Result<Report, String> {
    let mut report = Report::default();
    let mut down: BTreeSet<String> = BTreeSet::new();
    let mut skipped: BTreeSet<(String, u64)> = BTreeSet::new();
    let keep_base = rubric_commit();
    for _ in 0..PASS_MAX {
        let spent = store.spent(decide::utc_day(now))?;
        let queue: Vec<decide::Queued> = store
            .queued()?
            .into_iter()
            .filter(|q| !down.contains(&q.factory))
            .filter(|q| !skipped.contains(&(q.factory.clone(), q.pr)))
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
        let cycle = match read(store, f, pr, now, said).await {
            Ok((c, log_error)) => {
                if let Some(e) = log_error {
                    report.no_log.push(format!("{name} #{pr}: {e}"));
                }
                c
            }
            Err(Unread::Down(e)) => {
                report.failed.push(format!("{name} #{pr}: {e}"));
                down.insert(name);
                continue;
            }
            Err(Unread::Cycle(e)) => {
                report.failed.push(format!("{name} #{pr}: {e}"));
                skipped.insert((name, pr));
                continue;
            }
            Err(Unread::Store(e)) => return Err(e),
            Err(Unread::Never(e)) => {
                store.unscored(&name, pr, &e)?;
                report.unscored += 1;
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

/// Why a queued cycle was not read.
enum Unread {
    /// The factory did not give the session: its other cycles wait too.
    Down(String),
    /// This cycle could not be read: the next pass tries it again.
    Cycle(String),
    /// This cycle can never be read: recorded unscored with the reason.
    Never(String),
    /// The store failed, which ends the pass.
    Store(String),
}

/// Reads one queued cycle: its session, the end of its console when the
/// session still has one, and its pull request. A console that cannot be
/// read is left out, with why.
async fn read<A: CycleApi>(
    store: &Store,
    f: &Factory<'_, A>,
    pr: u64,
    now: i64,
    said: &Said,
) -> Result<(Cycle, Option<String>), Unread> {
    let c = store
        .cycle(&f.target.name, pr)
        .map_err(Unread::Store)?
        .ok_or(Unread::Never("the cycle is not in the store".to_owned()))?;
    let id = c.session.ok_or(Unread::Never(
        "the queued cycle names no session".to_owned(),
    ))?;
    let session = match f.api.session(&id).await {
        Ok(s) => s,
        // A session past its window is a tool error, which reads here like
        // a factory that does not answer. Only this cycle is gone: the
        // factory's newer cycles still read.
        Err(e) if record::aged_out(&id, now) => {
            return Err(Unread::Never(format!(
                "the session {id} is past the factory's {}-day window: {e}",
                record::WINDOW / 86400
            )));
        }
        Err(e) => return Err(Unread::Down(e)),
    };
    let (log, log_error) = if session.has_log(record::LOG) {
        match f.api.log_tail(&id, record::LOG, record::LOG_BYTES).await {
            Ok(t) => (Some(t), None),
            Err(e) => (None, Some(e)),
        }
    } else {
        (None, None)
    };
    let no = ChangeNo::new(pr).ok_or(Unread::Never("pull request 0 names none".to_owned()))?;
    let (change, cut) = on_code_host(f.site, said, move |c| change(c, no))
        .await
        .map_err(|e| {
            let why = format!("the code host: {}", e.line());
            if stops(&e) {
                Unread::Down(why)
            } else {
                Unread::Cycle(why)
            }
        })?;
    Ok((
        Cycle {
            issue: c.issue,
            session,
            log,
            change,
            cut,
        },
        log_error,
    ))
}

/// Pull request `no` read whole up to [`record::CHANGE_MAX`], and false;
/// past it, its digest with its body, and true.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn change(code: &mut dyn tehas_ports::CodeHost, no: ChangeNo) -> tehas_ports::Got<(Change, bool)> {
    match code.change(no, Bound::from(record::CHANGE_MAX)) {
        Err(Outcome::Unread(Fault::Cut)) => {}
        read => return read.map(|c| (c, false)),
    }
    let mut one = ChangeFilter::default();
    one.states = ChangeStates::All;
    one.numbers = vec![no];
    one.bodies = true;
    let digest = code
        .changes(&one, Bound::from(NonZeroU32::MIN))?
        .into_items()
        .into_iter()
        .find(|d| d.no == no)
        .ok_or(Outcome::NotFound)?;
    let body = digest.body.clone().unwrap_or_default();
    let mut change = Change::new(digest);
    change.body = body;
    Ok((change, true))
}
