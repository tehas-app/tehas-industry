//! The merged-cycle finder (spec, "The trigger"). Per factory, each pass
//! reads the changes merged since the factory's cursor, keeps the factory's
//! cycles as `found`, and then asks the factory which cycle opened each.
//! The code host is read through tehas's ports, over the site the program
//! gives (`CodeHost::changes`, as [`crate::ACTOR`]); the factory API is a
//! trait. The tests use tehas's fake site and a fake factory.
//!
//! A read is recorded with its cursor in one transaction, so a pull request
//! is found once and a restart asks for what merged while it was down. A
//! factory that does not answer leaves its cycles `found`, with since when,
//! and the other factories go on.
//!
//! More than [`MERGED_MAX`] changes merged since the cursor is `Unread(Cut)`:
//! no part of such a list is read, so the cursor moves to now and those
//! changes are not scored, as a factory's first read leaves what merged
//! before it. Asking for the same list again would be cut on every pass.
//! A site may cut a list it cannot read to its end for its own reasons, as
//! the interim does past its pages of closed pull requests; that is read
//! the same way.

use std::future::Future;
use std::num::NonZeroU32;
use std::sync::Arc;

use tehas_ports::{At, Bound, ChangeDigest, ChangeFilter, ChangeStates, Outcome, Site, Unread};

use crate::decide::{self, Keep, Match, Run};
use crate::store::{Merged, Store};
use crate::{Said, on_code_host};

/// The most changes one read of what merged since the cursor takes: ten
/// pages of GitHub's hundred. A factory merges far fewer between passes;
/// more is cut.
pub const MERGED_MAX: NonZeroU32 = NonZeroU32::new(1000).unwrap();

/// One factory's API.
pub trait FactoryApi {
    /// The factory's work runs of `issue`, as many as it keeps.
    fn work_runs(&self, issue: u64) -> impl Future<Output = Result<Vec<Run>, String>>;
}

/// What the finder needs of one factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    /// `TEHAS_REPO`, `owner/name`: the project its site serves.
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
    /// More than [`MERGED_MAX`] merged since the cursor: it moved to now,
    /// and those changes are not scored.
    pub cut: bool,
}

/// Reads what merged into the factory's project since its cursor, through
/// `site`, and records the factory's cycles as found. The first read starts
/// now.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
pub async fn read_merged(
    store: &mut Store,
    site: &Arc<dyn Site>,
    target: &Target,
    now: i64,
    said: &Said,
) -> Result<Report, String> {
    let since = store
        .cursor(&target.name)?
        .unwrap_or_else(|| decide::first_since(now));
    let mut filter = ChangeFilter::default();
    filter.states = ChangeStates::Merged;
    filter.merged_since = Some(At::new(since));
    let read = on_code_host(site, said, move |c| {
        c.changes(&filter, Bound::from(MERGED_MAX))
    })
    .await;
    let merged = match read {
        Ok(merged) => merged.into_items(),
        Err(Outcome::Unread(Unread::Cut)) => {
            store.record_read(&target.name, &[], now.max(since), now)?;
            return Ok(Report {
                cut: true,
                ..Report::default()
            });
        }
        Err(e) => return Err(format!("the code host: {}", e.line())),
    };
    // A list that gives something merged before `since` is not trusted for
    // the cursor; the store keeps each pull request once either way.
    let merged: Vec<ChangeDigest> = merged
        .into_iter()
        .filter(|c| decide::merged_at(c).is_some_and(|at| at >= since))
        .collect();
    let kept: Vec<Merged> = merged
        .iter()
        .filter_map(|c| match decide::keep(c, target.login.as_deref()) {
            Keep::Cycle { issue } => Some(Merged {
                pr: c.no.get(),
                issue,
                url: c.link.as_str().to_owned(),
                merged_at: decide::merged_at(c)?,
            }),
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

/// One pass for one factory: the read through `site`, then the match. A
/// read that fails still matches what earlier reads found.
pub async fn pass(
    store: &mut Store,
    site: &Arc<dyn Site>,
    api: &impl FactoryApi,
    target: &Target,
    now: i64,
    said: &Said,
) -> Result<Report, String> {
    let read = read_merged(store, site, target, now, said)
        .await
        .map_err(|e| format!("{}: {e}", target.name));
    let matched = match_found(store, api, target, now).await?;
    let read = read?;
    Ok(Report {
        merged: read.merged,
        found: read.found,
        cut: read.cut,
        ..matched
    })
}
