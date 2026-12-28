//! The store's file: its tables, its version, how it is made and opened,
//! and how a connection to it is set.
//!
//! What must never happen to a work order is refused by the file itself: a
//! guard against a mistake, in a later release or by a person with a shell.
//! It does not stop somebody who takes the triggers out.

use std::fs::OpenOptions;
use std::num::NonZeroU64;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use tehas_ports::At;

use crate::error::{Error, Stop};
use crate::id::{Prefix, secs};

/// The version of [`TABLES`], kept in the file as `user_version`.
const VERSION: i64 = 1;

/// `stable` is 0 for an object known by its key alone, whose key then stands
/// in `stable_id` too. A line's `source_key` is null when the store wrote
/// it: such a line is written with the change it tells of, so it is never
/// written twice.
///
/// An item is one outside object, under every address it has had: the item
/// belongs to a work order and may be its origin, and an address belongs to
/// an item. `claimed_at` is the latest time somebody said that the item had
/// moved to this address, and null when nobody did. The live address is the
/// one with the latest claim, and is worked out by each read. `taken_at` is
/// the time of the latest read that a program took the ticket in by.
///
/// `INSERT OR REPLACE` takes a row out without its delete trigger, unless the
/// connection asks for it, and so does `UPDATE OR REPLACE`. So a write over a
/// row has a trigger of its own in each table, and a table whose key is no
/// number has no `rowid`, by which a row could be replaced past the key.
/// A key that an object left behind is found in the log.
const TABLES: &str = "
    CREATE TABLE work_order_store (
      id         INTEGER PRIMARY KEY CHECK (id = 1),
      prefix     TEXT NOT NULL CHECK (length(prefix) BETWEEN 2 AND 5 AND prefix NOT GLOB '*[^A-Z]*'),
      next_short INTEGER NOT NULL CHECK (next_short > 0),
      made_at    INTEGER NOT NULL
    );
    CREATE TABLE work_orders (
      id          TEXT PRIMARY KEY CHECK (length(id) = 36),
      short       INTEGER NOT NULL UNIQUE CHECK (short > 0),
      type        TEXT NOT NULL CHECK (type <> ''),
      type_word   TEXT,
      type_set_by TEXT,
      state       TEXT NOT NULL CHECK (state IN ('open','closed','merged','split','abandoned')),
      parent      TEXT REFERENCES work_orders (id),
      parent_rel  TEXT CHECK (parent_rel IN ('part-of','split-from')),
      merged_into TEXT REFERENCES work_orders (id),
      made_at     INTEGER NOT NULL,
      CHECK ((parent IS NULL) = (parent_rel IS NULL)),
      CHECK ((state = 'merged') = (merged_into IS NOT NULL)),
      CHECK (parent IS NOT id),
      CHECK (merged_into IS NOT id)
    ) WITHOUT ROWID;
    CREATE INDEX work_orders_parent ON work_orders (parent) WHERE parent IS NOT NULL;
    CREATE INDEX work_orders_merged ON work_orders (merged_into) WHERE merged_into IS NOT NULL;
    CREATE TABLE work_order_items (
      id         INTEGER PRIMARY KEY,
      work_order TEXT NOT NULL REFERENCES work_orders (id),
      origin     INTEGER NOT NULL CHECK (origin IN (0, 1))
    );
    CREATE UNIQUE INDEX work_order_items_one_origin ON work_order_items (work_order) WHERE origin = 1;
    CREATE INDEX work_order_items_of ON work_order_items (work_order);
    CREATE TABLE work_order_refs (
      id          INTEGER PRIMARY KEY,
      item        INTEGER NOT NULL REFERENCES work_order_items (id),
      system      TEXT NOT NULL CHECK (system <> ''),
      site        TEXT NOT NULL CHECK (site <> '' AND site = lower(site)),
      kind        TEXT NOT NULL CHECK (kind <> ''),
      stable_id   TEXT NOT NULL CHECK (stable_id <> ''),
      stable      INTEGER NOT NULL CHECK (stable IN (0, 1)),
      display_key TEXT NOT NULL CHECK (display_key <> ''),
      url         TEXT,
      verified_at INTEGER NOT NULL,
      claimed_at  INTEGER,
      taken_at    INTEGER,
      UNIQUE (system, site, stable, stable_id)
    );
    CREATE INDEX work_order_refs_of ON work_order_refs (item, claimed_at);
    CREATE INDEX work_order_refs_display ON work_order_refs (system, site, display_key);
    CREATE TABLE work_order_log (
      work_order TEXT NOT NULL REFERENCES work_orders (id),
      seq        INTEGER NOT NULL CHECK (seq > 0),
      at         INTEGER NOT NULL,
      what       TEXT NOT NULL CHECK (what <> ''),
      source_key TEXT UNIQUE,
      detail     TEXT NOT NULL CHECK (json_valid(detail)),
      PRIMARY KEY (work_order, seq)
    ) WITHOUT ROWID;
    CREATE INDEX work_order_log_left_keys ON work_order_log
      (json_extract(detail, '$.system'), json_extract(detail, '$.site'), json_extract(detail, '$.from'))
      WHERE what = 'key-changed' AND source_key IS NULL;
    CREATE TRIGGER work_orders_new BEFORE INSERT ON work_orders
      WHEN EXISTS (SELECT 1 FROM work_orders WHERE id = NEW.id OR short = NEW.short)
      BEGIN SELECT RAISE(ABORT, 'an id and a number are used once'); END;
    CREATE TRIGGER work_order_store_new BEFORE INSERT ON work_order_store
      WHEN EXISTS (SELECT 1 FROM work_order_store)
      BEGIN SELECT RAISE(ABORT, 'the counter is made once'); END;
    CREATE TRIGGER work_order_items_new BEFORE INSERT ON work_order_items
      WHEN EXISTS (SELECT 1 FROM work_order_items WHERE id = NEW.id
        OR origin = 1 AND NEW.origin = 1 AND work_order = NEW.work_order)
      BEGIN SELECT RAISE(ABORT, 'a work order has one origin'); END;
    CREATE TRIGGER work_order_items_changed BEFORE UPDATE ON work_order_items
      WHEN EXISTS (SELECT 1 FROM work_order_items WHERE id <> OLD.id AND (id = NEW.id
        OR origin = 1 AND NEW.origin = 1 AND work_order = NEW.work_order))
      BEGIN SELECT RAISE(ABORT, 'a work order has one origin'); END;
    CREATE TRIGGER work_order_refs_new BEFORE INSERT ON work_order_refs
      WHEN EXISTS (SELECT 1 FROM work_order_refs WHERE id = NEW.id
        OR system = NEW.system AND site = NEW.site AND stable = NEW.stable AND stable_id = NEW.stable_id)
      BEGIN SELECT RAISE(ABORT, 'an object has one work order'); END;
    CREATE TRIGGER work_order_refs_changed BEFORE UPDATE ON work_order_refs
      WHEN EXISTS (SELECT 1 FROM work_order_refs WHERE id <> OLD.id AND (id = NEW.id
        OR system = NEW.system AND site = NEW.site AND stable = NEW.stable AND stable_id = NEW.stable_id))
      BEGIN SELECT RAISE(ABORT, 'an object has one work order'); END;
    CREATE TRIGGER work_order_log_new BEFORE INSERT ON work_order_log
      WHEN EXISTS (SELECT 1 FROM work_order_log
        WHERE work_order = NEW.work_order AND seq = NEW.seq OR source_key = NEW.source_key)
      BEGIN SELECT RAISE(ABORT, 'the log is append only'); END;
    CREATE TRIGGER work_orders_kept BEFORE DELETE ON work_orders
      BEGIN SELECT RAISE(ABORT, 'a work order is never deleted'); END;
    CREATE TRIGGER work_orders_named BEFORE UPDATE OF id, short, made_at ON work_orders
      BEGIN SELECT RAISE(ABORT, 'a work order keeps its id, number and time'); END;
    CREATE TRIGGER work_order_store_kept BEFORE DELETE ON work_order_store
      BEGIN SELECT RAISE(ABORT, 'the counter is never deleted'); END;
    CREATE TRIGGER work_order_store_rises BEFORE UPDATE OF next_short ON work_order_store WHEN NEW.next_short < OLD.next_short
      BEGIN SELECT RAISE(ABORT, 'the counter never goes back'); END;
    CREATE TRIGGER work_order_log_unchanged BEFORE UPDATE ON work_order_log
      BEGIN SELECT RAISE(ABORT, 'the log is append only'); END;
    CREATE TRIGGER work_order_log_kept BEFORE DELETE ON work_order_log
      BEGIN SELECT RAISE(ABORT, 'the log is append only'); END;
