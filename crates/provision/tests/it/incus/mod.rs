//! The Incus adapter's own tests, the one place a test spells Incus's
//! command line: the laws over recorded samples, the floor samples lifted
//! from the string fakes of today, the lines it shares with today's callers,
//! that a secret never reaches a line, and the live recorder (ignored).

mod bounds;
mod contract;
mod deletes;
mod laws;
mod parity;
mod parity_archive;
mod parity_disk;
mod parity_install;
mod project;
mod record;
mod secrecy;

use provision::{Replay, Sample};

/// The samples of `tests/samples/incus/<file>`.
pub fn samples(file: &str) -> Vec<Sample> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/samples/incus")
        .join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    Replay::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}
