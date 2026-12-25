//! Millwright's activity for the landing page: what it did to each
//! factory's tickets, as it logged it with `mw-mem act` (a label, a body
//! edit, a block, a comment, a decision), read from its memory. The chat's
//! own lines are not here: talk is not an action.
//!
//! This is the read: it touches the file. The panel is the Interface's,
//! drawn from what this keeps.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags, params};

use crate::failure::{Failure, FailureKind, ReadError};

/// How many actions each view shows: the whole industry's and each
/// factory's.
pub const LATEST: u32 = 20;

/// Verbs that log no change to a ticket: a pass's own notes and its
/// checks that found nothing to do. The panel leaves them out, so it reads
/// as what millwright did, not what it looked at.
pub const NOT_ACTIONS: [&str; 7] = ["note", "check", "checked", "ok", "pass", "idle", "nothing"];

/// One action millwright logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    /// Its row in the memory, which orders actions logged in one second.
    pub seq: i64,
    /// When, in seconds since the epoch.
    pub at: i64,
    pub factory: String,
    /// 0 when the action was on the factory, not on one ticket.
    pub issue: u64,
    pub verb: String,
    /// Why and what, in millwright's words.
    pub detail: String,
}

/// The memory under `home`, where `mw-mem` keeps it without `MW_MEMORY`:
/// the workshop's own, where the agent's unit names none (serve's
/// `--memory`).
pub fn memory_path(home: &Path) -> PathBuf {
    home.join(".local/share/millwright/memory.db")
}

/// The last `LATEST` actions of each of `factories` in the memory at `path`.
/// A memory that is not there yet, or has no actions table yet, has no
/// actions. Factories not in `factories` are left out: a factory's sessions
/// have a memory of their own, but one that somebody keeps by hand serves every
/// factory they worked on.
///
/// The memory is the agent sessions' file, in a folder of the agent's: a
/// link in its place is an error and is never followed, so it reads no
/// file of the workshop's as the memory.
pub fn read(path: &Path, factories: &BTreeSet<String>) -> Result<Vec<Act>, ReadError> {
    let other = |why| Err(ReadError::new(FailureKind::Other, why));
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return other(format!("{}: {e}", path.display())),
        Ok(m) if !m.file_type().is_file() => {
            return other(format!("{}: not a plain file", path.display()));
        }
        Ok(_) => {}
    }
    let err = |e: rusqlite::Error| ReadError::new(kind(&e), format!("{}: {e}", path.display()));
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(err)?;
    // mw-mem writes while the page reads; it waits 5 s for a lock too.
    db.busy_timeout(Duration::from_secs(5)).map_err(err)?;
    let tables: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'actions'",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    if tables == 0 {
        return Ok(Vec::new());
    }
    // `at` is mw-mem's ISO time in UTC; a row whose time does not read is
    // left out rather than shown at the epoch.
    let mut q = db
        .prepare(&format!(
            "SELECT rowid, CAST(strftime('%s', at) AS INTEGER) AS t, factory, issue, verb, detail
             FROM actions WHERE factory = ?1 AND t IS NOT NULL AND lower(verb) NOT IN ({})
             ORDER BY t DESC, rowid DESC LIMIT ?2",
            NOT_ACTIONS.map(|v| format!("'{v}'")).join(", ")
        ))
        .map_err(err)?;
    let mut out = Vec::new();
    for f in factories {
        let rows = q
            .query_map(params![f, LATEST], |r| {
                Ok(Act {
                    seq: r.get(0)?,
                    at: r.get(1)?,
                    factory: r.get(2)?,
                    issue: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
                    verb: r.get(4)?,
                    detail: r.get(5)?,
                })
            })
            .map_err(err)?;
        for row in rows {
            out.push(row.map_err(err)?);
        }
    }
    Ok(out)
}

/// What SQLite's `e` was, for the page.
fn kind(e: &rusqlite::Error) -> FailureKind {
    use rusqlite::Error;
    match e {
        Error::SqliteFailure(e, _) => match e.code {
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => FailureKind::Locked,
            ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase => FailureKind::Unreadable,
            _ => FailureKind::Other,
        },
        // The queries are fixed, so one that does not fit met an actions
        // table of another form. The rest are a value of another type than
        // its column's, or text that is none.
        Error::SqlInputError { .. }
        | Error::InvalidColumnType(..)
        | Error::FromSqlConversionFailure(..)
        | Error::IntegralValueOutOfRange(..)
        | Error::Utf8Error(..) => FailureKind::Unreadable,
        _ => FailureKind::Other,
    }
}

/// Whether `a` changed something, and so belongs on the panel.
pub fn is_action(a: &Act) -> bool {
    !NOT_ACTIONS.contains(&a.verb.to_lowercase().as_str())
}

/// What the page has of the memory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The last read that worked, and when, by the server's clock; None
    /// before the first.
    pub last: Option<(Vec<Act>, i64)>,
    /// The last read, when it failed. The last good one stays.
    pub failed: Option<Failure>,
}
