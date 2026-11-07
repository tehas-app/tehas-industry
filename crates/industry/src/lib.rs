//! The `industry` command's parts: the backends, a factory's machine, one
//! turn of the loop, and what the loop keeps on disk.

pub mod adopt;
pub mod alerts;
pub mod analytics;
pub mod archive;
pub mod backend;
pub mod concierge;
pub mod create;
pub mod disk;
pub mod edit;
pub mod gate;
pub mod github_app;
pub mod history;
pub mod hold;
pub mod host;
pub mod journal;
pub mod lifecycle;
pub mod line;
pub mod liveness;
pub mod mcp;
pub mod millwright;
/// The factory commands, as `industry factory <op>` names them. Lives here
/// rather than in `main.rs` so `host::cli` can take its host command set from
/// the same list (`host::cli::factory_ops`).
pub mod ops;
pub mod remanufacture;
pub mod status;
pub mod tick;
pub mod usage;
pub mod usage_db;
pub mod wizard;
pub mod workshop;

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
    lock_as(dir, LOCK).map_err(|e| match e {
        Locked::Held(path) => format!("another loop holds {path}; only one may set limits"),
        Locked::Failed(e) => e,
    })
}

/// Why a lock was not taken.
#[derive(Debug)]
pub enum Locked {
    /// Another process holds it, at this path.
    Held(String),
    Failed(String),
}

/// Take the lock `name` in `dir`. It lasts as long as the returned file is
/// open.
pub fn lock_as(dir: &Path, name: &str) -> Result<File, Locked> {
    let path = dir.join(name);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| Locked::Failed(format!("{}: {e}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Locked::Held(path.display().to_string())),
        Err(TryLockError::Error(e)) => Err(Locked::Failed(format!("{}: {e}", path.display()))),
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
    let path = dir.join(name);
    let tmp = dir.join(format!("{name}.tmp"));
    let mut file = File::create(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    std::fs::rename(&tmp, &path)
}

/// Where industry's secrets are: the `--secrets` directory, or else the
/// credentials systemd loaded for the unit (`CREDENTIALS_DIRECTORY`), each
/// a file named as the layer it holds. None when neither is there.
pub fn secrets_dir(
    flag: Option<std::path::PathBuf>,
    env: impl Fn(&str) -> Option<String>,
) -> Option<std::path::PathBuf> {
    flag.or_else(|| env("CREDENTIALS_DIRECTORY").map(std::path::PathBuf::from))
}
