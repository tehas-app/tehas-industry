//! The `industry` command's parts: the backends, a factory's machine, one
//! turn of the loop, and what the loop keeps on disk.

pub mod backend;
pub mod create;
pub mod lifecycle;
pub mod tick;

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::Path;

use tick::Saved;

/// The lock that lets only one loop set limits (spec, "The loop").
pub const LOCK: &str = "loop.lock";
/// What the loop keeps between restarts.
pub const SAVED: &str = "loop.json";

/// Take the loop's lock in `dir`, or say who holds it. The lock lasts as
/// long as the returned file is open.
pub fn lock(dir: &Path) -> Result<File, String> {
    let path = dir.join(LOCK);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(format!(
            "another loop holds {}; only one may set limits",
            path.display()
        )),
        Err(TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
    }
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
    let path = dir.join(SAVED);
    let tmp = dir.join(format!("{SAVED}.tmp"));
    let mut file = File::create(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(saved)?)?;
    file.sync_all()?;
    std::fs::rename(&tmp, &path)
}
