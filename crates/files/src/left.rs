//! The temporary folders of runs that were killed: each maker holds a lock
//! on its folder while it lives ([`hold_folder`]), and the next run of the
//! commands that make them removes what no run holds ([`clear_left`]).

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// The folder at `dir`, opened to lock it, with no link followed.
fn open(dir: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir)
}

/// The lock of the temporary folder `dir`, held as long as the file is
/// kept, so that [`clear_left`] of another run leaves the folder. None where
/// it can't be had: the process id in the folder's name still holds it.
pub fn hold_folder(dir: &Path) -> Option<File> {
    open(dir).ok().filter(|f| f.try_lock().is_ok())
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

/// Remove the temporary folders that an earlier run of this user left, as a
/// killed run does, and say so. `pid_of` gives the process id in a name its
/// maker gives, and None for every other name. Nothing here stops the
/// command: what cannot be removed is said and stays.
pub fn clear_left(pid_of: impl Fn(&str) -> Option<u32>, say: &mut impl FnMut(&str)) {
    let me = std::fs::read_to_string("/proc/self/status")
        .ok()
        .as_deref()
        .and_then(effective_uid);
    clear_left_in(&std::env::temp_dir(), me, pid_of, say);
}

/// [`clear_left`] in the folder `tmp` for the user `me`, None where `/proc`
/// does not say who that is: it tells of no process then either.
///
/// Anybody may make names in `tmp`, so only a real folder of `me` goes. It
/// goes once its process is gone and its lock is free. The id alone holds
/// the folder of a run that has not locked it yet; the lock alone holds that
/// of a run in another pid namespace, whose id says nothing here. Where runs
/// share `tmp` and the user but not the pid namespace, only the lock keeps
/// the folder of one that lives. An id that another program has been given
/// since keeps the folder too: the safe side.
pub fn clear_left_in(
    tmp: &Path,
    me: Option<u32>,
    pid_of: impl Fn(&str) -> Option<u32>,
    say: &mut impl FnMut(&str),
) {
    // Anybody may have made the names: nothing in them acts on a terminal.
    let mut say = |line: String| say(&line.escape_default().to_string());
    let shown = tmp.display();
    let unread = |e: &dyn std::fmt::Display| {
        format!("{shown}: not looked through for temporary folders of earlier runs: {e}")
    };
    let Some(me) = me else {
        return say(unread(&"/proc does not say who runs this"));
    };
    let entries = match std::fs::read_dir(tmp) {
        Ok(entries) => entries,
        Err(e) => return say(unread(&e)),
    };
    let mut gone = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((name, pid)) = name.to_str().and_then(|n| Some((n, pid_of(n)?))) else {
            continue;
        };
        let at = entry.path();
        let ours = std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir() && m.uid() == me);
        // Only a clear no is one: any other error may be a process.
        let ended = matches!(Path::new(&format!("/proc/{pid}")).try_exists(), Ok(false));
        if !ours || !ended {
            continue;
        }
        let removed = open(&at).and_then(|lock| match lock.try_lock() {
            Ok(()) => std::fs::remove_dir_all(&at).map(|()| true),
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(e)) => Err(e),
        });
        match removed {
            Ok(true) => gone.push(name.to_owned()),
            Ok(false) => {}
            // Another run removed it meanwhile.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => say(format!(
                "{}: a temporary folder that an earlier run left stays: {e}",
                at.display()
            )),
        }
    }
    if !gone.is_empty() {
        gone.sort();
        say(format!(
            "removed from {shown} the temporary folders that an earlier run left: {}",
            gone.join(", ")
        ));
    }
}
