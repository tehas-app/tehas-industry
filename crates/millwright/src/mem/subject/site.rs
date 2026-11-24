//! [`Subjects`] through tehas's ports (I4 slice 15): one pass of
//! `github_client::ports::blocking` over the repository's site, as the
//! site's actor, counted under `MILLWRIGHT`. `what_are` says what each
//! number is; the issues are read by `several`, with the closer, and the
//! pull requests by `changes`, which gives each its `updated`. Each number
//! keeps its own answer: one that failed fails alone, and a read that
//! failed whole fails every number it was to answer.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use github_client::ports::{self, Handles, MILLWRIGHT};
use tehas_ports::{
    Actor, Bound, ChangeFilter, ChangeNo, ChangeState, ChangeStates, Item, Outcome, Site,
    TicketKey, TicketState,
};

use super::{Is, Read, Subject, Subjects};

/// Makes the site of a repository, `owner/name`.
type Reach = Box<dyn Fn(&str) -> Result<Arc<dyn Site>, String>>;

/// The subjects of each repository read on its site, as `by`.
pub struct SiteSubjects {
    reach: Reach,
    by: Actor,
}

impl SiteSubjects {
    /// Subjects read as `by` on the site `reach` makes of a repository.
    pub fn new(
        by: Actor,
        reach: impl Fn(&str) -> Result<Arc<dyn Site>, String> + 'static,
    ) -> SiteSubjects {
        SiteSubjects {
            reach: Box::new(reach),
            by,
        }
    }
}

/// Every number failed with `why`.
fn all_failed(numbers: &[u64], why: &str) -> Read {
    numbers.iter().map(|n| (*n, Err(why.to_owned()))).collect()
}

impl Subjects for SiteSubjects {
    fn subjects(&self, repo: &str, numbers: &[u64]) -> Read {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => return all_failed(numbers, &format!("no runtime to read GitHub on: {e}")),
        };
        // The site is made on the runtime that drives its requests.
        let made = {
            let _on = rt.enter();
            (self.reach)(repo)
        };
        let site = match made {
            Ok(s) => s,
            Err(why) => return all_failed(numbers, &why),
        };
        let by = self.by.clone();
        let asked = numbers.to_vec();
        let names = Arc::clone(&site);
        let read = rt.block_on(ports::blocking(&site, MILLWRIGHT, move |h| {
            Ok(read(h, &by, &asked, names.as_ref()))
        }));
        match read {
            Ok(read) => read,
            Err(o) => all_failed(numbers, o.line()),
        }
    }
}

/// The issue state as a subject reads it.
fn issue_is(state: &TicketState) -> Is {
    match state {
        TicketState::Open => Is::Open,
        TicketState::Closed(_) => Is::Closed,
    }
}

/// The pull request state as a subject reads it.
fn pull_is(state: &ChangeState) -> Is {
    match state {
        ChangeState::Open => Is::Open,
        ChangeState::Merged { .. } => Is::Merged,
        ChangeState::Closed { .. } => Is::Closed,
    }
}

/// The read of one pass: each number of `numbers` with its own answer, in
/// the order asked.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn read(h: &Handles, by: &Actor, numbers: &[u64], site: &dyn Site) -> Read {
    let named = |marks: &[tehas_ports::Mark]| {
        marks
            .iter()
            .map(|m| (m.clone(), site.mark_name(m)))
            .collect()
    };
    let mut tickets = match h.tickets(by) {
        Ok(t) => t,
        Err(o) => return all_failed(numbers, o.line()),
    };
    let asked: Vec<NonZeroU64> = numbers.iter().filter_map(|n| NonZeroU64::new(*n)).collect();
    let mut got: Read = Vec::new();
    let mut issues: Vec<(u64, TicketKey)> = Vec::new();
    let mut pulls: Vec<ChangeNo> = Vec::new();
    for (n, what) in tickets.what_are(&asked) {
        match what {
            Ok(Item::Ticket(key)) => issues.push((n.get(), key)),
            Ok(Item::Change(no)) => pulls.push(no),
            Err(o) => got.push((n.get(), Err(o.line().to_owned()))),
        }
    }
    let keys: Vec<TicketKey> = issues.iter().map(|(_, k)| k.clone()).collect();
    for (key, digest) in tickets.several_with_closers(&keys) {
        let Some((n, _)) = issues.iter().find(|(_, k)| *k == key) else {
            continue;
        };
        got.push((
            *n,
            digest
                .map(|w| Subject {
                    pull: false,
                    is: issue_is(&w.digest.state),
                    updated: w.digest.updated,
                    marks: named(&w.digest.marks),
                })
                .map_err(|o| o.line().to_owned()),
        ));
    }
    if !pulls.is_empty() {
        let mut filter = ChangeFilter::default();
        filter.states = ChangeStates::All;
        filter.numbers = pulls.clone();
        let bound = u32::try_from(pulls.len())
            .ok()
            .and_then(NonZeroU32::new)
            .map_or(Bound::from(NonZeroU32::MIN), Bound::from);
        let read = h.code_host(by).and_then(|mut c| c.changes(&filter, bound));
        for no in pulls {
            let n = no.get();
            let one = match &read {
                Ok(found) => found
                    .items()
                    .iter()
                    .find(|d| d.no == no)
                    .map(|d| Subject {
                        pull: true,
                        is: pull_is(&d.state),
                        updated: d.updated,
                        marks: named(&d.marks),
                    })
                    .ok_or_else(|| Outcome::NotFound.line().to_owned()),
                Err(o) => Err(o.line().to_owned()),
            };
            got.push((n, one));
        }
    }
    numbers
        .iter()
        .map(|n| {
            let one = got.iter().find(|(m, _)| m == n).map(|(_, g)| g.clone());
            (
                *n,
                one.unwrap_or_else(|| Err("GitHub did not answer for it".to_owned())),
            )
        })
        .collect()
}