";

/// How long a call waits for another one's lock. No writer holds it for
/// more than a few statements, so one that waits this long meets a fault.
const BUSY: Duration = Duration::from_secs(15);
/// How often a waiting call looks. SQLite's own wait looks only every 100 ms
/// after a while, and callers that write often can outlast that.
const RETRY: Duration = Duration::from_millis(1);

/// What a file holds.
enum Found {
    /// Nothing yet: no store was made here, or its making was cut short.
    Nothing,
    /// A store of [`VERSION`].
    Ours,
    /// A store of a later version.
    Newer(i64),
    /// Something else.
    Other,
}

/// Makes the store. Its first number is `first`: 1 for an industry that
/// never had one, and one past the highest number seen after a store was
/// lost.
pub(crate) fn create(
    path: &Path,
    prefix: &Prefix,
    first: NonZeroU64,
    at: At,
) -> Result<Connection, Error> {
    let first = i64::try_from(first.get()).map_err(|_| Error::BadValue("first number"))?;
    let at = secs(at)?;
    // SQLite gives the files beside this one the same mode. The log can hold
    // the text of a private ticket.
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .map_err(|e| Error::Sql {
            path: path.to_owned(),
            text: e.to_string(),
        })?;
    let mut db = connect(path).map_err(|e| e.at(path))?;
    patiently(|| make(&mut db, path, prefix, first, at)).map_err(|e| e.at(path))?;
    Ok(db)
}

