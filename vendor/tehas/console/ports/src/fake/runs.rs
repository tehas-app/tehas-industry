//! The fake's runs port, over the world: read only. Its calls go
//! through `Handle::run`, the handle's own, not `Runs::run`.

use std::num::NonZeroU32;

use super::site::{first, Handle};
use crate::{Got, Outcome, Pool, Run, RunFilter, RunId, Runs, Took};

impl Runs for Handle {
    /// The newest `n` of the world's runs the filter takes, the last given
    /// first.
    fn recent(&mut self, filter: &RunFilter, n: NonZeroU32) -> Got<Took<Run>> {
        Handle::run(self, Pool::Calls, |s, _| {
            let taken = s.runs.iter().rev().filter(|r| filter.takes(r));
            Ok(first(taken.cloned().collect(), n.get()))
        })
    }

    fn run(&mut self, id: RunId) -> Got<Run> {
        Handle::run(self, Pool::Calls, |s, _| {
            s.runs
                .iter()
                .find(|r| r.id == id)
                .cloned()
                .ok_or(Outcome::NotFound)
        })
    }
}
