//! Loading the settings as root: the one way every command of industry's
//! reads the settings checkout, which is in the `industry` user's home and
//! which that user can change. Run as root, the command loads only a copy of
//! its own: the checkout is copied as [`settings::copy`] copies it, walked
//! from `/` with no link followed in a folder another than root can change,
//! each folder and file opened without following a link and seen to be what
//! was looked at, into a folder of root's alone under [`Layout::upgrade`]
//! ([`super::root_only`]), and the settings are loaded from that
//! copy. A link in the checkout, a pipe or a device in a file's place, or a
//! file with a second name stops the load with its path, before any file of
//! it is read. The copy is kept while the settings are, so what a command
//! reads of a factory's folder afterwards (its `instance.env`, its own
//! models) is read from the copy too, and it is taken away with them. Run as
//! another user, the command loads the checkout itself: it can read nothing
//! there its user could not.
//!
//! A command killed with SIGKILL takes nothing away. Each copy has a lock
//! of its own beside it, a file of the copy's name and `.lock`, made and
//! taken before the copy is and held while the copy is kept. The kernel
//! lets go of a lock when its process dies, however it dies, so a lock
//! that can be taken is held by no command: each load as root first clears
//! the copies in root's folder whose lock it can take, and their locks, and
//! leaves every copy a running command holds, whatever number its name
//! carries. A load never takes away a lock already at the name it would
//! use, though a dead process of its own number left it: another load's
//! clearing may hold that lock and go on to clear what is under the name,
//! so the load moves on to the next name. A copy with no lock beside it,
//! which a release before this one left, stays as it is: neither the
//! clearing nor a load takes it away, and a load moves on past its name
//! too. It follows no link: a lock or a copy that is not a file or a
//! folder of the folder's owner is left as it is (#2357).
//!
//! Who counts as root is the seam the tests use: the process's effective
//! user is root, or is the owner of the folder the host is put under
//! ([`Layout::root`]), which on the host is root too.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use settings::{Problems, Settings};

use super::Layout;

/// The settings a command loaded, the checkout they are of, and the tree
/// they were read from: the copy, when root loaded them, which is taken
/// away when this is dropped; the checkout itself otherwise.
#[derive(Debug)]
pub struct Loaded {
    pub settings: Settings,
    checkout: PathBuf,
    copy: Option<Held>,
}

impl Loaded {
    /// The checkout the settings are of, as it was given: the path a unit
    /// or a gate names, and the repository the secrets are kept outside.
    pub fn checkout(&self) -> &Path {
        &self.checkout
    }

    /// The tree the settings were read from, where a reader of the files
    /// of the settings reads them: root's copy, or the checkout.
    pub fn dir(&self) -> &Path {
        self.copy.as_ref().map_or(&self.checkout, |c| &c.copy)
    }
}

/// Root's copy of the settings and its lock, taken: the copy is taken away
/// when this is dropped, also when it stopped half made, and then its lock,
/// let go of last. Only what the load made goes: the copy once the load
/// began to make it, at a name nothing was at, and the lock it made.
#[derive(Debug)]
struct Held {
    copy: PathBuf,
    made: bool,
    lock: PathBuf,
    file: File,
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.made {
            let _ = std::fs::remove_dir_all(&self.copy);
        }
        let _ = std::fs::remove_file(&self.lock);
        let _ = self.file.unlock();
    }
}

/// The names of the copies in root's folder: a load's, with its process's
/// number and its own, and `industry settings check`'s, with its process's.
const COPY_NAMES: [(&str, usize); 2] = [("settings-read-", 2), ("industry-settings-check-", 1)];

/// What a copy's lock is named: the copy's name and this.
const LOCK: &str = ".lock";

/// How many locks a load makes for its copy before it gives up: another
/// load's clearing may take a lock in the moment between its file being
/// made and taken. A name whose lock or copy is already there is passed
/// over and not counted.
const TRIES: usize = 8;

/// Whether `name` is a copy's, as [`COPY_NAMES`] says.
fn copy_name(name: &str) -> bool {
    COPY_NAMES.iter().any(|(prefix, numbers)| {
        name.strip_prefix(prefix).is_some_and(|rest| {
            let parts: Vec<&str> = rest.split('-').collect();
            parts.len() == *numbers
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })
    })
}

