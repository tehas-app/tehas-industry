//! `usage.db`: the long-term totals of the gateway's records, kept in the
//! gateway's state directory (spec `2026-11-01-token-dashboard.md`, "Gate: the
//! `usage --json` verb"). A thin layer: `usage` says what a record adds to and
//! what the answer is, and this keeps the rows and the place in the file.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use gateway::records::Total;
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior, params,
};

use crate::usage::{self, Answer, Group, Stored, Tally};

/// The most one call reads. The first read of a large file, or a rebuild,
/// could outlast foreman's 20 seconds, and a read killed before it saved
/// anything would start again for ever. Each call commits this much and says
/// what is left.
pub const MAX_READ_BYTES: u64 = 32 * 1024 * 1024;

/// 2 added `person` (spec `2026-11-02-developer-callers.md`, "Totals"), 3
/// added `timed` and `rate_sum`.
const VERSION: i64 = 3;

const TOTALS: &str = "
    CREATE TABLE totals (
      span TEXT NOT NULL,
      at TEXT NOT NULL,
      factory TEXT NOT NULL,
      person TEXT NOT NULL DEFAULT '-',
      pool TEXT NOT NULL,
      model TEXT NOT NULL,
      requests INTEGER NOT NULL,
      unknown INTEGER NOT NULL,
      input INTEGER NOT NULL,
      output INTEGER NOT NULL,
      cached INTEGER NOT NULL,
      timed INTEGER NOT NULL DEFAULT 0,
      rate_sum INTEGER NOT NULL DEFAULT 0,
      PRIMARY KEY (span, at, factory, person, pool, model)
    );
";

const KV: &str = "CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);";

/// From 1: the totals move to a table with `person`, each row the factory's
/// own, and no total changes. SQLite cannot change a primary key in place.
const FROM_1: &str = "
    ALTER TABLE totals RENAME TO totals_1;
";
const FROM_1_COPY: &str = "
    INSERT INTO totals (span, at, factory, person, pool, model, requests, unknown, input, output, cached)
    SELECT span, at, factory, '-', pool, model, requests, unknown, input, output, cached FROM totals_1;
    DROP TABLE totals_1;
";

/// From 2: no speed is known for what was read before, so those rows have
/// none, and the speeds start with the next read.
const FROM_2: &str = "
    ALTER TABLE totals ADD COLUMN timed INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE totals ADD COLUMN rate_sum INTEGER NOT NULL DEFAULT 0;
";

/// Past `i64::MAX` SQLite turns a sum into a float, which would not read back
/// as a count, so a sum stops there.
const ADD: &str = "
    INSERT INTO totals (span, at, factory, person, pool, model, requests, unknown, input, output, cached, timed, rate_sum)
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
    ON CONFLICT (span, at, factory, person, pool, model) DO UPDATE SET
      requests = MIN(requests + excluded.requests, 9223372036854775807),
      unknown = MIN(unknown + excluded.unknown, 9223372036854775807),
      input = MIN(input + excluded.input, 9223372036854775807),
      output = MIN(output + excluded.output, 9223372036854775807),
      cached = MIN(cached + excluded.cached, 9223372036854775807),
      timed = MIN(timed + excluded.timed, 9223372036854775807),
      rate_sum = MIN(rate_sum + excluded.rate_sum, 9223372036854775807)";

/// Longer than a call takes to read `MAX_READ_BYTES`, shorter than foreman's
/// 20 seconds. A call that waits this long fails and the next one tries.
const BUSY: Duration = Duration::from_secs(15);
const RETRY: Duration = Duration::from_millis(10);

const OFFSET: &str = "offset";
const UNREADABLE: &str = "unreadable";
const FIRST_ERROR: &str = "first_error";
const REPLACED: &str = "replaced";

pub struct Store {
    db: Connection,
    name: String,
}

/// Where a call left the totals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub behind_bytes: u64,
    pub unreadable: u64,
    pub first_error: Option<String>,
}

impl Store {
    /// A file that is not this database fails and is left as it is: it can
    /// hold days the records file no longer does, and the owner decides.
    pub fn open(path: &Path) -> Result<Store, String> {
        let name = path.display().to_string();
        let failed = |e: rusqlite::Error| format!("{name}: {e}");
        let mut db = Connection::open(path).map_err(failed)?;
        db.busy_timeout(BUSY).map_err(failed)?;
        // Moving a new database to WAL can answer busy at once, past the
        // timeout, when first calls race, so that wait is made here.
        let started = Instant::now();
        let version = loop {
            match prepare(&mut db) {
                Err(e) if busy(&e) && started.elapsed() < BUSY => std::thread::sleep(RETRY),
                other => break other.map_err(failed)?,
            }
        };
        if version != VERSION {
            return Err(format!("{name}: schema version {version} is not {VERSION}"));
        }
        Ok(Store { db, name })
    }

