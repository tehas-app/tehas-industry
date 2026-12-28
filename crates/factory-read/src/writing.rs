//! The one lock under which a factory's record is changed. The host's hourly
//! pass, a person's command, a create and an upgrade each write it, and each
//! read what they change first. All of that is done with a [`Writing`] in
//! hand, and there is no other way to write a record.
//!
//! The readers take no lock and wait for nobody: a record is replaced whole.

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use chrono::{DateTime, Utc};
use files::{Held, Lock, Locked};
use tokio::time::{Instant, sleep};

use crate::record::{LOCK, OTHERS_WRITE, Record, RecordError, is_factory, sync};

/// How long another writer is waited for. A pass over a factory that does not
/// answer can hold the lock for longer: its next turn comes by itself, and a
/// person is told.
const WAIT: Duration = Duration::from_secs(30);
/// The pause between two tries.
const STEP: Duration = Duration::from_millis(100);
/// The host's user alone opens the lock: whoever can open it can hold it. It is
/// not waited for with the file open: a destroy may remove that file.
const HOLD: Lock = Lock::new().mode(0o600).refuse_links();
/// Every program may read the record in a factory's folder.
const FOLDER_MODE: u32 = 0o755;

/// The right to change the record of one factory. It lasts as long as this
/// value, and a process that dies lets go of it.
#[derive(Debug)]
pub struct Writing {
    folder: PathBuf,
    own: PathBuf,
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
            match Writing::take_as(records, factory, owner, HOLD) {
                Err(RecordError::Busy) if Instant::now() < end => sleep(STEP).await,
                taken => return taken,
            }
        }
    }

    /// The same without a wait.
    pub fn take_now(records: &Path, factory: &str) -> Result<Writing, RecordError> {
        Writing::take_as(records, factory, own_user(), HOLD)
    }

    fn take_as(
        records: &Path,
        factory: &str,
        owner: Option<u32>,
        lock: Lock,
    ) -> Result<Writing, RecordError> {
        if !is_factory(factory) {
            return Err(RecordError::Damaged("the factory's name"));
        }
        is_ours(records, owner)?;
        let own = Record::folder(records, factory);
        match is_ours(&own, owner) {
            Err(RecordError::Missing) => make(records, &own)?,
            there => there?,
        }
        let held = lock.take(&own.join(LOCK)).map_err(|e| match e {
            Locked::Held(_) => RecordError::Busy,
            // The folder of a factory that was just destroyed.
            Locked::Failed(_) if !own.exists() => RecordError::Busy,
            Locked::Failed(_) => RecordError::NotWritten,
        })?;
        // A destroy removes the lock with the folder while it holds it. Whoever
        // opened that one before has a lock that nobody else looks at.
        if !held.is_at(&own.join(LOCK)) {
            return Err(RecordError::Busy);
        }
        Ok(Writing {
            folder: records.to_owned(),
            own,
            factory: factory.to_owned(),
            owner,
            _held: held,
        })
    }

    pub fn factory(&self) -> &str {
        &self.factory
    }

    /// The folder of all records.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// The factory's own in it ([`Record::folder`]).
    pub(crate) fn own(&self) -> &Path {
        &self.own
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

/// Whether the folder `records` and that of `factory` in it are such that a record can
/// be changed there: this program's user's or root's, and closed to all others. One of
/// a factory that is not there is made.
pub fn are_folders_sound(records: &Path, factory: &str) -> bool {
    let own = is_ours(&Record::folder(records, factory), own_user());
    is_ours(records, own_user()).is_ok() && matches!(own, Ok(()) | Err(RecordError::Missing))
}

/// Whether `folder` is a folder itself, no link, that `owner` or root alone
/// writes in.
fn is_ours(folder: &Path, owner: Option<u32>) -> Result<(), RecordError> {
    let about = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(folder)
        .and_then(|folder| folder.metadata())
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => RecordError::Missing,
            _ => RecordError::Unreadable,
        })?;
    trusted(&about, owner)
}

/// Makes the folder `own` of one factory in `records`, with its mode whatever
/// the umask. Another writer may have made it just now.
fn make(records: &Path, own: &Path) -> Result<(), RecordError> {
    let made = fs::create_dir(own).or_else(|e| match e.kind() {
        ErrorKind::AlreadyExists => Ok(()),
        _ => Err(e),
    });
    made.and_then(|()| fs::set_permissions(own, fs::Permissions::from_mode(FOLDER_MODE)))
        .map_err(|_| RecordError::NotWritten)?;
    sync(records)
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
    use super::*;

    /// A destroy removes the lock while somebody waits with that file open. The
    /// lock is free then, and gives no right: the next one locks another file.
    #[test]
    fn a_lock_that_was_removed_meanwhile_gives_no_right() {
        let dir = testing::TestDir::new("factory-read-removed-lock");
        fs::set_permissions(&*dir, PermissionsExt::from_mode(0o755)).unwrap();
        let held = Writing::take_now(&dir, "acme").unwrap();
        let path = Record::folder(&dir, "acme").join(LOCK);
        let opened = || {
            let open = fs::read_dir("/proc/self/fd").unwrap();
            let of = open.filter_map(|fd| fs::read_link(fd.ok()?.path()).ok());
            of.filter(|file| *file == path).count()
        };
        let waits = HOLD.wait(Duration::from_secs(60), Duration::from_millis(1));
        let late = std::thread::scope(|s| {
            let late = s.spawn(|| Writing::take_as(&dir, "acme", own_user(), waits));
            while opened() < 2 && !late.is_finished() {
                std::thread::yield_now();
            }
            Record::remove(held).unwrap();
            late.join().unwrap()
        });
        assert_eq!(late.unwrap_err(), RecordError::Busy);
        assert!(Writing::take_now(&dir, "acme").is_ok());
    }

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
