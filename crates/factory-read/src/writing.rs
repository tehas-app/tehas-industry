//! The one lock under which a factory's record is changed. The host's hourly
//! pass, a person's command, a create and an upgrade each write it, and each
//! read what they change first. All of that is done with a [`Writing`] in
//! hand, and there is no other way to write a record.
//!
//! The readers take no lock and wait for nobody: a record is replaced whole.

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use chrono::{DateTime, Utc};
use files::{Held, Lock, Locked};
use tokio::time::{Instant, sleep};

use crate::record::{OTHERS_WRITE, Record, RecordError, is_factory};

/// How long another writer is waited for. A pass over a factory that does not
/// answer can hold the lock for longer: its next turn comes by itself, and a
/// person is told.
const WAIT: Duration = Duration::from_secs(30);
/// The pause between two tries.
const STEP: Duration = Duration::from_millis(100);
/// The host's user alone opens the lock: whoever can open it can hold it.
const MODE: u32 = 0o600;

/// The right to change the record of one factory. It lasts as long as this
/// value, and a process that dies lets go of it.
#[derive(Debug)]
pub struct Writing {
    folder: PathBuf,
    factory: String,
    owner: Option<u32>,
    _held: Held,
}

impl Writing {
    /// The right for `factory`, whose record is in the folder `records`.
    /// Another writer is waited for, for a bounded time, and then it is
    /// [`RecordError::Busy`].
    pub async fn take(records: &Path, factory: &str) -> Result<Writing, RecordError> {
        Writing::take_for(records, factory, own_user()).await
    }

    /// The same for the user `owner`, whose the folder and the record are.
    pub(crate) async fn take_for(
        records: &Path,
        factory: &str,
        owner: Option<u32>,
    ) -> Result<Writing, RecordError> {
        let end = Instant::now() + WAIT;
        loop {
            match Writing::take_as(records, factory, owner) {
                Err(RecordError::Busy) if Instant::now() < end => sleep(STEP).await,
                taken => return taken,
            }
        }
    }

    /// The same without a wait.
    pub fn take_now(records: &Path, factory: &str) -> Result<Writing, RecordError> {
        Writing::take_as(records, factory, own_user())
    }

    fn take_as(records: &Path, factory: &str, owner: Option<u32>) -> Result<Writing, RecordError> {
        if !is_factory(factory) {
            return Err(RecordError::Damaged("the factory's name"));
        }
        let folder = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(records)
            .and_then(|folder| folder.metadata())
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => RecordError::Missing,
                _ => RecordError::Unreadable,
            })?;
        trusted(&folder, owner)?;
        let lock = Lock::new().mode(MODE).refuse_links();
        match lock.take(&records.join(format!(".{factory}.lock"))) {
            Ok(held) => Ok(Writing {
                folder: records.to_owned(),
                factory: factory.to_owned(),
                owner,
                _held: held,
            }),
            Err(Locked::Held(_)) => Err(RecordError::Busy),
            Err(Locked::Failed(_)) => Err(RecordError::NotWritten),
        }
    }

    pub fn factory(&self) -> &str {
        &self.factory
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Whose the folder and what is in it must be.
    pub(crate) fn owner(&self) -> Option<u32> {
        self.owner
    }

    /// The record as it stands, which only the host's own user may have
    /// written.
    pub fn record(&self, now: DateTime<Utc>) -> Result<Record, RecordError> {
        Record::read_of(&self.folder, &self.factory, now, self.owner)
    }

    /// The same, when it has a pin or a key in common with another factory's
    /// too.
    pub(crate) fn unshared(&self, now: DateTime<Utc>) -> Result<Record, RecordError> {
        Record::unshared(&self.folder, &self.factory, now, self.owner)
    }
}

/// Whether what `about` tells of is written by `owner` or root alone. With no
/// `owner` known nothing is trusted.
pub(crate) fn trusted(about: &fs::Metadata, owner: Option<u32>) -> Result<(), RecordError> {
    if owner.is_none_or(|owner| about.uid() != owner && about.uid() != 0) {
        return Err(RecordError::NotOurs);
    }
    if about.mode() & OTHERS_WRITE != 0 {
        return Err(RecordError::Open);
    }
    Ok(())
}

/// Whether what `about` tells of is `user`'s and nobody else can read or write
/// it: a reader's own key file. With no `user` known it is not.
pub(crate) fn is_private(about: &fs::Metadata, user: Option<u32>) -> bool {
    /// The bits of a mode that let anybody but the owner in.
    const NOT_OWNER: u32 = 0o077;
    user == Some(about.uid()) && about.mode() & NOT_OWNER == 0
}

/// The user this program runs as, or none when the system does not say.
pub(crate) fn own_user() -> Option<u32> {
    static USER: OnceLock<Option<u32>> = OnceLock::new();
    *USER.get_or_init(|| files::effective_uid(&fs::read_to_string("/proc/self/status").ok()?))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// No test can give a file to another user, so the user is another here.
    #[test]
    fn a_private_file_is_its_users_and_closed_to_all_others() {
        let dir = testing::TestDir::new("factory-read-private");
        let file = dir.join("key");
        fs::write(&file, "").unwrap();
        let at = |mode| {
            fs::set_permissions(&file, PermissionsExt::from_mode(mode)).unwrap();
            fs::metadata(&file).unwrap()
        };
        let own = at(0o600).uid();
        assert!(is_private(&at(0o600), Some(own)));
        assert!(!is_private(&at(0o600), Some(own + 1)));
        assert!(!is_private(&at(0o600), None));
        for mode in [0o640, 0o604, 0o620, 0o601] {
            assert!(!is_private(&at(mode), Some(own)), "{mode:o}");
        }
    }
}
