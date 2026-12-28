//! The one way this workspace takes a lock on a file: an `flock`. By
//! default it is refused rather than queued, as the loop, the archive, the
//! history, the millwright and om take theirs
//! ([`lock_as`]); a [`Lock`] says otherwise where a caller needs it to.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::Duration;

use crate::clock;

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

impl Held {
    /// Whether the file at `path` is the one that is locked. It is not where
    /// somebody removed it, or put another in its place, after it was opened:
    /// the next one locks that, and both would hold the lock.
    pub fn is_at(&self, path: &Path) -> bool {
        let of = |about: fs::Metadata| (about.dev(), about.ino());
        let there = fs::symlink_metadata(path).map(of);
        matches!((self.0.metadata().map(of), there), (Ok(own), Ok(there)) if own == there)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Take the lock `name` in `dir`. It lasts as long as the returned value
/// lives.
pub fn lock_as(dir: &Path, name: &str) -> Result<Held, Locked> {
    Lock::new().take(&dir.join(name))
}

/// How a lock is taken. [`Lock::new`] is what [`lock_as`] does: the lock
/// file made at the default mode (0666, less the umask), a link at its path
/// followed, and a held lock refused at once.
#[derive(Debug, Clone, Copy)]
pub struct Lock {
    mode: u32,
    refuse_links: bool,
    may_only_read: bool,
    wait: Option<Wait>,
}

/// How long a held lock is waited for, and the pause between two tries.
#[derive(Debug, Clone, Copy)]
struct Wait {
    bound: Duration,
    step: Duration,
}

impl Default for Lock {
    fn default() -> Lock {
        Lock::new()
    }
}

/// What a lock file says of the run that took it last, for a line that names
/// the holder. Empty where nobody wrote one.
pub fn holder(path: &str) -> String {
    let said = fs::read_to_string(path).unwrap_or_default();
    said.trim().to_owned()
}

/// Whether a process has the lock on the file at `path`, by the kernel's own
/// list. This takes no lock, not for a moment, so a run that begins now is not
/// refused for it. False where the file is not there or the list does not read.
pub fn is_held(path: &Path) -> bool {
    let Ok(file) = fs::symlink_metadata(path) else {
        return false;
    };
    let (major, minor) = (libc::major(file.dev()), libc::minor(file.dev()));
    let at = format!("{major:02x}:{minor:02x}:{}", file.ino());
    let locks = fs::read_to_string("/proc/locks").unwrap_or_default();
    locks.lines().any(|lock| {
        let has = |what: &str| lock.split_whitespace().any(|word| word == what);
        has("FLOCK") && has(&at)
    })
}

impl Lock {
    /// The lock [`lock_as`] takes.
    pub const fn new() -> Lock {
        Lock {
            mode: 0o666,
            refuse_links: false,
            may_only_read: false,
            wait: None,
        }
    }

    /// The lock file, when this makes it, at `mode` (less the umask). A
    /// lock file that is there keeps its mode.
    pub const fn mode(self, mode: u32) -> Lock {
        Lock { mode, ..self }
    }

    /// Refuse a lock path that is a symbolic link, a folder or anything but
    /// a file, as `Locked::Failed`, rather than follow or open it.
    pub const fn refuse_links(self) -> Lock {
        Lock {
            refuse_links: true,
            ..self
        }
    }

    /// Take the lock on a file that this user may read and not write, too.
    pub const fn may_only_read(self) -> Lock {
        Lock {
            may_only_read: true,
            ..self
        }
    }

    /// Wait for a held lock: try again every `step` until `bound` has
    /// passed since the first try, then answer `Locked::Held`. A bound of
    /// zero tries once.
    pub const fn wait(self, bound: Duration, step: Duration) -> Lock {
        Lock {
            wait: Some(Wait { bound, step }),
            ..self
        }
    }

    /// [`Lock::take`], its folder made and the file written with who holds it
    /// now, `who` and this process, for [`holder`].
    pub fn take_as(&self, path: &Path, who: &str) -> Result<Held, Locked> {
        let failed = |e: std::io::Error| Locked::Failed(format!("{}: {e}", path.display()));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(failed)?;
        }
        let held = self.take(path)?;
        let holder = format!("{who}, process {}\n", std::process::id());
        fs::write(path, holder).map_err(failed)?;
        Ok(held)
    }

    /// Take the lock on the file at `path`. It lasts as long as the
    /// returned value lives.
    pub fn take(&self, path: &Path) -> Result<Held, Locked> {
        let failed = |e: std::io::Error| Locked::Failed(format!("{}: {e}", path.display()));
        if self.refuse_links {
            match fs::symlink_metadata(path) {
                Ok(m) if m.is_file() => {}
                Ok(_) => {
                    return Err(Locked::Failed(format!("{}: not a file", path.display())));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(failed(e)),
            }
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(self.mode)
            .open(path)
            .or_else(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied if self.may_only_read => File::open(path),
                _ => Err(e),
            })
            .map_err(failed)?;
        let started = clock::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Held(file)),
                Err(TryLockError::WouldBlock) => match self.wait {
                    Some(w) if clock::now().saturating_sub(started) < w.bound => {
                        clock::sleep(w.step)
                    }
                    _ => return Err(Locked::Held(path.display().to_string())),
                },
                Err(TryLockError::Error(e)) => return Err(failed(e)),
            }
        }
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

#[cfg(test)]
mod place_tests {
    use super::*;