fn make(
    db: &mut Connection,
    path: &Path,
    prefix: &Prefix,
    first: i64,
    at: i64,
) -> Result<(), Stop> {
    // Before the change to WAL, which writes to the file.
    must_be_empty(look(&*db.unchecked_transaction()?)?, path)?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another program may have made it since.
    must_be_empty(look(&tx)?, path)?;
    tx.execute_batch(TABLES)?;
    tx.execute(
        "INSERT INTO work_order_store (id, prefix, next_short, made_at) VALUES (1, ?1, ?2, ?3)",
        params![prefix.as_str(), first, at],
    )?;
    tx.pragma_update(None, "user_version", VERSION)?;
    Ok(tx.commit()?)
}

fn must_be_empty(found: Found, path: &Path) -> Result<(), Error> {
    match found {
        Found::Nothing => Ok(()),
        Found::Ours => Err(Error::Exists {
            path: path.to_owned(),
        }),
        Found::Newer(found) => Err(later_version(path, found)),
        Found::Other => Err(Error::NotOurs {
            path: path.to_owned(),
        }),
    }
}

/// Opens the store, and makes nothing: a store that is missing was lost or
/// never made, and a person says which.
pub(crate) fn open(path: &Path, prefix: &Prefix) -> Result<Connection, Error> {
    let mut db = connect(path).map_err(|e| missing(e, path))?;
    patiently(|| {
        must_be_ours(look(&*db.unchecked_transaction()?)?, path)?;
        hold_prefix(&mut db, prefix)
    })
    .map_err(|e| e.at(path))?;
    Ok(db)
}

/// Opens the store or the copy at `path` to read it, whatever its prefix.
pub(crate) fn read(path: &Path) -> Result<Connection, Error> {
    let db = connect_as(OpenFlags::SQLITE_OPEN_READ_ONLY, path).map_err(|e| missing(e, path))?;
    patiently(|| Ok(must_be_ours(look(&*db.unchecked_transaction()?)?, path)?))
        .map_err(|e| e.at(path))?;
    Ok(db)
}

/// Why nothing was opened at `path`: `e`, or that nothing is there.
fn missing(e: Stop, path: &Path) -> Error {
    match path.try_exists() {
        Ok(false) => Error::NotMade {
            path: path.to_owned(),
        },
        _ => e.at(path),
    }
}

/// The number the next work order gets.
pub(crate) fn next_short(db: &Connection) -> Result<NonZeroU64, Stop> {
    let next: i64 = db.query_row("SELECT next_short FROM work_order_store", [], |r| r.get(0))?;
    let next = u64::try_from(next).ok().and_then(NonZeroU64::new);
    Ok(next.ok_or(Error::BadValue("next number"))?)
}

