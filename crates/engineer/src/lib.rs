//! `industry-engineer`, the industrial engineer (spec
//! `docs/specs/2026-11-09-cycle-scoring.md`). Its first job is cycle
//! scoring: per factory, the pull requests merged since a cursor, matched to
//! the cycle that opened each through the factory API, and kept in its own
//! store as the queue the scoring reads. A pull request with no cycle it can find is recorded as
//! `unscored` with the reason, never guessed.
//!
//! [`decide`] is the decision of what to score: pure, with its own tests
//! (AGENTS.md rule 4). [`finder`] reads the code host through tehas's ports
//! and the factories through a trait, so its tests use tehas's fake site
//! and fakes. [`store`] is the SQLite store.
//! [`config`] reads what the finder needs of each factory from the
//! settings. [`report`] reads the store for people: the weekly trend of
//! the scores and the counts `industry status` shows.
//!
//! [`tally`] parses the two models' answers and keeps the tally, pure.
//! [`score`] asks the models through [`model_client::Prompt`], so its tests use
//! fakes, and writes the scores to the store. [`record`] cuts what is read of
//! a cycle into the parts the models read, pure. [`scoring`] is the pass that
//! reads each queued cycle through the factory API and the code host, and
//! scores it against the shipped rubrics under the day's token limit.
//!
//! The engineer reaches GitHub only through tehas's ports: one
//! `github_client::ports::blocking(site, ENGINEER, |h| ..)` per read, as
//! [`ACTOR`], over a `Site` its caller gives it. A site that is spent or
//! does not answer in time stops the rest of that site's reads in the pass,
//! and what each handle met is kept in [`Said`], each kind once, for the
//! program to say once a pass.
//!
//! [`findings`] is its second job, cycle findings: the cycles that parked or
//! failed, read through the factory API, put to the model, and what is not
//! already tracked filed in the millwright's backlog through its one filing
//! route. It runs only while the factory's own improvement loop is held.

use std::cell::RefCell;
use std::sync::Arc;

use github_client::ports::{self, ENGINEER};
use tehas_ports::{Actor, CodeHost, Got, Outcome, Passing, Report, Scope, Site, Tickets};

pub mod config;
pub mod decide;
pub mod finder;
pub mod findings;
pub mod record;
pub mod report;
pub mod score;
pub mod scoring;
pub mod store;
pub mod tally;

/// The engineer's state directory: its store, kept across upgrades.
pub const STATE: &str = "/var/lib/industry-engineer";
/// The store's file in the state directory.
pub const STORE: &str = "engineer.db";

/// Who the engineer reads as: the App's agent, narrowed as its token always
/// was.
pub const ACTOR: Actor = Actor::Ours(Scope::Agent);

/// What a pass's handles met, each kind of outcome once with its calls:
/// what the program says once a pass, however many reads met it.
#[derive(Debug, Default)]
pub struct Said(RefCell<Vec<Report>>);

impl Said {
    /// Adds one handle's reports, merged with those of the same port and
    /// outcome.
    pub fn add(&self, reports: Vec<Report>) {
        let mut all = self.0.borrow_mut();
        for r in reports {
            match all
                .iter_mut()
                .find(|a| a.port == r.port && a.outcome == r.outcome)
            {
                Some(a) => a.calls += r.calls,
                None => all.push(r),
            }
        }
    }

    /// What was met since the last take.
    pub fn take(&self) -> Vec<Report> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

/// Whether `outcome` stops the rest of a pass's reads of its site: the
/// holder's budget is spent, or the site did not answer in time. Asking
/// again in the same pass would meet the same.
pub fn stops(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Spent { .. }
            | Outcome::Unavailable {
                why: Passing::Timeout,
                ..
            }
    )
}

/// One pass of reads of `site`'s code host, its reports kept in `said`.
pub(crate) async fn on_code_host<T: Send + 'static>(
    site: &Arc<dyn Site>,
    said: &Said,
    read: impl FnOnce(&mut dyn CodeHost) -> Got<T> + Send + 'static,
) -> Got<T> {
    let (got, reports) = ports::blocking(site, ENGINEER, move |h| {
        let mut code = h.code_host(&ACTOR)?;
        let got = read(&mut *code);
        Ok((got, code.take_reports()))
    })
    .await?;
    said.add(reports);
    got
}

/// One pass of reads of `site`'s tickets, its reports kept in `said`.
pub(crate) async fn on_tickets<T: Send + 'static>(
    site: &Arc<dyn Site>,
    said: &Said,
    read: impl FnOnce(&mut dyn Tickets) -> Got<T> + Send + 'static,
) -> Got<T> {
    let (got, reports) = ports::blocking(site, ENGINEER, move |h| {
        let mut tickets = h.tickets(&ACTOR)?;
        let got = read(&mut *tickets);
        Ok((got, tickets.take_reports()))
    })
    .await?;
    said.add(reports);
    got
}
