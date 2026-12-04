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
//! Who counts as root is the seam the tests use: the process's effective
//! user is root, or is the owner of the folder the host is put under
//! ([`Layout::root`]), which on the host is root too.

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
        self.copy.as_ref().map_or(&self.checkout, |c| &c.0)
    }
}

/// Root's copy of the settings, taken away when it is dropped, also when
/// it stopped half made.
#[derive(Debug)]
struct Held(PathBuf);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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
        let n = COPIES.fetch_add(1, Ordering::Relaxed);
        let copy = Held(folder.join(format!("settings-read-{}-{n}", std::process::id())));
        // One left by a process of the same number that did not finish.
        let _ = std::fs::remove_dir_all(&copy.0);
        settings::copy(repo, &copy.0, false).map_err(|e| Problems(vec![e]))?;
        Some(copy)
    } else {
        None
    };
    let settings = read(copy.as_ref().map_or(repo, |c| &c.0))?;
    Ok(Loaded {
        settings,
        checkout: repo.to_owned(),
        copy,
    })
}

/// Whether the command loads as root: its effective user is root, or the
/// owner of the folder the host `l` is put under. One that cannot be told
/// is taken as root, whose copy then needs root's folder.
fn as_root(l: &Layout) -> bool {
    use std::os::unix::fs::MetadataExt;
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

    #[test]
    fn a_host_under_a_folder_of_anothers_is_not_loaded_as_root() {
        // `/` is root's; the tests do not run as root.
        let me = effective_uid(&std::fs::read_to_string("/proc/self/status").unwrap());
        assert_eq!(as_root(&Layout::system()), me == Some(0));
    }
}