    /// Add up to `cap` new bytes of `records`, only whole lines, and move the
    /// offset in the same immediate transaction, so a record counts once
    /// however many calls run or die. The offset is read inside it for the
    /// same reason. What is on disk is read while the transaction holds the
    /// write lock, so a second call waits for the first and then finds
    /// nothing left of what it read.
    pub fn catch_up(
        &mut self,
        records: &Path,
        cap: u64,
        now: DateTime<Utc>,
    ) -> Result<Reading, String> {
        let name = self.name.clone();
        let failed = |e: rusqlite::Error| format!("{name}: {e}");
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(failed)?;
        let offset = number(&tx, OFFSET).map_err(|e| format!("{name}: {e}"))?;
        let mut unreadable = number(&tx, UNREADABLE).map_err(|e| format!("{name}: {e}"))?;
        let mut first_error = text(&tx, FIRST_ERROR).map_err(failed)?;

        let size = size_of(records)?;
        // Kept, because a replaced file that grows past the offset no longer
        // looks replaced, and reading on would add the middle of another file
        // to these totals. Only deleting usage.db clears it.
        let replaced = text(&tx, REPLACED).map_err(failed)?.or_else(|| {
            (size < offset).then(|| {
                format!(
                    "{}: {size} bytes is less than the {offset} already read, so it was \
                     replaced: nothing is added, and deleting usage.db rebuilds the totals \
                     from the file there is",
                    records.display()
                )
            })
        });
        let reading = if let Some(said) = replaced {
            put(&tx, REPLACED, &said).map_err(failed)?;
            Reading {
                behind_bytes: 0,
                unreadable,
                first_error: Some(said),
            }
        } else {
            let piece = read_piece(records, offset, size, cap)?;
            add_rows(&tx, &piece.tally).map_err(failed)?;
            unreadable = unreadable.saturating_add(piece.tally.unreadable);
            if first_error.is_none() {
                first_error = piece.tally.first_error;
            }
            put(&tx, UNREADABLE, &unreadable.to_string()).map_err(failed)?;
            if let Some(e) = &first_error {
                put(&tx, FIRST_ERROR, e).map_err(failed)?;
            }
            put(&tx, OFFSET, &(offset + piece.taken).to_string()).map_err(failed)?;
            Reading {
                behind_bytes: piece.behind_bytes,
                unreadable,
                first_error,
            }
        };

        let kept = usage::kept_from(now);
        tx.execute(
            "DELETE FROM totals WHERE (span = 'minute' AND at < ?1) OR (span = 'hour' AND at < ?2)",
            params![kept.minute, kept.hour],
        )
        .map_err(failed)?;
        tx.commit().map_err(failed)?;
        Ok(reading)
    }

    /// The rows the answer at `now` can show.
    pub fn stored(&self, now: DateTime<Utc>) -> Result<Stored, String> {
        let shown = usage::shown_from(now);
        Ok(Stored {
            minutes: self.rows("minute", &shown.minute)?,
            hours: self.rows("hour", &shown.hour)?,
            days: self.rows("day", &shown.day)?,
        })
    }

    fn rows(&self, span: &str, from: &str) -> Result<Vec<Group>, String> {
        let failed = |e: rusqlite::Error| format!("{}: {e}", self.name);
        let mut query = self
            .db
            .prepare_cached(
                "SELECT at, factory, person, pool, model, requests, unknown, input, output, cached,
                   timed, rate_sum
                 FROM totals WHERE span = ?1 AND at >= ?2
                 ORDER BY at, factory, person, pool, model",
            )
            .map_err(failed)?;
        query
            .query_map(params![span, from], |r| {
                Ok(Group {
                    at: r.get(0)?,
                    factory: r.get(1)?,
                    person: r.get(2)?,
                    pool: r.get(3)?,
                    model: r.get(4)?,
                    requests: r.get(5)?,
                    unknown: r.get(6)?,
                    input: r.get(7)?,
                    output: r.get(8)?,
                    cached: r.get(9)?,
                    timed: r.get(10)?,
                    rate_sum: r.get(11)?,
                })
            })
            .map_err(failed)?
            .collect::<Result<_, _>>()
            .map_err(failed)
    }
}

/// WAL on, the tables made if nobody has made them, and a database of an
/// older version brought up to this one, in one transaction. The version it
/// finds after that; one it does not know is left as it is.
fn prepare(db: &mut Connection) -> rusqlite::Result<i64> {
    db.pragma_update(None, "journal_mode", "WAL")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    match version {
        0 => {
            tx.execute_batch(TOTALS)?;
            tx.execute_batch(KV)?;
        }
        1 => {
            tx.execute_batch(FROM_1)?;
            tx.execute_batch(TOTALS)?;
            tx.execute_batch(FROM_1_COPY)?;
        }
        2 => tx.execute_batch(FROM_2)?,
        _ => return Ok(version),
    }
    tx.pragma_update(None, "user_version", VERSION)?;
    tx.commit()?;
    Ok(VERSION)
}

fn busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