fn must_be_ours(found: Found, path: &Path) -> Result<(), Error> {
    match found {
        Found::Ours => Ok(()),
        Found::Nothing => Err(Error::NotMade {
            path: path.to_owned(),
        }),
        Found::Newer(found) => Err(later_version(path, found)),
        Found::Other => Err(Error::NotOurs {
            path: path.to_owned(),
        }),
    }
}

fn later_version(path: &Path, found: i64) -> Error {
    Error::Newer {
        path: path.to_owned(),
        found,
        known: VERSION,
    }
}

/// The store's prefix is `asked` after this, or it is refused: people wrote
/// the numbers down with their letters, so the letters stay once one number
/// was given.
fn hold_prefix(db: &mut Connection, asked: &Prefix) -> Result<(), Stop> {
    if prefix(db)? == *asked {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let kept = prefix(&tx)?;
    if tx.prepare("SELECT 1 FROM work_orders")?.exists([])? {
        let asked = asked.clone();
        return Err(Error::PrefixChanged { kept, asked }.into());
    }
    tx.execute("UPDATE work_order_store SET prefix = ?1", [asked.as_str()])?;
    Ok(tx.commit()?)
}

/// The prefix the store has.
pub(crate) fn prefix(db: &Connection) -> Result<Prefix, Stop> {
    let text: String = db.query_row("SELECT prefix FROM work_order_store", [], |r| r.get(0))?;
    Ok(Prefix::new(&text).map_err(|e| Error::BadValue(e.what))?)
}

/// What the file holds. Its two reads are of one moment only inside a
/// transaction.
fn look(db: &Connection) -> Result<Found, Stop> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let (tables, ours): (i64, bool) = db.query_row(
        "SELECT count(*), count(*) FILTER (WHERE name = 'work_order_store') > 0
         FROM sqlite_master",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(match version {
        0 if tables == 0 => Found::Nothing,
        VERSION if ours => Found::Ours,
        newer if ours && newer > VERSION => Found::Newer(newer),
        _ => Found::Other,
    })
}

/// A connection to write with, set as the store needs it. It makes no file.
fn connect(path: &Path) -> Result<Connection, Stop> {
    connect_as(OpenFlags::SQLITE_OPEN_READ_WRITE, path)
}

fn connect_as(access: OpenFlags, path: &Path) -> Result<Connection, Stop> {
    let flags = access | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut db = Connection::open_with_flags(path, flags)?;
    let mut started = Instant::now();
    db.busy_handler(Some(move |looks| {
        if looks == 0 {
            started = Instant::now();
        }
        std::thread::sleep(RETRY);
        started.elapsed() < BUSY
    }))?;
    db.pragma_update(None, "foreign_keys", true)?;
    // A row that a `REPLACE` takes out meets its delete trigger too.
    db.pragma_update(None, "recursive_triggers", true)?;
    // A number that was given out outlives a power cut.
    db.pragma_update(None, "synchronous", "FULL")?;
    Ok(db)
}

/// Runs `step` again while another program holds the lock. The change to WAL
/// can answer busy at once, past the busy handler, when first calls race.
fn patiently<T>(mut step: impl FnMut() -> Result<T, Stop>) -> Result<T, Stop> {
    let started = Instant::now();
    loop {
        match step() {
            Err(e) if e.is_busy() && started.elapsed() < BUSY => std::thread::sleep(RETRY),
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A power cut is not tested. What holds against one is this setting.
    #[test]
    fn the_connection_is_set_as_the_store_needs() {
        let d = testing::TestDir::new("work-orders-connection");
        let path = d.join("w.db");
        let prefix = Prefix::new("TA").unwrap();
        create(&path, &prefix, NonZeroU64::MIN, At::new(0)).unwrap();
        let db = open(&path, &prefix).unwrap();
        let of = |name| -> i64 { db.pragma_query_value(None, name, |r| r.get(0)).unwrap() };
        assert_eq!(of("foreign_keys"), 1);
        assert_eq!(of("recursive_triggers"), 1);
        assert_eq!(of("synchronous"), 2, "FULL");
        let mode: String = db
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }
}
