//! The `industry` command's parts: one turn of the loop and what it keeps on
//! disk, the host's commands, and the services' containers. A factory's
//! machine and the host's layout are provision's.

pub mod alerts;
pub mod gate;
pub mod host;
pub mod line;
pub mod liveness;
pub mod millwright;
pub mod om;
/// The factory commands, as `industry factory <op>` names them. Lives here
/// rather than in `main.rs` so `host::cli` can take its host command set from
/// the same list (`host::cli::factory_ops`).
pub mod ops;
pub mod refused;
pub mod reviews;
pub mod status;
pub mod tick;
pub mod usage;
pub mod usage_db;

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
    settings::write_atomic(&dir.join(name), &serde_json::to_vec_pretty(value)?, 0o666)
}

/// The workshop's container on Incus, as the loop's liveness check and line
/// read it: the container and its state directory are the host's names
/// (`service_containers::workshop`), which the loop does not depend on.
pub struct WorkshopProbe<'a>(pub &'a provision::backend::Incus);

impl liveness::Probe for WorkshopProbe<'_> {
    fn state(&self) -> &str {
        service_containers::workshop::STATE
    }

    async fn exec(&self, args: &[String]) -> io::Result<provision::backend::Output> {
        self.0
            .exec_in(service_containers::workshop::CONTAINER, args)
            .await
    }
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
