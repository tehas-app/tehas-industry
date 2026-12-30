//! The industry's loop (spec, "The loop"): one turn (`tick`), what it keeps
//! on disk between turns, the status it saves for `industry status`, the
//! alerts, the liveness check, the line, the reviews read, the usage
//! totals and the refused factories, and a person's sandbox placed and
//! swept (epic #1843). Its `control` module holds the loop's
//! pure parts. What only the host has (the machine backend, the workshop's
//! container, the disk guard's hold) comes in from the industry binary.
//!
//! Five modules stay public: the alerts ([`alerts`]), the loop's pure parts
//! ([`control`]), the status it saves ([`status`]), one turn ([`tick`]) and
//! the usage totals ([`usage`]). The others are crate-private, and every
//! item a reader names from them has a name here at the root. Where two of
//! them, or one of them and the root, declare the same name, the root spells
//! it with its module's word (`line_gather` and `liveness_gather`,
//! `liveness_load`, `LivenessReading` and `UsageDbReading`); each keeps its
//! declared name in its own module.

pub mod alerts;
pub mod control;
pub mod status;
pub mod tick;
pub mod usage;

mod line;
mod liveness;
mod refused;
mod reviews;
mod sandbox;
mod usage_db;

pub use line::{Line, columns, gather as line_gather, read};
pub use liveness::{
    ALERTS_KEPT, ANSWER_MAX, FactoryReading, LIVENESS, PULL, PULL_ALERT, PULL_WHY, Probe,
    RESTART_WINDOW, RESTARTS, Reading as LivenessReading, Restarts, Service, State, Verdict,
    factory_alerts, file as workshop_file, gather as liveness_gather, load as liveness_load, parts,
    pull_verdict, read_show, step, verdicts,
};
pub use refused::{keep_last, lines};
pub use reviews::{
    Bridge, EVERY, FILES_MAX, PULLS_MAX, Read, Reader, STALE_AFTER, Wiring, count, due, fresh,
    open_of, unreadable, waiting,
};
pub use sandbox::{Outcome, Person, Placed, Placement, Room, Swept, place, sweep};
pub use usage_db::{
    MAX_READ_BYTES, Reading as UsageDbReading, Store, UsageDb, answer_at, check_records, spending,
};

use std::io;
use std::path::Path;

use tick::Saved;

/// The lock that lets only one loop set limits (spec, "The loop").
pub const LOCK: &str = "loop.lock";
/// What the loop keeps between restarts.
pub const SAVED: &str = "loop.json";

/// Take the loop's lock in `dir`, or say who holds it. The lock lasts as
/// long as the returned value lives.
pub fn lock(dir: &Path) -> Result<settings::Held, String> {
    settings::lock_as(dir, LOCK).map_err(|e| match e {
        settings::Locked::Held(path) => {
            format!("another loop holds {path}; only one may set limits")
        }
        settings::Locked::Failed(e) => e,
    })
}

/// What a previous loop saved in `dir`; nothing when there is no file. A
/// file that does not parse is refused rather than replaced: it holds how
/// long each factory has waited.
pub fn load(dir: &Path) -> Result<Saved, String> {
    let path = dir.join(SAVED);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            format!(
                "{}: {e}; move it away to start the held clocks again",
                path.display()
            )
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Save `saved` in `dir`, whole or not at all.
pub fn save(dir: &Path, saved: &Saved) -> io::Result<()> {
    write_whole(dir, SAVED, saved)
}

/// Save the turn's snapshot for `industry status`.
pub fn save_status(dir: &Path, snapshot: &status::Snapshot) -> io::Result<()> {
    write_whole(dir, status::STATUS, snapshot)
}

/// Save the liveness check's state.
pub fn save_liveness(dir: &Path, state: &liveness::State) -> io::Result<()> {
    write_whole(dir, liveness::LIVENESS, state)
}

/// The last snapshot the loop saved in `dir`.
pub fn load_status(dir: &Path) -> Result<status::Snapshot, String> {
    let path = dir.join(status::STATUS);
    let text = std::fs::read_to_string(&path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => format!("{}: none; has the loop run here?", path.display()),
        _ => format!("{}: {e}", path.display()),
    })?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_whole<T: serde::Serialize>(dir: &Path, name: &str, value: &T) -> io::Result<()> {
    settings::write_atomic(&dir.join(name), &serde_json::to_vec_pretty(value)?, 0o644)
}
