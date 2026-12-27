//! Why the store did not do what it was asked.

use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::ErrorCode;
use tehas_ports::WorkOrderId;

use crate::id::Prefix;
use crate::rules::State;

/// Why the store did not do what it was asked. Nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// No store is there. A person makes one on purpose: a store made again
    /// by itself would count from 1 again and give a number twice.
    NotMade {
        /// Where it was looked for.
        path: PathBuf,
    },
    /// A store is there already.
    Exists {
        /// The store.
        path: PathBuf,
    },
    /// The file is not a store of work orders. It was left as it is.
    NotOurs {
        /// The file.
        path: PathBuf,
    },
    /// A newer program made the store. It was left as it is.
    Newer {
        /// The store.
        path: PathBuf,
        /// Its version.
        found: i64,
        /// The newest version this program knows.
        known: i64,
    },
    /// The store holds work orders under another prefix.
    PrefixChanged {
        /// The prefix the work orders have.
        kept: Prefix,
        /// The one that was asked for.
        asked: Prefix,
    },
    /// No work order has this id.
    Unknown(WorkOrderId),
    /// The object was named by its key alone, and the key does not say which
    /// object it is: more than one has it, or one had it and left it.
    Ambiguous {
        /// The key.
        display_key: String,
        /// The work orders that hold such an object.
        work_orders: Vec<WorkOrderId>,
    },
    /// Another work order holds the object.
    HeldBy {
        /// That work order.
        holder: WorkOrderId,
    },
    /// The object moved to one that has a work order of its own. Whether the
    /// two are one is a person's to say, with a merge.
    Apart {
        /// The work order of the object that moved.
        old: WorkOrderId,
        /// The one that holds what it became.
        new: WorkOrderId,
    },
    /// No work order holds the object.
    NotHeld {
        /// The object's key.
        display_key: String,
    },
    /// The object defined this work order, and stays with it.
    OriginStays(WorkOrderId),
    /// The work order's state does not allow it.
    State {
        /// The work order.
        id: WorkOrderId,
        /// Its state.
        is: State,
    },
    /// The first work order has the second one above or below it already.
    Related(WorkOrderId, WorkOrderId),
    /// The work order cannot be its own parent, nor be merged into itself.
    Itself(WorkOrderId),
    /// The merges of this work order lead nowhere: the file is damaged.
    Damaged(WorkOrderId),
    /// A value that cannot be kept, by its name.
    BadValue(&'static str),
    /// A store made from a copy would give a number of the copy again.
    LowFirst {
        /// The copy's own next number, which is the lowest one it may get.
        next: u64,
    },
    /// The system gave no random bytes for an id.
    NoRandom,
    /// Another program held the store for too long.
    Busy {
        /// The store.
        path: PathBuf,
    },
    /// SQLite refused, in its own words.
    Sql {
        /// The store.
        path: PathBuf,
        /// What it said.
        text: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotMade { path } => {
                write!(f, "{}: no store of work orders is there", path.display())
            }
            Error::Exists { path } => {
                write!(f, "{}: a store is there already", path.display())
            }
            Error::NotOurs { path } => {
                write!(f, "{}: not a store of work orders", path.display())
            }
            Error::Newer { path, found, known } => write!(
                f,
                "{}: made by a newer program, version {found}; this one knows {known}",
                path.display()
            ),
            Error::PrefixChanged { kept, asked } => write!(
                f,
                "the work orders have the prefix {kept}, and it cannot become {asked}"
            ),
            Error::Unknown(id) => write!(f, "no work order has the id {}", id.as_str()),
            Error::Ambiguous {
                display_key,
                work_orders,
            } => {
                write!(f, "{display_key} alone does not say which object it is:")?;
                work_orders
                    .iter()
                    .try_for_each(|id| write!(f, " {}", id.as_str()))
            }
            Error::HeldBy { holder } => {
                write!(f, "the work order {} holds the object", holder.as_str())
            }
            Error::Apart { old, new } => write!(
                f,
                "the object moved from the work order {} to {}, and only a person can join them",
                old.as_str(),
                new.as_str()
            ),
            Error::NotHeld { display_key } => write!(f, "no work order holds {display_key}"),
            Error::OriginStays(id) => {
                write!(f, "the object defined the work order {}", id.as_str())
            }
            Error::State { id, is } => write!(f, "the work order {} is {is}", id.as_str()),
            Error::Related(id, other) => write!(
                f,
                "the work orders {} and {} are parent and part already",
                id.as_str(),
                other.as_str()
            ),
            Error::Itself(id) => {
                write!(f, "the work order {} was named twice", id.as_str())
            }
            Error::Damaged(id) => write!(
                f,
                "the work order {} was merged, and into none that is there",
                id.as_str()
            ),
            Error::BadValue(what) => write!(f, "not a valid {what}"),
            Error::LowFirst { next } => {
                write!(
                    f,
                    "the first number may not be below the copy's next, {next}"
                )
            }
            Error::NoRandom => f.write_str("the system gave no random bytes"),
            Error::Busy { path } => {
                write!(f, "{}: another program holds the store", path.display())
            }
            Error::Sql { path, text } => write!(f, "{}: {text}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

/// Why a step inside a transaction stopped: SQLite's error, which does not
/// name the file yet, or an answer of the store's own.
#[derive(Debug)]
pub(crate) enum Stop {
    Sql(rusqlite::Error),
    Answer(Error),
}

impl From<rusqlite::Error> for Stop {
    fn from(e: rusqlite::Error) -> Stop {
        Stop::Sql(e)
    }
}

impl From<Error> for Stop {
    fn from(e: Error) -> Stop {
        Stop::Answer(e)
    }
}

impl Stop {
    /// Whether another program holds the lock.
    pub(crate) fn is_busy(&self) -> bool {
        let Stop::Sql(e) = self else { return false };
        matches!(
            e.sqlite_error_code(),
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
        )
    }

    /// The error a caller sees, for the store at `path`.
    pub(crate) fn at(self, path: &Path) -> Error {
        let path = path.to_owned();
        if self.is_busy() {
            return Error::Busy { path };
        }
        match self {
            Stop::Answer(e) => e,
            Stop::Sql(e) if e.sqlite_error_code() == Some(ErrorCode::NotADatabase) => {
                Error::NotOurs { path }
            }
            Stop::Sql(e) => Error::Sql {
                path,
                text: e.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::ffi;

    use super::*;

    #[test]
    fn a_lock_and_a_foreign_file_have_errors_of_their_own() {
        let path = Path::new("/w.db");
        let of = |code| {
            let e = rusqlite::Error::SqliteFailure(ffi::Error::new(code), None);
            Stop::from(e).at(path)
        };
        let path = path.to_owned();
        assert_eq!(of(ffi::SQLITE_BUSY), Error::Busy { path: path.clone() });
        assert_eq!(of(ffi::SQLITE_NOTADB), Error::NotOurs { path });
        assert!(matches!(of(ffi::SQLITE_FULL), Error::Sql { .. }));
    }
}