/// How big the records file is. None at all reads as 0, which is the empty
/// answer of a gateway that has written nothing, or a replaced file when bytes
/// were read from it before.
fn size_of(records: &Path) -> Result<u64, String> {
    match std::fs::metadata(records) {
        Ok(m) if m.is_file() => Ok(m.len()),
        Ok(_) => Err(format!("{}: not a file", records.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(0),
        Err(e) => Err(format!("{}: {e}", records.display())),
    }
}

/// What one call took from the records file.
struct Piece {
    tally: Tally,
    /// How far the offset moves.
    taken: u64,
    behind_bytes: u64,
}

/// Read at most `cap` bytes from `offset` of a file of `size` and tally the
/// whole lines among them. A last line with no newline yet waits for the next
/// call, and being written is not being behind.
fn read_piece(records: &Path, offset: u64, size: u64, cap: u64) -> Result<Piece, String> {
    let failed = |e: std::io::Error| format!("{}: {e}", records.display());
    let want = cap.min(size - offset);
    let mut bytes = Vec::with_capacity(want as usize);
    if want > 0 {
        let mut file = File::open(records).map_err(failed)?;
        file.seek(SeekFrom::Start(offset)).map_err(failed)?;
        file.take(want).read_to_end(&mut bytes).map_err(failed)?;
    }
    let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let reached_end = offset + bytes.len() as u64 >= size;
    // A line longer than a whole call would hold the offset where it is for
    // ever, and everything after it would never be read.
    if whole == 0 && bytes.len() as u64 == cap && !reached_end {
        let mut tally = Tally::default();
        tally.missed(offset, "a line longer than one read");
        let taken = bytes.len() as u64;
        return Ok(Piece {
            tally,
            taken,
            behind_bytes: size - offset - taken,
        });
    }
    let taken = whole as u64;
    Ok(Piece {
        tally: usage::tally(&bytes[..whole], offset),
        taken,
        behind_bytes: if reached_end {
            0
        } else {
            size - offset - taken
        },
    })
}

fn add_rows(tx: &Transaction<'_>, tally: &Tally) -> rusqlite::Result<()> {
    let mut add = tx.prepare_cached(ADD)?;
    for ((span, key, person), t) in &tally.rows {
        let Total {
            requests,
            unknown,
            input,
            output,
            cached,
            timed,
            rate_sum,
        } = *t;
        add.execute(params![
            span,
            key.at,
            key.caller,
            person,
            key.pool,
            key.model,
            stored(requests),
            stored(unknown),
            stored(input),
            stored(output),
            stored(cached),
            stored(timed),
            stored(rate_sum),
        ])?;
    }
    Ok(())
}

/// A count as SQLite can hold it.
fn stored(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn text(tx: &Transaction<'_>, key: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
        .optional()
}

/// A number from `kv`, 0 when it was never set. One that does not read stops
/// the call: a wrong offset would count records again.
fn number(tx: &Transaction<'_>, key: &str) -> Result<u64, String> {
    match text(tx, key).map_err(|e| e.to_string())? {
        None => Ok(0),
        Some(v) => v.parse().map_err(|_| format!("{key} is {v:?}")),
    }
}

fn put(tx: &Transaction<'_>, key: &str, value: &str) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "INSERT INTO kv (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
    )?
    .execute([key, value])?;
    Ok(())
}

/// Stop if the gateway's unit writes a file other than `records`. Its
/// `--records` beats `[gateway] records`, so a setting left from before the
/// install would name a file nobody writes, and that reads as an idle mesh.
/// Nothing there yet says nothing: the unit's gateway has written nothing.
pub fn check_records(records: &Path, state: Option<&Path>) -> Result<(), String> {
    let Ok(unit) = usage::records_path(None, state) else {
        return Ok(());
    };
    let written = match std::fs::canonicalize(&unit) {
        Ok(path) => path,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", unit.display())),
    };
    if std::fs::canonicalize(records).is_ok_and(|named| named == written) {
        return Ok(());
    }
    Err(format!(
        "[gateway] records names {}, but the gateway's unit writes {}: fix the setting or \
         remove the file nobody writes",
        records.display(),
        unit.display()
    ))
}

/// The whole of `usage --json` at `now`, for the records file at `records`.
/// `usage.db` and `live.json` sit beside it. A missing state directory fails,
/// and nothing is made in its place. Only a directory that is there with no
/// records file in it is a gateway that has written nothing yet.
pub fn answer_at(records: &Path, now: DateTime<Utc>) -> Result<Answer, String> {
    let dir = records
        .parent()
        .filter(|d| d.is_dir())
        .ok_or_else(|| format!("{}: no state directory there", records.display()))?;
    let mut store = Store::open(&dir.join("usage.db"))?;
    let reading = store.catch_up(records, MAX_READ_BYTES, now)?;
    let stored = store.stored(now)?;
    let live = std::fs::read_to_string(dir.join("live.json")).ok();
    Ok(usage::answer(
        now,
        usage::read_live(live.as_deref(), now),
        reading.behind_bytes,
        &stored,
        reading.unreadable,
        reading.first_error,
    ))
}
