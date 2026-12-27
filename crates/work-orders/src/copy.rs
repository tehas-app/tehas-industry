//! A copy of the store in one file, and a store made from such a copy. The
//! numbers live nowhere else, so a store that is lost comes back only so.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::num::NonZeroU64;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::error::{Error, Stop};
use crate::id::Prefix;
use crate::schema;

/// Writes the store of `db` to a new file at `to`, and waits for the disk.
pub(crate) fn write(db: &Connection, to: &Path) -> Result<(), Error> {
    let name = to.to_str().ok_or(Error::BadValue("path of a copy"))?;
    // SQLite would make the file for everybody to read. It writes to one that
    // is there only when that is empty.
    let mut new = OpenOptions::new();
    let file = new.write(true).create_new(true).mode(0o600).open(to);
    let file = file.map_err(|e| failed(to, &e))?;
    db.execute("VACUUM INTO ?1", [name])
        .map_err(|e| Stop::from(e).at(to))?;
    file.sync_all().map_err(|e| failed(to, &e))
}

/// Makes a store at `to` from the copy at `copy`, with `first` as its next
/// number.
pub(crate) fn restore(
    copy: &Path,
    to: &Path,
    prefix: &Prefix,
    first: NonZeroU64,
) -> Result<(), Error> {
    let from = schema::read(copy)?;
    let next = schema::next_short(&from).map_err(|e| e.at(copy))?;
    if first < next {
        return Err(Error::LowFirst { next: next.get() });
    }
    // The first three would be read as the new store's own.
    for left in ["-wal", "-shm", "-journal"] {
        let left = beside(to, left);
        if left.symlink_metadata().is_ok() {
            return Err(Error::Exists { path: left });
        }
    }
    let new = beside(to, ".new");
    write(&from, &new)?;
    let made = fill(&new, prefix, first).and_then(|()| put(&new, to));
    // It has its second name by now, or is of no use.
    let gone = std::fs::remove_file(&new).map_err(|e| failed(&new, &e));
    made.and(gone)?;
    let folder = to.parent().filter(|p| !p.as_os_str().is_empty());
    let folder = folder.unwrap_or(Path::new("."));
    let synced = File::open(folder).and_then(|folder| folder.sync_all());
    synced.map_err(|e| failed(folder, &e))
}

/// Makes the copy at `new` a store that goes on at `first`, in one file.
fn fill(new: &Path, prefix: &Prefix, first: NonZeroU64) -> Result<(), Error> {
    let first = i64::try_from(first.get()).map_err(|_| Error::BadValue("first number"))?;
    let db = schema::open(new, prefix)?;
    let set = || {
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.execute("UPDATE work_order_store SET next_short = ?1", [first])
    };
    set().map_err(|e| Stop::from(e).at(new))?;
    // The last connection writes what is beside the file into it.
    db.close().map_err(|(_, e)| Stop::from(e).at(new))?;
    let synced = File::open(new).and_then(|file| file.sync_all());
    synced.map_err(|e| failed(new, &e))
}

/// Gives the file at `new` the name `to`, which nothing may have. A rename
/// would write over a store that another program made meanwhile.
fn put(new: &Path, to: &Path) -> Result<(), Error> {
    std::fs::hard_link(new, to).map_err(|e| failed(to, &e))
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(end);
    name.into()
}

fn failed(path: &Path, e: &std::io::Error) -> Error {
    let path = path.to_owned();
    match e.kind() {
        ErrorKind::AlreadyExists => Error::Exists { path },
        _ => Error::Sql {
            path,
            text: e.to_string(),
        },
    }
}
