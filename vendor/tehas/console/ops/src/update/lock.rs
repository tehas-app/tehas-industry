//! state/update.lock, held for the whole of `console update run`.
//!
//! install.sh of any version takes the lock only as a descriptor it inherited,
//! named by TEHAS_UPDATE_LOCK_FD, so the held descriptor has to reach it across
//! exec. Rust opens every file close-on-exec; rustix's safe `fcntl_setfd` clears
//! that for the spawn of install.sh alone and sets it again after. Any other
//! child is started with the flag set, so one that outlives the run does not
//! keep the lock. The descriptor is 7 or the first free one above it, the number
//! the script that held the lock before used.

use super::tell;
use rustix::io::{fcntl_dupfd_cloexec, fcntl_getfd, fcntl_setfd, FdFlags};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};
use tehas_core::home::{Home, State};

/// The descriptor the lock is held on, at least.
const FD: i32 = 7;

const POLL: Duration = Duration::from_millis(50);

/// How long a lock that was let go may still look held.
const LET_GO: Duration = Duration::from_millis(500);

pub(crate) struct Held(File);

impl Held {
    /// The lock under `home`, waited for up to `wait` seconds. Err is the status:
    /// 1, with the line said.
    pub fn take(home: &Path, wait: u64) -> Result<Held, u8> {
        let file = Home::new(home).state(State::UpdateLock);
        let opened = fs::create_dir_all(Home::new(home).state_dir())
            .and_then(|()| OpenOptions::new().create(true).append(true).open(&file))
            .and_then(|f| fcntl_dupfd_cloexec(&f, FD).map_err(io::Error::from))
            .map(File::from);
        let Ok(lock) = opened else {
            tell(&format!(
                "tehas update: cannot open {}; nothing was changed",
                file.display()
            ));
            return Err(1);
        };
        let until = Instant::now() + Duration::from_secs(wait);
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(Held(lock)),
                Err(TryLockError::WouldBlock) if Instant::now() < until => sleep(POLL),
                Err(TryLockError::WouldBlock) => {
                    tell(&format!(
                        "tehas update: another update is running ({}), still held after {wait}s; nothing was changed",
                        file.display()
                    ));
                    return Err(1);
                }
                Err(TryLockError::Error(e)) => {
                    tell(&format!(
                        "tehas update: cannot lock {}: {e}; nothing was changed",
                        file.display()
                    ));
                    return Err(1);
                }
            }
        }
    }

    /// The lock under `home` if nobody holds it, with nothing said. Ok(None):
    /// an update, or another program that takes it, is running. One just let
    /// go can be held a moment more, by a child forked meanwhile until its
    /// exec, so it is asked for half a second.
    pub fn free(home: &Path) -> io::Result<Option<Held>> {
        fs::create_dir_all(Home::new(home).state_dir())?;
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .open(Home::new(home).state(State::UpdateLock))?;
        let until = Instant::now() + LET_GO;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(Some(Held(lock))),
                Err(TryLockError::WouldBlock) if Instant::now() < until => sleep(POLL),
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
    }

    pub fn fd(&self) -> i32 {
        self.0.as_raw_fd()
    }

    /// Whether the next program this process starts is given the descriptor.
    pub fn inherit(&self, yes: bool) -> io::Result<()> {
        let mut flags = fcntl_getfd(&self.0)?;
        flags.set(FdFlags::CLOEXEC, !yes);
        Ok(fcntl_setfd(&self.0, flags)?)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::dir;
    use super::*;

    fn cloexec(held: &Held) -> bool {
        fcntl_getfd(&held.0).unwrap().contains(FdFlags::CLOEXEC)
    }

    #[test]
    fn the_lock_is_held_at_7_or_above_and_closed_on_exec_until_asked() {
        let d = dir("lock-held");
        let held = Held::take(&d.0, 0).unwrap();
        assert!(held.fd() >= FD);
        assert!(cloexec(&held));
        held.inherit(true).unwrap();
        assert!(!cloexec(&held));
        held.inherit(false).unwrap();
        assert!(cloexec(&held));
    }

    #[test]
    fn a_held_lock_refuses_a_second_taker_after_its_wait() {
        let d = dir("lock-busy");
        let _first = Held::take(&d.0, 0).unwrap();
        let start = Instant::now();
        assert_eq!(Held::take(&d.0, 0).err(), Some(1));
        assert!(start.elapsed() < Duration::from_secs(60));
        let start = Instant::now();
        assert_eq!(Held::take(&d.0, 1).err(), Some(1));
        assert!(start.elapsed() >= Duration::from_secs(1));
    }

    #[test]
    fn a_lock_that_is_held_a_moment_more_is_taken_as_free() {
        let d = dir("lock-moment");
        let held = Held::free(&d.0).unwrap().unwrap();
        // As a forked child has it: another copy, closed a moment later.
        let copy = held.0.try_clone().unwrap();
        drop(held);
        let child = std::thread::spawn(move || {
            sleep(POLL * 2);
            drop(copy);
        });
        assert!(Held::free(&d.0).unwrap().is_some());
        child.join().unwrap();
    }

    #[test]
    fn a_free_lock_is_taken_and_a_held_one_is_told_soon() {
        let d = dir("lock-free");
        let held = Held::free(&d.0).unwrap().unwrap();
        assert!(Held::free(&d.0).unwrap().is_none());
        assert_eq!(Held::take(&d.0, 0).err(), Some(1));
        drop(held);
    }

    #[test]
    fn a_lock_let_go_is_taken_again() {
        let d = dir("lock-again");
        drop(Held::take(&d.0, 0).unwrap());
        // A child another test forks shares the dropped lock until it execs,
        // so the second take waits for the lock to come free.
        assert!(Held::take(&d.0, 10).is_ok());
    }

    #[test]
    fn a_home_where_no_state_can_be_made_is_refused() {
        let d = dir("lock-no-state");
        fs::write(Home::new(d.0.path()).state_dir(), "").unwrap();
        assert_eq!(Held::take(&d.0, 0).err(), Some(1));
    }
}