    #[test]
    fn a_lock_knows_whether_its_file_is_still_there() {
        let dir = testing::TestDir::new("industry-held");
        let path = dir.join("x.lock");
        let held = lock_as(&dir, "x.lock").unwrap();
        assert!(held.is_at(&path));
        fs::remove_file(&path).unwrap();
        assert!(!held.is_at(&path));
        fs::write(&path, "").unwrap();
        assert!(!held.is_at(&path));
    }
}

/// The options of [`Lock`], each against what [`lock_as`] does. None waits
/// out a real time: a wait that is meant to give up has a bound of zero, and
/// one that is meant to end in the lock has a bound no test reaches.
#[cfg(test)]
mod options_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc;

    /// A step no test may wait out: a test that slept it would hang.
    const NEVER: Duration = Duration::from_secs(3600);

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn lock_as_makes_its_file_at_the_default_mode() {
        let dir = testing::TestDir::new("files-lock-mode");
        let _held = lock_as(&dir, "x.lock").unwrap();
        // A file made with no mode asked for, under the same umask.
        drop(File::create(dir.join("plain")).unwrap());
        assert_eq!(mode_of(&dir.join("x.lock")), mode_of(&dir.join("plain")));
    }

    #[test]
    fn a_lock_with_a_mode_makes_its_file_at_that_mode() {
        let dir = testing::TestDir::new("files-lock-0600");
        let _held = Lock::new().mode(0o600).take(&dir.join("x.lock")).unwrap();
        assert_eq!(mode_of(&dir.join("x.lock")), 0o600);
    }

    /// Only a lock that says so is taken on a file that may only be read, and
    /// it keeps others out as any does. (Root may write any file.)
    #[test]
    fn a_file_that_may_only_be_read_is_locked_where_the_lock_says_so() {
        let dir = testing::TestDir::new("files-lock-read");
        let path = dir.join("x.lock");
        fs::write(&path, "").unwrap();
        let mode = |m| fs::set_permissions(&path, fs::Permissions::from_mode(m)).unwrap();
        mode(0o444);
        if OpenOptions::new().write(true).open(&path).is_err() {
            assert!(matches!(Lock::new().take(&path), Err(Locked::Failed(_))));
        }
        let held = Lock::new().may_only_read().take(&path);
        assert!(held.is_ok(), "{held:?}");
        let second = Lock::new().may_only_read().take(&path);
        assert!(matches!(second, Err(Locked::Held(_))), "{second:?}");
        drop(held);
        mode(0o000);
        if File::open(&path).is_err() {
            let unread = Lock::new().may_only_read().take(&path);
            assert!(matches!(unread, Err(Locked::Failed(_))), "{unread:?}");
        }
    }

    #[test]
    fn a_held_lock_is_refused_at_once_with_no_wait() {
        let dir = testing::TestDir::new("files-lock-refused");
        let path = dir.join("x.lock");
        let _held = Lock::new().take(&path).unwrap();
        assert!(
            matches!(Lock::new().take(&path), Err(Locked::Held(p)) if p == path.display().to_string())
        );
    }

