//! The host's pass and a person's answers, against factories of the tests' own.

mod attacks;
mod faults;
mod first;
mod person;
mod renewals;
mod world;

use super::{Did, Fault, Passed, ProbeFault, Unasked};
use world::{Bench, Lie, NAME, REPO, key, names_in, real_now, status_of};

/// The pass did nothing but compare, or say what was wrong.
fn only(did: &[Did], faults: &[Fault]) -> Passed {
    Passed {
        did: did.to_vec(),
        faults: faults.to_vec(),
    }
}
