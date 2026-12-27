//! The lock that one process alone has. Who holds it may begin a write to the
//! code host, look for one and save how one ended. It is held until the end
//! of the call is saved, so whoever gets it knows that no call is under way.
//! The system lets go of it when the process dies.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::Error;

/// The lock, for as long as this value lives. It goes along with the call: a
/// pass that is given up must not let go of it before the call is over.
#[derive(Debug)]
pub struct Lock {
    _file: File,
}

/// How often the file at the name may be another one than was locked.
const TRIES: usize = 3;

impl Lock {
    /// The lock at `path`, or None when another one has it. It waits for
    /// nobody.
    pub(crate) fn take(path: &Path) -> Result<Option<Lock>, Error> {
        for _ in 0..TRIES {
            let file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path)
                .map_err(Error::Lock)?;
            match file.try_lock() {
                Ok(()) => {}
                Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
                Err(std::fs::TryLockError::Error(e)) => return Err(Error::Lock(e)),
            }
            // Somebody may have taken the file away before it was locked, and
            // the next one would lock another.
            if same_file(&file, path) {
                return Ok(Some(Lock { _file: file }));
            }
        }
        Ok(None)
    }
}

fn same_file(file: &File, path: &Path) -> bool {
    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}
