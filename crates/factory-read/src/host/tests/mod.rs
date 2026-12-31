//! The host's pass and a person's answers, against factories of the tests' own.

mod again;
mod attacks;
mod faults;
mod first;
mod left;
mod person;
mod renewals;
mod world;

use super::{Did, Fault, Passed, ProbeFault, Unasked};
use world::{Bench, Lie, NAME, REPO, key, names_in, real_now, status_of};

/// The word that a step which makes keys is at work, or was cut off.
fn step_word(bench: &Bench) -> std::path::PathBuf {
    bench.records().join(NAME).join("first-step")
}

/// The word is as old as an hour.
fn an_hour_later(bench: &Bench) {
    let word = std::fs::File::options()
        .write(true)
        .open(step_word(bench))
        .unwrap();
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 60);
    word.set_modified(then).unwrap();
}

/// The pass did nothing but compare, or say what was wrong.
fn only(did: &[Did], faults: &[Fault]) -> Only {
    Only(did.to_vec(), faults.to_vec())
}

#[derive(Debug)]
struct Only(Vec<Did>, Vec<Fault>);

/// Whether the list was read is held where it is told, by the pass of the host.
impl PartialEq<Only> for Passed {
    fn eq(&self, only: &Only) -> bool {
        (&self.did, &self.faults) == (&only.0, &only.1)
    }
}