/// Whether the open `file` is the one at `path`, which is no link.
fn same_file(file: &File, path: &Path) -> bool {
    match (file.metadata(), std::fs::symlink_metadata(path)) {
        (Ok(a), Ok(b)) => a.is_file() && b.is_file() && a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

/// Open the lock at `path` to take it, as the clearing does: a link put in
/// its place since it was looked at is not followed, and a pipe is opened
/// at once, with nothing to wait on. [`same_file`] then sees that what was
/// opened is the file at its name.
fn open_lock(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

/// Clear the copies in root's `folder` no command holds, and their locks:
/// each whose lock this takes at once. A lock or a copy that is not a file
/// or a folder of the folder's owner is left, and so is a copy with no lock
/// beside it, which a release before this one may still hold.
fn clear_stale(folder: &Path) {
    let Ok(owner) = std::fs::symlink_metadata(folder).map(|m| m.uid()) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(copy) = name
            .to_str()
            .and_then(|n| n.strip_suffix(LOCK))
            .filter(|c| copy_name(c))
        else {
            continue;
        };
        let lock = folder.join(&name);
        match std::fs::symlink_metadata(&lock) {
            Ok(m) if m.is_file() && m.uid() == owner => {}
            _ => continue,
        }
        let Ok(file) = open_lock(&lock) else {
            continue;
        };
        // Taken, and still the file at its name: no command holds it.
        if file.try_lock().is_err() || !same_file(&file, &lock) {
            continue;
        }
        let at = folder.join(copy);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() && m.uid() == owner => {
                if std::fs::remove_dir_all(&at).is_err() {
                    continue;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => continue,
        }
        let _ = std::fs::remove_file(&lock);
        let _ = file.unlock();
    }
}

/// A name for a copy in root's `folder` and its lock, made and taken. A
/// lock already at a name is never taken away, though a process of this
/// one's number left it: another load's clearing may hold it, past its
/// checks, and would clear the copy made under it. Nor is a copy, or
/// anything else, already at a name with no lock beside it: a release
/// before this one left it, and it stays as it is. The next name is tried.
/// Only this process makes names of its number, each once, so nothing
/// comes to be at a name found free but what this load makes there.
fn held(folder: &Path) -> Result<Held, String> {
    let mut tries = 0;
    while tries < TRIES {
        let n = COPIES.fetch_add(1, Ordering::Relaxed);
        let name = format!("settings-read-{}-{n}", std::process::id());
        let copy = folder.join(&name);
        match std::fs::symlink_metadata(&copy) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", copy.display())),
            Ok(_) => continue,
        }
        let lock = folder.join(format!("{name}{LOCK}"));
        let file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&lock)
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", lock.display())),
        };
        tries += 1;
        let held = Held {
            copy,
            made: false,
            lock,
            file,
        };
        if held.file.try_lock().is_ok() && same_file(&held.file, &held.lock) {
            return Ok(held);
        }
    }
    Err(format!(
        "{}: no copy's lock could be taken",
        folder.display()
    ))
}

/// The settings under `repo` on the host `l`, as [`settings::load`] reads
/// them, from root's own copy when the command runs as root.
pub fn load_settings(l: &Layout, repo: &Path) -> Result<Loaded, Problems> {
    loaded(l, repo, settings::load)
}

/// The same, as [`settings::load_each`] reads them: a factory with a
/// problem refused, the rest kept.
pub fn load_settings_each(l: &Layout, repo: &Path) -> Result<Loaded, Problems> {
    loaded(l, repo, settings::load_each)
}

/// The effective user of the process `status` (`/proc/self/status`)
/// describes, when it names one.
pub fn effective_uid(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|u| u.split_whitespace().nth(1))
        .and_then(|u| u.parse().ok())
}

/// A name for each copy this process makes, so two loads never share one.
static COPIES: AtomicUsize = AtomicUsize::new(0);

fn loaded(
    l: &Layout,
    repo: &Path,
    read: fn(&Path) -> Result<Settings, Problems>,
) -> Result<Loaded, Problems> {
    let copy = if as_root(l) {
        let folder = l.upgrade();
        super::root_only(&folder).map_err(|e| Problems(vec![e]))?;
        clear_stale(&folder);
        let mut copy = held(&folder).map_err(|e| Problems(vec![e]))?;
        // Nothing was at the name: what comes to be there is this load's.
        copy.made = true;
        settings::copy(repo, &copy.copy, false).map_err(|e| Problems(vec![e]))?;
        Some(copy)
    } else {
        None
    };
    let settings = read(copy.as_ref().map_or(repo, |c| &c.copy))?;
    Ok(Loaded {
        settings,
        checkout: repo.to_owned(),
        copy,
    })
}

/// Whether the command loads as root: its effective user is root, or the
/// owner of the folder the host `l` is put under. One that cannot be told
/// is taken as root, whose copy then needs root's folder.
pub(crate) fn as_root(l: &Layout) -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let Some(me) = effective_uid(&status) else {
        return true;
    };
    me == 0 || std::fs::metadata(&l.root).is_ok_and(|m| m.uid() == me)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_effective_user_is_the_second_of_the_uid_line() {
        let status = "Name:\tindustry\nUid:\t1000\t0\t0\t0\nGid:\t1000\n";
        assert_eq!(effective_uid(status), Some(0));
        assert_eq!(effective_uid("Uid:\t0\t1000\t1000\t1000\n"), Some(1000));
        assert_eq!(effective_uid("Name:\tx\n"), None);
    }

    /// A lock swapped for a link is not followed, and one swapped for a
    /// pipe is opened at once, with nothing to wait on, and then refused.
    #[test]
    fn a_lock_is_opened_with_no_link_followed_and_no_wait_on_a_pipe() {
        let root = std::env::temp_dir().join(format!("industry-open-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("settings-read-1-0.lock");
        std::fs::write(&file, "").unwrap();
        assert!(open_lock(&file).is_ok_and(|f| same_file(&f, &file)));
        let link = root.join("settings-read-2-0.lock");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(open_lock(&link).is_err(), "a link was followed");
        let pipe = root.join("settings-read-3-0.lock");
        let made = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap();
        assert!(made.success());
        let (tx, rx) = std::sync::mpsc::channel();
        let at = pipe.clone();
        std::thread::spawn(move || {
            let _ = tx.send(open_lock(&at).map(|f| same_file(&f, &at)));
        });
        let opened = rx.recv_timeout(std::time::Duration::from_secs(5));
        if opened.is_err() {
            // Let the open waiting on the pipe go, so the test can end.
            let _ = std::fs::OpenOptions::new().write(true).open(&pipe);
        }
        let _ = std::fs::remove_dir_all(&root);
        let same = opened.expect("the open waited on a pipe");
        assert!(!same.unwrap_or(false), "a pipe was taken as the lock");
    }

    #[test]
    fn a_host_under_a_folder_of_anothers_is_not_loaded_as_root() {
        // `/` is root's; the tests do not run as root.
        let me = effective_uid(&std::fs::read_to_string("/proc/self/status").unwrap());
        assert_eq!(as_root(&Layout::system()), me == Some(0));
    }
}