    #[test]
    fn a_wait_of_zero_tries_once_and_answers_held() {
        let dir = testing::TestDir::new("files-lock-zero");
        let path = dir.join("x.lock");
        let _held = lock_as(&dir, "x.lock").unwrap();
        let lock = Lock::new().wait(Duration::ZERO, NEVER);
        assert!(matches!(lock.take(&path), Err(Locked::Held(_))));
    }

    #[test]
    fn a_free_lock_is_taken_at_once_by_a_waiting_lock() {
        let dir = testing::TestDir::new("files-lock-free");
        let lock = Lock::new().wait(NEVER, NEVER);
        assert!(lock.take(&dir.join("x.lock")).is_ok());
    }

    /// The holder lets go on another thread while this one may already be
    /// waiting; whichever comes first, the wait ends in the lock, well
    /// inside its bound.
    #[test]
    fn a_waiting_lock_is_taken_once_the_holder_lets_go() {
        let dir = testing::TestDir::new("files-lock-wait");
        let path = dir.join("x.lock");
        let held = lock_as(&dir, "x.lock").unwrap();
        let (go, gone) = mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            gone.recv().unwrap();
            drop(held);
        });
        go.send(()).unwrap();
        let taken = Lock::new()
            .wait(NEVER, Duration::from_millis(1))
            .take(&path);
        assert!(taken.is_ok(), "{taken:?}");
        holder.join().unwrap();
    }

    #[test]
    fn a_look_at_a_lock_says_whether_it_is_held_and_makes_no_file() {
        let dir = testing::TestDir::new("files-lock-look");
        let path = dir.join("x.lock");
        assert!(!is_held(&path));
        assert!(!path.exists(), "the look made it");
        let held = Lock::new().take(&path).unwrap();
        assert!(is_held(&path));
        assert!(!is_held(&dir.join("y.lock")));
        drop(held);
        assert!(path.exists() && !is_held(&path));
    }

    /// The looks go on for as long as the lock is taken and let go, so one that
    /// took it for a moment would have a take refused.
    #[test]
    fn a_look_at_a_lock_never_has_it_refused() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let dir = testing::TestDir::new("files-lock-look-only");
        let path = dir.join("x.lock");
        drop(Lock::new().take(&path).unwrap());
        let (done, looks) = (AtomicBool::new(false), AtomicUsize::new(0));
        let refused = std::thread::scope(|s| {
            s.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    is_held(&path);
                    looks.fetch_add(1, Ordering::Relaxed);
                }
            });
            let mut refused = 0;
            while looks.load(Ordering::Relaxed) < 200 {
                refused += usize::from(Lock::new().take(&path).is_err());
            }
            done.store(true, Ordering::Relaxed);
            refused
        });
        assert_eq!(refused, 0, "a take was refused while another looked");
    }

    #[test]
    fn lock_as_follows_a_link_at_its_path() {
        let dir = testing::TestDir::new("files-lock-follows");
        std::os::unix::fs::symlink(dir.join("target"), dir.join("x.lock")).unwrap();
        let _held = lock_as(&dir, "x.lock").unwrap();
        assert!(dir.join("target").is_file(), "the link was followed");
    }

    #[test]
    fn a_lock_that_refuses_links_refuses_a_link_or_a_folder_and_makes_nothing() {
        let dir = testing::TestDir::new("files-lock-links");
        let lock = Lock::new().refuse_links();
        std::os::unix::fs::symlink(dir.join("target"), dir.join("x.lock")).unwrap();
        assert!(matches!(
            lock.take(&dir.join("x.lock")),
            Err(Locked::Failed(_))
        ));
        assert!(!dir.join("target").exists(), "the link was not followed");
        fs::create_dir(dir.join("d.lock")).unwrap();
        assert!(matches!(
            lock.take(&dir.join("d.lock")),
            Err(Locked::Failed(_))
        ));
        // A plain file, or none, is a lock as before.
        assert!(lock.take(&dir.join("y.lock")).is_ok());
        assert!(lock.take(&dir.join("y.lock")).is_ok(), "let go on drop");
    }
}
