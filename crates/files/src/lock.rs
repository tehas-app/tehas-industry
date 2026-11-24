//! The one way this workspace takes a lock on a file: an `flock`, refused
//! rather than queued. The loop, the archive, the history, the millwright,
//! om and the remanufacture send each take theirs here.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

/// Why a lock was not taken.
#[derive(Debug)]
pub enum Locked {
    /// Another process holds it, at this path.
    Held(String),
    Failed(String),
}

/// A held `flock`, let go when this drops. It is unlocked before the file
/// closes: a child another thread forks in that moment holds a copy of the
/// open file until it execs, and the lock with it, but an unlock through
/// any copy frees it for all. A process that dies still lets go, as the
/// kernel closes its files.
#[derive(Debug)]
pub struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Take the lock `name` in `dir`. It lasts as long as the returned value
/// lives.
pub fn lock_as(dir: &Path, name: &str) -> Result<Held, Locked> {
    let path = dir.join(name);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| Locked::Failed(format!("{}: {e}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(Held(file)),
        Err(TryLockError::WouldBlock) => Err(Locked::Held(path.display().to_string())),
        Err(TryLockError::Error(e)) => Err(Locked::Failed(format!("{}: {e}", path.display()))),
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use std::process::{Command, Stdio};

    /// The moment a fork has not yet exec'd, made to last: a child holds a
    /// copy of the lock's open file, as its standard input, and keeps it for
    /// three seconds.
    #[test]
    fn a_dropped_lock_is_free_while_a_child_still_holds_its_file() {
        let dir = testing::TestDir::new("industry-held");
        let held = lock_as(&dir, "x.lock").unwrap();
        let mut child = Command::new("sleep")
            .arg("3")
            .stdin(Stdio::from(held.0.try_clone().unwrap()))
            .spawn()
            .unwrap();
        assert!(matches!(lock_as(&dir, "x.lock"), Err(Locked::Held(_))));
        drop(held);
        let again = lock_as(&dir, "x.lock");
        assert!(again.is_ok(), "{again:?}");
        // Still running, so the copy was held the whole time.
        assert!(child.try_wait().unwrap().is_none());
        child.wait().unwrap();
    }
}
