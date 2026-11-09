//! The merged-cycle finder (spec, "The trigger"). Per factory, each pass
//! reads the pull requests merged since the factory's cursor, keeps the
//! factory's cycles as `found`, and then asks the factory which cycle opened
//! each. GitHub and the factory API are traits, so the tests use fakes; the
//! program gives the workshop's App and the factory's MCP server.
//!
//! A read is recorded with its cursor in one transaction, so a pull request
//! is found once and a restart asks for what merged while it was down. A
//! factory that does not answer leaves its cycles `found`, with since when,
//! and the other factories go on.

use std::future::Future;

use crate::decide::{self, Keep, Match, Pull, Run};
use crate::store::Store;

/// GitHub, read only.
pub trait Github {
    /// The pull requests of `repo` merged at or after `since`.
    fn merged_since(
        &self,
        repo: &str,
        since: i64,
    ) -> impl Future<Output = Result<Vec<Pull>, String>>;
}

/// One factory's API.
pub trait FactoryApi {
    /// The factory's work runs of `issue`, as many as it keeps.
    fn work_runs(&self, issue: u64) -> impl Future<Output = Result<Vec<Run>, String>>;
}

/// What the finder needs of one factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    /// `TEHAS_REPO`, `owner/name`.
    pub repo: String,
    /// The account its cycles open pull requests as, when the settings know
    /// it (`TEHAS_BOT_LOGIN`).
    pub login: Option<String>,
}

/// What one pass did for one factory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Merged pull requests the read gave.
    pub merged: usize,
    /// Of those, cycles new to the store.
    pub found: usize,
    pub queued: usize,
    pub unscored: usize,
    /// Cycles still waiting on the factory.
    pub waiting: usize,
}

/// Reads what merged into the factory's repository since its cursor and
/// records the factory's cycles as found. The first read starts now.
pub async fn read_merged(
    store: &mut Store,
    github: &impl Github,
    target: &Target,
    now: i64,
) -> Result<Report, String> {
    let since = store
        .cursor(&target.name)?
        .unwrap_or_else(|| decide::first_since(now));
    let merged = github.merged_since(&target.repo, since).await?;
    // A list that gives something merged before `since` is not trusted for
    // the cursor; the store keeps each pull request once either way.
    let merged: Vec<Pull> = merged
        .into_iter()
        .filter(|p| p.merged_at >= since)
        .collect();
    let kept: Vec<(Pull, u64)> = merged
        .iter()
        .filter_map(|p| match decide::keep(p, target.login.as_deref()) {
            Keep::Cycle { issue } => Some((p.clone(), issue)),
            Keep::Skip(_) => None,
        })
        .collect();
    let cursor = decide::cursor_after(since, &merged);
    let found = store.record_read(&target.name, &kept, cursor, now)?;
    Ok(Report {
        merged: merged.len(),
        found,
        ..Report::default()
    })
}

/// Asks the factory which cycle opened each of its found pull requests.
/// One past [`decide::TOO_OLD`] is recorded too old without asking. When the
/// factory does not answer, the rest wait and the error says why.
pub async fn match_found(
    store: &Store,
    api: &impl FactoryApi,
    target: &Target,
    now: i64,
) -> Result<Report, String> {
    let mut report = Report::default();
    let found = store.found(&target.name)?;
    let mut failed: Option<String> = None;
    for f in &found {
        if decide::too_old(f.merged_at, now) {
            store.unscored(&f.factory, f.pr, decide::TOO_OLD_REASON)?;
            report.unscored += 1;
            continue;
        }
        if let Some(why) = &failed {
            store.wait(&f.factory, f.pr, why, now)?;
            report.waiting += 1;
            continue;
        }
        match api.work_runs(f.issue).await {
            Err(e) => {
                let why = format!("the factory did not answer: {e}");
                store.wait(&f.factory, f.pr, &why, now)?;
                report.waiting += 1;
                failed = Some(why);
            }
            Ok(runs) => {
                // The filter asked for the issue; a run of another is not
                // taken on the server's word.
                let runs: Vec<Run> = runs
                    .into_iter()
                    .filter(|r| r.issue.is_none_or(|i| i == f.issue))
                    .collect();
                match decide::match_cycle(&f.url, &runs) {
                    Match::Cycle(id) => {
                        store.queue(&f.factory, f.pr, &id)?;
                        report.queued += 1;
                    }
                    Match::Wait(why) => {
                        store.wait(&f.factory, f.pr, why, now)?;
                        report.waiting += 1;
                    }
                    Match::Unscored(why) => {
                        store.unscored(&f.factory, f.pr, why)?;
                        report.unscored += 1;
                    }
                }
            }
        }
    }
    match failed {
        Some(why) => Err(format!("{}: {why}", target.name)),
        None => Ok(report),
    }
}

/// Records queued cycles past [`decide::TOO_OLD`] as too old, with the
/// queue's own decision. Gives how many.
pub fn expire(store: &Store, now: i64, spent: u64, limit: u64) -> Result<usize, String> {
    let pick = decide::pick(&store.queued()?, now, spent, limit);
    for (factory, pr) in &pick.too_old {
        store.unscored(factory, *pr, decide::TOO_OLD_REASON)?;
    }
    Ok(pick.too_old.len())
}

/// One pass for one factory: the read, then the match. A read that fails
/// still matches what earlier reads found.
pub async fn pass(
    store: &mut Store,
    github: &impl Github,
    api: &impl FactoryApi,
    target: &Target,
    now: i64,
) -> Result<Report, String> {
    let read = read_merged(store, github, target, now)
        .await
        .map_err(|e| format!("{}: GitHub: {e}", target.name));
    let matched = match_found(store, api, target, now).await?;
    let read = read?;
    Ok(Report {
        merged: read.merged,
        found: read.found,
        ..matched
    })
}
