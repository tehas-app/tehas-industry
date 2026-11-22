//! The rollout lock: one per industry, in the fleet state directory on its
//! host, held by the rollout unit's own process for the whole run. Two
//! laptops, or a laptop and a run on the host, cannot move the same
//! industry at once.
//!
//! The shape of `settings::lock_as`, with a record of who holds it: an
//! `flock` on an open file, refused rather than queued. The kernel drops it
//! when the process ends, however it ends, so a dead unit holds no lock and
//! nothing here ever clears one. The file also records who took it, so a
//! refused take can name the holder. The record outlives its holder, which
//! is harmless: only the `flock` decides, and the next take rewrites it.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};

use crate::Seconds;
use provision::layout::Layout;

/// The lock's file in the fleet state directory. Beside `loop.lock`,
/// `archive.lock`, `millwright.lock` and `history.lock`, and named apart
/// from them.
pub const LOCK: &str = "fleet.lock";

/// The exit code of a run refused because another holds the lock: 75,
/// `EX_TEMPFAIL`, try again later. `industry history` returns the same on
/// its held lock.
pub const HELD: u8 = 75;

/// The systemd transient unit one rollout of `industry` runs as. A function
/// of the name alone, so every laptop computes the same one. This crate
/// names the unit; it does not start or stop it.
pub fn unit(industry: &str) -> String {
    format!("industry-fleet-{industry}.service")
}

/// The command that shows a unit holding the lock.
pub fn inspect(industry: &str) -> String {
    format!("systemctl status {}", unit(industry))
}

/// Who took the lock, as written into the lock file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// The industry whose rollout holds it.
    pub industry: String,
    /// The holding process.
    pub pid: u32,
    /// When it took the lock.
    pub since: Seconds,
}

impl Holder {
    /// This process, for `industry`, from `since`.
    pub fn this(industry: &str, since: Seconds) -> Holder {
        Holder {
            industry: industry.to_owned(),
            pid: std::process::id(),
            since,
        }
    }

    fn record(&self) -> String {
        format!(
            "industry={}\npid={}\nsince={}\n",
            self.industry, self.pid, self.since
        )
    }

    /// The record as the lock file holds it; `None` when any field is
    /// missing or wrong, as after a holder that died mid-write.
    pub fn parse(text: &str) -> Option<Holder> {
        let mut industry = None;
        let mut pid = None;
        let mut since = None;
        for line in text.lines() {
            match line.split_once('=') {
                Some(("industry", v)) if settings::is_name(v) => industry = Some(v.to_owned()),
                Some(("pid", v)) => pid = v.parse().ok(),
                Some(("since", v)) => since = v.parse().ok(),
                _ => return None,
            }
        }
        Some(Holder {
            industry: industry?,
            pid: pid?,
            since: since?,
        })
    }
}

/// Why the lock was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Locked {
    /// Another process holds it. `holder` is its record, `None` when the
    /// record could not be read: the take is refused either way.
    Held {
        path: String,
        holder: Option<Holder>,
        industry: String,
    },
    /// The lock file could not be opened or locked.
    Failed(String),
}

impl Locked {
    /// What to tell the person: who holds it and how to look at it.
    pub fn message(&self) -> String {
        match self {
            Locked::Held {
                path,
                holder,
                industry,
            } => {
                let who = match holder {
                    Some(h) => format!(
                        "a rollout of {} holds {path}: process {} since {}",
                        h.industry, h.pid, h.since
                    ),
                    None => format!("a rollout holds {path}; its record cannot be read"),
                };
                format!(
                    "{who}. Only one rollout of {industry} runs at a time; `{}` shows it",
                    inspect(industry)
                )
            }
            Locked::Failed(e) => format!("the rollout lock: {e}"),
        }
    }

    /// The exit code: [`HELD`] for a held lock, 1 otherwise.
    pub fn code(&self) -> u8 {
        match self {
            Locked::Held { .. } => HELD,
            Locked::Failed(_) => 1,
        }
    }
}

/// A held `flock`, let go when this drops. It is unlocked before the file
/// closes: a child another thread forks in that moment holds a copy of the
/// open file until it execs, and the lock with it, but an unlock through
/// any copy frees it for all. A process that dies still lets go, as the
/// kernel closes its files.
#[derive(Debug)]
pub struct Held(pub(crate) File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Take `holder.industry`'s rollout lock under `layout`, or say who holds
/// it. The lock lasts as long as the returned value lives. The fleet state
/// directory is `industry init`'s to make, at its owner and mode: a missing
/// one fails the take rather than being made here.
pub fn take(layout: &Layout, holder: &Holder) -> Result<Held, Locked> {
    if !settings::is_name(&holder.industry) {
        return Err(Locked::Failed(format!(
            "{:?} is not an industry name",
            holder.industry
        )));
    }
    let path = layout.fleet().join(LOCK);
    let shown = path.display().to_string();
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| Locked::Failed(format!("{shown}: {e}")))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(Locked::Held {
                holder: read(&mut file),
                path: shown,
                industry: holder.industry.clone(),
            });
        }
        Err(TryLockError::Error(e)) => return Err(Locked::Failed(format!("{shown}: {e}"))),
    }
    // Held now, so the record is ours to rewrite.
    let write = |file: &mut File| -> std::io::Result<()> {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(holder.record().as_bytes())?;
        file.sync_data()
    };
    write(&mut file).map_err(|e| Locked::Failed(format!("{shown}: the holder record: {e}")))?;
    Ok(Held(file))
}

pub(crate) fn read(file: &mut File) -> Option<Holder> {
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Holder::parse(&text)
}

#[cfg(test)]
mod held_tests {
    use super::*;
    use std::process::{Command, Stdio};

    /// The moment a fork has not yet exec'd, made to last: a child holds a
    /// copy of the lock's open file, as its standard input, and keeps it for
    /// three seconds.
    #[test]
    fn a_dropped_lock_is_free_while_a_child_still_holds_its_file() {
        let dir = testing::TestDir::new("fleet-held");
        let layout = Layout::under(&dir);
        std::fs::create_dir_all(layout.fleet()).unwrap();
        let holder = Holder::this("tehas", 5);
        let held = take(&layout, &holder).unwrap();
        let mut child = Command::new("sleep")
            .arg("3")
            .stdin(Stdio::from(held.0.try_clone().unwrap()))
            .spawn()
            .unwrap();
        assert!(matches!(take(&layout, &holder), Err(Locked::Held { .. })));
        drop(held);
        let again = take(&layout, &holder);
        assert!(again.is_ok(), "{again:?}");
        // Still running, so the copy was held the whole time.
        assert!(child.try_wait().unwrap().is_none());
        child.wait().unwrap();
    }
}
