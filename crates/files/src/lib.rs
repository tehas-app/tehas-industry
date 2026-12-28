//! The one way this workspace takes a lock on a file and replaces a file
//! whole. settings re-exports both at its root, so its callers name
//! `settings::lock_as` and `settings::write_atomic`; the GitHub adapter,
//! which may not depend on settings, names them here.
//!
//! The two callers differ in what they want: settings refuses a held lock at
//! once and makes its lock file at the default mode, while the adapter's
//! ledger waits for a held lock up to a bound, makes its lock file 0600 and
//! refuses a lock path that is a link. Each difference is a named option of
//! [`Lock`], never a change to what [`lock_as`] does.
//!
//! The temporary folders that a killed run left are cleared here too
//! ([`clear_left`]), for each crate that makes some.

mod atomic;
mod clock;
mod folders;
mod left;
mod lock;

pub use atomic::{TRIES, write_atomic, write_atomic_counted, write_atomic_owned};
#[cfg(any(test, feature = "fakes"))]
pub use clock::paused;
pub use folders::make_open_folders;
pub use left::{clear_left, clear_left_in, effective_uid, hold_folder};
pub use lock::{Held, Lock, Locked, holder, is_held, lock_as};
