//! `usage.db`: the long-term totals of the gateway's records, kept in the
//! gateway's state directory (spec `2026-11-01-token-dashboard.md`, "Gate: the
//! `usage --json` verb"). A thin layer: `usage` says what a record adds to and
//! what the answer is, and this keeps the rows and the place in the file.

use std::cell::Cell;
use std::fmt::Display;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use gateway::records::Total;
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior, params,
};

use crate::usage::{self, Answer, Group, Spending, Stored, Tally};

/// The most one call reads. The first read of a large file, or a rebuild,
/// could outlast the workshop's 20 seconds, and a read killed before it saved
/// anything would start again for ever. Each call commits this much and says
/// what is left.
pub const MAX_READ_BYTES: u64 = 32 * 1024 * 1024;

/// The versions of the schema and what each added: 2 added `person` (spec
/// `2026-11-02-developer-callers.md`, "Totals"), 3 added `timed` and
/// `rate_sum`, 4 added `issue` (spec `2026-11-03-achievements.md`, "Tokens").
const VERSION: i64 = 4;

/// The version whose rows are the first to be moved: below it there is
/// nothing to move, only the tables to make. A database of [`FIRST_VERSION`]
/// has the tables of 1 and no version of its own, which is a file made before
/// the pragma was kept, so all three moves are made for it.
const MOVED_FROM: i64 = 1;
const FIRST_VERSION: i64 = 0;

const TOTALS: &str = "
    CREATE TABLE totals (
      span TEXT NOT NULL,
      at TEXT NOT NULL,
      factory TEXT NOT NULL,
      person TEXT NOT NULL DEFAULT '-',
      issue TEXT NOT NULL DEFAULT '-',
      pool TEXT NOT NULL,
      model TEXT NOT NULL,
      requests INTEGER NOT NULL,
      unknown INTEGER NOT NULL,
      input INTEGER NOT NULL,
      output INTEGER NOT NULL,
      cached INTEGER NOT NULL,
      timed INTEGER NOT NULL DEFAULT 0,
      rate_sum INTEGER NOT NULL DEFAULT 0,
      PRIMARY KEY (span, at, factory, person, issue, pool, model)
    );
";
/// What 1 made, so a new database and one that grew through the versions
/// reach the same shape by the same road: 1 had no `person`, no speeds and no
/// issue, and the columns a later move adds each say what nothing was known
/// for (`COPY_1`, `COPY_2`).
const TOTALS_1: &str = "
    CREATE TABLE totals (
      span TEXT NOT NULL,
      at TEXT NOT NULL,
      factory TEXT NOT NULL,
      pool TEXT NOT NULL,
      model TEXT NOT NULL,
      requests INTEGER NOT NULL,
      unknown INTEGER NOT NULL,
      input INTEGER NOT NULL,
      output INTEGER NOT NULL,
      cached INTEGER NOT NULL,
      PRIMARY KEY (span, at, factory, pool, model)
    );
";

const KV: &str = "CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);";

/// The `issue` of a row that names none, so the primary key has something to
/// match: NULL never conflicts, and a row that is read twice over would then
/// stand twice (`ADD`, `issue_of`).
const NO_ISSUE: &str = "-";

/// A row's `issue` column as `Group` has it: `-` is a row that names no
/// issue, and a number is one.
fn issue_of(text: Option<String>) -> Option<u64> {
    match text.as_deref() {
        None | Some(NO_ISSUE) => None,
        Some(s) => s.parse().ok(),
    }
}

/// A `totals` row as SQLite keeps it, its counts as i64.
struct TotalsRow {
    at: String,
    factory: String,
    person: String,
    issue: Option<String>,
    pool: String,
    model: String,
    /// requests, unknown, input, output, cached, timed, rate_sum
    counts: [i64; 7],
}

impl TotalsRow {
    /// The columns of `ROWS`, in its order.
    fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<TotalsRow> {
        let mut counts = [0; 7];
        for (i, n) in counts.iter_mut().enumerate() {
            *n = r.get(6 + i)?;
        }
        Ok(TotalsRow {
            at: r.get(0)?,
            factory: r.get(1)?,
            person: r.get(2)?,
            issue: r.get(3)?,
            pool: r.get(4)?,
            model: r.get(5)?,
            counts,
        })
    }

    /// The row as a group. A count below zero refuses the row: a total that
    /// went wrong is not shown as some other number.
    fn group(self, name: &str) -> Result<Group, String> {
        let of = &format!("{} {} {} {}", self.factory, self.pool, self.model, self.at);
        let [requests, unknown, input, output, cached, timed, rate_sum] = self.counts;
        Ok(Group {
            requests: count(requests, "requests", name, of)?,
            unknown: count(unknown, "unknown", name, of)?,
            input: count(input, "input", name, of)?,
            output: count(output, "output", name, of)?,
            cached: count(cached, "cached", name, of)?,
            timed: count(timed, "timed", name, of)?,
            rate_sum: count(rate_sum, "rate_sum", name, of)?,
            issue: issue_of(self.issue),
            at: self.at,
            factory: self.factory,
            person: self.person,
            pool: self.pool,
            model: self.model,
        })
    }
}

/// `n`, the `field` of the row `of` in the database `name`, as a count.
/// SQLite keeps it as i64, and every count read goes through here.
fn count(n: i64, field: &str, name: &str, of: impl Display) -> Result<u64, String> {
    u64::try_from(n).map_err(|_| format!("{name}: {field} {n} of {of} is below zero"))
}

/// One step up the schema: the table of the version before is renamed, this
/// version's is made, and the rows are copied into it. No total changes on any
/// of them.
///
/// SQLite cannot change a primary key in place, so a move that adds a column
/// of the key has to move the rows, and all three go the one way that works
/// for any of them. From 1 nobody was known, so every row is the factory's
/// own; from 2 no speed is known, so those rows have none and the speeds start
/// with the next read; from 3 no issue is known, so those rows name none. A
/// version 3 table that has an `issue` column holds numbers, which version 4
/// cannot keep in a key, so a row of none or of what does not read as a number
/// moves to `-`, which is what the column means from 4 on. One as 0.8.x made
/// it has no such column, and `COPY_3_NO_ISSUE` moves it.
const MOVES: &[(&str, &str); 3] = &[
    ("totals_1", COPY_1),
    ("totals_2", COPY_2),
    ("totals_3", COPY_3),
];

/// No person, no speeds and no issue were known, so the rows of a version 1
/// database are all a factory's own, and none has a speed.
const COPY_1: &str = "
    INSERT INTO totals (span, at, factory, person, issue, pool, model, requests, unknown, input, output, cached, timed, rate_sum)
    SELECT span, at, factory, '-', '-', pool, model, requests, unknown, input, output, cached, 0, 0 FROM totals_1;
";

/// The speeds of what was read before 3 are not known, so the rows of a
/// version 2 database come into 3 with none, and the speeds start with the
/// next read.
const COPY_2: &str = "
    INSERT INTO totals (span, at, factory, person, issue, pool, model, requests, unknown, input, output, cached, timed, rate_sum)
    SELECT span, at, factory, person, '-', pool, model, requests, unknown, input, output, cached, 0, 0 FROM totals_2;
";

/// The issues of a version 3 database are numbers in a column the key does
/// not take; from 4 the key does, and a row that names none says `-`
/// (`NO_ISSUE`).
const COPY_3: &str = "
    INSERT INTO totals (span, at, factory, person, issue, pool, model, requests, unknown, input, output, cached, timed, rate_sum)
    SELECT span, at, factory, person,
           CASE WHEN issue IS NULL OR CAST(issue AS TEXT) GLOB '*[^0-9]*'
                THEN '-' ELSE CAST(issue AS TEXT) END,
           pool, model, requests, unknown, input, output, cached, timed, rate_sum
    FROM totals_3;
";

/// A database of version 3 as every release of it made it: no `issue` at
/// all, so its rows name none. `COPY_3` is for one that has the column, as a
/// database moved up from 1 or 2 does, since each move makes the newest table.
const COPY_3_NO_ISSUE: &str = "
    INSERT INTO totals (span, at, factory, person, issue, pool, model, requests, unknown, input, output, cached, timed, rate_sum)
    SELECT span, at, factory, person, '-', pool, model, requests, unknown, input, output, cached, timed, rate_sum
    FROM totals_3;
";

/// Whether `table` has a column named `column`.
fn has_column(tx: &Transaction<'_>, table: &str, column: &str) -> rusqlite::Result<bool> {
    tx.prepare("SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2")?
        .exists([table, column])
}

/// The rows of one span the answer is built from, oldest first, in the order
/// a reader wants them: by the day, the factory, whose work it was, the
/// issue it worked on, the pool and the model. `-` is the issue of a row that
/// names none (`ADD`), and `MAX` keeps the number before the name, so the
/// rows of a ticket sort after those that name none and not as `-`.
/// One factory only: `?3` is the one the request named.
const ROWS: &str = "
    SELECT at, factory, person, issue, pool, model, requests, unknown, input, output, cached,
           timed, rate_sum
     FROM totals WHERE span = ?1 AND at >= ?2 AND factory = ?3
     ORDER BY at, factory, person, MAX(issue, '-'), pool, model";

/// Past `i64::MAX` SQLite turns a sum into a float, which would not read back
/// as a count, so a sum stops there.
///
/// A NULL never conflicts, so the rows that name no issue — every row of a
/// person, and every row of a gateway that wrote no header — name `-` in the
/// key instead, and a row is read back as no issue when its key says `-`.
/// Without that an insert of the same row again would sit beside it and the
/// day would say two requests where it made one.
const ADD: &str = "
    INSERT INTO totals (span, at, factory, person, issue, pool, model, requests, unknown, input, output, cached, timed, rate_sum)
    VALUES (?1, ?2, ?3, ?4, COALESCE(?5, '-'), ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
    ON CONFLICT (span, at, factory, person, issue, pool, model) DO UPDATE SET
      requests = MIN(requests + excluded.requests, 9223372036854775807),
      unknown = MIN(unknown + excluded.unknown, 9223372036854775807),
      input = MIN(input + excluded.input, 9223372036854775807),
      output = MIN(output + excluded.output, 9223372036854775807),
      cached = MIN(cached + excluded.cached, 9223372036854775807),
      timed = MIN(timed + excluded.timed, 9223372036854775807),
      rate_sum = MIN(rate_sum + excluded.rate_sum, 9223372036854775807)";

/// Longer than a call takes to read `MAX_READ_BYTES`, shorter than the workshop's
/// 20 seconds. A call that waits this long fails and the next one tries.
const BUSY: Duration = Duration::from_secs(15);
/// How often a waiting call looks for the lock. SQLite's own wait looks
/// only every 100 ms once it has waited a while, which a caller that calls
/// again at once can outlast (`TURN`).
const RETRY: Duration = Duration::from_millis(1);
/// How long a caller that calls again at once leaves the lock free first.
/// Without it the lock was free only for microseconds between one call's
/// commit and the next one's begin, and a call waiting behind such a caller
/// failed after `BUSY` (issue #1796). Several `RETRY`s long, so a waiting
/// call finds it free.
const TURN: Duration = Duration::from_millis(10);

const OFFSET: &str = "offset";
const UNREADABLE: &str = "unreadable";
const FIRST_ERROR: &str = "first_error";
const REPLACED: &str = "replaced";
/// The first bytes of the file `offset` is in, as hex. The gateway rotates
/// by renaming, which keeps what a file holds, so it is found again under its
/// new name. Every record starts with its own time to the nanosecond, so two
/// files never start alike. An inode would not do: a file system can give a
/// new file the inode of one just removed.
const HEAD: &str = "head";
/// How much of a file's start tells it apart.
const HEAD_BYTES: u64 = 64;

pub struct Store {
    db: Connection,
    name: String,
    /// When this store's last call committed, for its `TURN`.
    committed: Option<Instant>,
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
        db.busy_handler(Some(wait_for_lock)).map_err(failed)?;
        // Moving a new database to WAL can answer busy at once, past the
        // busy handler, when first calls race, so that wait is made here.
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
        Ok(Store {
            db,
            name,
            committed: None,
        })
    }

    /// Add up to `cap` new bytes of `records`, only whole lines, and move the
    /// offset in the same immediate transaction, so a record counts once
    /// however many calls run or die. The offset is read inside it for the
    /// same reason. What is on disk is read while the transaction holds the
    /// write lock, so a second call waits for the first and then finds
    /// nothing left of what it read. A store whose last call committed less
    /// than `TURN` ago leaves the lock free for the rest of it first, so a
    /// call waiting behind a caller that calls again at once takes its turn.
    pub fn catch_up(
        &mut self,
        records: &Path,
        cap: u64,
        now: DateTime<Utc>,
    ) -> Result<Reading, String> {
        let name = self.name.clone();
        let failed = |e: rusqlite::Error| format!("{name}: {e}");
        if let Some(left) = self.committed.and_then(|at| TURN.checked_sub(at.elapsed())) {
            std::thread::sleep(left);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(failed)?;
        let offset = number(&tx, OFFSET).map_err(|e| format!("{name}: {e}"))?;
        let mut unreadable = number(&tx, UNREADABLE).map_err(|e| format!("{name}: {e}"))?;
        let mut first_error = text(&tx, FIRST_ERROR).map_err(failed)?;

        let head = text(&tx, HEAD).map_err(failed)?;
        // Kept, because a replaced file that grows past the offset no longer
        // looks replaced, and reading on would add the middle of another file
        // to these totals. Only deleting usage.db clears it.
        let place = match text(&tx, REPLACED).map_err(failed)? {
            Some(said) => Place::Replaced(said),
            None => locate(records, head.as_deref(), offset)?,
        };
        let reading = match place {
            Place::Replaced(said) => {
                put(&tx, REPLACED, &said).map_err(failed)?;
                Reading {
                    behind_bytes: 0,
                    unreadable,
                    first_error: Some(said),
                }
            }
            Place::File {
                path,
                size,
                next,
                later,
            } => {
                let mut piece = read_piece(&path, offset, size, cap)?;
                let mut at = offset + piece.taken;
                let mut reading = path;
                if let Some(next) = next.filter(|_| piece.done) {
                    // The gateway writes whole lines, so bytes left at the end
                    // of a rotated file are a line it never finished.
                    if at < size {
                        piece
                            .tally
                            .missed(at, "a line cut off where the file was rotated");
                    }
                    reading = next;
                    at = 0;
                }
                add_rows(&tx, &piece.tally).map_err(failed)?;
                unreadable = unreadable.saturating_add(piece.tally.unreadable);
                if first_error.is_none() {
                    first_error = piece.tally.first_error;
                }
                put(&tx, UNREADABLE, &unreadable.to_string()).map_err(failed)?;
                if let Some(e) = &first_error {
                    put(&tx, FIRST_ERROR, e).map_err(failed)?;
                }
                put(&tx, OFFSET, &at.to_string()).map_err(failed)?;
                // Taken again each time, so a head stored while the file was
                // shorter than `HEAD_BYTES` grows with it.
                match identity(&reading)? {
                    Some((head, _)) => put(&tx, HEAD, &head).map_err(failed)?,
                    None => {
                        tx.execute("DELETE FROM kv WHERE key = ?1", [HEAD])
                            .map_err(failed)?;
                    }
                }
                Reading {
                    behind_bytes: piece.behind_bytes.saturating_add(later),
                    unreadable,
                    first_error,
                }
            }
        };

        let kept = usage::kept_from(now);
        tx.execute(
            "DELETE FROM totals WHERE (span = 'minute' AND at < ?1) OR (span = 'hour' AND at < ?2)",
            params![kept.minute, kept.hour],
        )
        .map_err(failed)?;
        tx.commit().map_err(failed)?;
        self.committed = Some(Instant::now());
        Ok(reading)
    }

    /// The rows the answer at `now` can show, of `factory` alone: the
    /// records of a mesh name every caller that used the gateway, and a
    /// caller is shown only what it asked for.
    pub fn stored(&self, now: DateTime<Utc>, factory: &str) -> Result<Stored, String> {
        let shown = usage::shown_from(now);
        Ok(Stored {
            minutes: self.rows("minute", &shown.hour_of_minutes, factory)?,
            hours: self.rows("hour", &shown.hour, factory)?,
            days: self.rows("day", &shown.day, factory)?,
        })
    }

    /// What each factory and pool spent on each day from `from` on, as the
    /// day rows say. A person's local work counts against no budget (spec
    /// `2026-11-02-developer-callers.md`, "Budgets"). Tokens are input plus
    /// output. Cached tokens are part of input as the server counts it
    /// (`prompt_tokens_details.cached_tokens`), so they count in full and
    /// are not added again. A request whose usage did not read is kept as
    /// such, and `Spending::of` gives it a cost (issue #1170).
    pub fn spent_since(&self, from: &str) -> Result<Spending, String> {
        let failed = |e: rusqlite::Error| format!("{}: {e}", self.name);
        let mut query = self
            .db
            .prepare_cached(
                "SELECT factory, pool, at, input, output, unknown FROM totals
                 WHERE span = 'day' AND person = '-' AND at >= ?1",
            )
            .map_err(failed)?;
        let rows = query
            .query_map([from], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .map_err(failed)?;
        let mut spending = Spending::default();
        for row in rows {
            let (factory, pool, day, input, output, unknown) = row.map_err(failed)?;
            let of = format!("{factory} {pool} {day}");
            let input = count(input, "input", &self.name, &of)?;
            let output = count(output, "output", &self.name, &of)?;
            let unknown = count(unknown, "unknown", &self.name, &of)?;
            let tokens = input.saturating_add(output);
            spending.add(false, &factory, day.clone(), tokens, unknown);
            spending.add(true, &pool, day, tokens, unknown);
        }
        Ok(spending)
    }

    fn rows(&self, span: &str, from: &str, factory: &str) -> Result<Vec<Group>, String> {
        let failed = |e: rusqlite::Error| format!("{}: {e}", self.name);
        let mut query = self.db.prepare_cached(ROWS).map_err(failed)?;
        query
            .query_map(params![span, from, factory], TotalsRow::read)
            .map_err(failed)?
            .map(|row| row.map_err(failed)?.group(&self.name))
            .collect()
    }
}

/// WAL on, the tables made if nobody has made them, and a database of an
/// older version brought up to this one, in one transaction. The version it
/// finds after that; one it does not know, or one older than the store can
/// read, is left as it is.
fn prepare(db: &mut Connection) -> rusqlite::Result<i64> {
    db.pragma_update(None, "journal_mode", "WAL")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    // A database of [`FIRST_VERSION`] has the tables of 1 and no version of
    // its own, which is a file made before the pragma was kept: `kv` is made
    // with the tables, which are the ones of 1 and have no `person`, no
    // speeds and no issue. One older than 1 or newer than this is left as it
    // is, and `open` says so.
    let version = match version {
        FIRST_VERSION => {
            // Nothing is there yet: the tables are made as 1 had them, and
            // the three moves take them from there, which is how a new
            // database gets the same shape as one that grew through them.
            tx.execute_batch(TOTALS_1)?;
            tx.execute_batch(KV)?;
            MOVED_FROM
        }
        MOVED_FROM..=VERSION => version,
        _ => return Ok(version),
    };
    // Every move from the version found on is made, so a database of 1 takes
    // the person of 2, the speeds of 3 and the key of 4: each move expects
    // the shape of the version it comes from, which is why they go in order.
    for (table, copy) in MOVES.iter().skip((version - MOVED_FROM) as usize) {
        tx.execute_batch(&format!("ALTER TABLE totals RENAME TO {table};"))?;
        tx.execute_batch(TOTALS)?;
        let copy = if *table == "totals_3" && !has_column(&tx, table, "issue")? {
            COPY_3_NO_ISSUE
        } else {
            copy
        };
        tx.execute_batch(copy)?;
    }
    tx.pragma_update(None, "user_version", VERSION)?;
    tx.commit()?;
    Ok(VERSION)
}

/// SQLite's busy handler: look again every `RETRY` until `BUSY` has passed
/// since the first look of this wait. `tries` counts the looks of one wait
/// on this thread, so the start is kept beside it.
fn wait_for_lock(tries: i32) -> bool {
    thread_local! {
        static STARTED: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    let started = STARTED.with(|s| {
        if tries == 0 || s.get().is_none() {
            s.set(Some(Instant::now()));
        }
        s.get().unwrap_or_else(Instant::now)
    });
    if started.elapsed() >= BUSY {
        return false;
    }
    std::thread::sleep(RETRY);
    true
}

fn busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

/// The head, as hex, and the size of a file, or None when there is none.
/// None at all reads as an empty file, which is the empty answer of a gateway
/// that has written nothing.
fn identity(path: &Path) -> Result<Option<(String, u64)>, String> {
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let size = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => m.len(),
        Ok(_) => return Err(format!("{}: not a file", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    let mut head = Vec::new();
    match File::open(path) {
        Ok(f) => f.take(HEAD_BYTES).read_to_end(&mut head).map_err(failed)?,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    let hex = head.iter().map(|b| format!("{b:02x}")).collect();
    Ok(Some((hex, size)))
}

/// Whether a file with `head` is the one whose head was stored. A file only
/// grows, so the stored head is the start of its head now.
fn same(stored: &str, head: &str) -> bool {
    head.starts_with(stored)
}

/// Where the stored offset points.
enum Place {
    File {
        path: PathBuf,
        size: u64,
        /// For a rotated file, the one to read once it is done: the next
        /// rotated one, or the records file.
        next: Option<PathBuf>,
        /// The bytes of the files after this one.
        later: u64,
    },
    Replaced(String),
}

/// The file the offset is in. It is the records file, or a rotated one with
/// the stored head. A file the offset no longer fits, or a file that is gone
/// before it was read to its end, was replaced: adding to the totals could
/// count requests twice or lose them.
fn locate(records: &Path, stored: Option<&str>, offset: u64) -> Result<Place, String> {
    let current = identity(records)?;
    let size_now = current.as_ref().map_or(0, |(_, size)| *size);
    let here = || -> Place {
        if size_now < offset {
            return Place::Replaced(format!(
                "{}: {size_now} bytes is less than the {offset} already read, so it was \
                 replaced: nothing is added, and deleting usage.db rebuilds the totals \
                 from the files there are",
                records.display()
            ));
        }
        Place::File {
            path: records.to_path_buf(),
            size: size_now,
            next: None,
            later: 0,
        }
    };
    let Some(stored) = stored else {
        // A database from before rotation, or nothing read yet.
        return Ok(here());
    };
    if current.as_ref().is_some_and(|(head, _)| same(stored, head)) {
        return Ok(here());
    }
    let rotated = rotated_files(records)?;
    let Some(pos) = rotated.iter().position(|(_, head, _)| same(stored, head)) else {
        if offset == 0 {
            // Nothing was read from the file that went, so nothing is lost.
            return Ok(here());
        }
        return Ok(Place::Replaced(format!(
            "{}: the file being read, {offset} bytes in, is gone or was replaced before \
             it was read to its end: nothing is added, and deleting usage.db rebuilds \
             the totals from the files there are",
            records.display()
        )));
    };
    let later = rotated[pos + 1..]
        .iter()
        .map(|(_, _, size)| *size)
        .fold(size_now, u64::saturating_add);
    let (path, _, size) = rotated[pos].clone();
    let next = rotated
        .get(pos + 1)
        .map_or_else(|| records.to_path_buf(), |(p, _, _)| p.clone());
    Ok(Place::File {
        path,
        size,
        next: Some(next),
        later,
    })
}

/// The rotated files beside `records`, oldest first: `records-<stamp>.jsonl`,
/// as the gateway names them, with their heads and sizes.
pub fn rotated_files(records: &Path) -> Result<Vec<(PathBuf, String, u64)>, String> {
    let dir = records.parent().unwrap_or(Path::new("."));
    let stem = records
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let prefix = format!("{stem}-");
    let mut out = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) || !name.ends_with(".jsonl") {
            continue;
        }
        let path = entry.path();
        if let Some((head, size)) = identity(&path)? {
            out.push((path, head, size));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// What one call took from the records file.
struct Piece {
    tally: Tally,
    /// How far the offset moves.
    taken: u64,
    behind_bytes: u64,
    /// Whether the read reached the end of the file.
    done: bool,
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
            done: false,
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
        done: reached_end,
    })
}

fn add_rows(tx: &Transaction<'_>, tally: &Tally) -> rusqlite::Result<()> {
    let mut add = tx.prepare_cached(ADD)?;
    for ((span, key, person, issue), t) in &tally.rows {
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
            // The column is text, which is how SQLite kept the number too.
            issue.map(|n| n.to_string()),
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

/// The most reads one turn of the loop makes to catch up: 2 GiB at
/// `MAX_READ_BYTES` each. Past that the budgets hold for a turn and the next
/// goes on from there.
const CATCH_UP_CALLS: usize = 64;

/// What the factories and pools spent this month, by day, from `usage.db`
/// beside `records`, brought up to date first. The loop runs as the
/// gateway's user, so it can. Any doubt is an error, and the loop holds what
/// has a budget: no records file, a line that did not read, a replaced file,
/// totals still catching up, or a `live.json` beside them that says the
/// gateway's records are not all it answered (`usage::records_trusted`), a
/// gap in them not yet reconciled among them. A line that did not read stays a doubt until
/// `usage.db` is deleted, as it was while the whole file was read each turn.
/// The gaps are read from `gaps.jsonl` itself, as well as from `live.json`,
/// and one that does not read is a doubt too. The tokens of the gaps a
/// person reconciled count against every budget
/// (`usage::Spending::add_reconciled`).
/// `seen` is the loop's own copy of the gaps waiting, kept in its state
/// (`usage::records_trusted`).
pub fn spending(
    records: &Path,
    now: DateTime<Utc>,
    seen: &mut Vec<gateway::records::Gap>,
) -> Result<Spending, String> {
    if identity(records)?.is_none() {
        return Err(format!("{}: no such file", records.display()));
    }
    let dir = records
        .parent()
        .filter(|d| d.is_dir())
        .ok_or_else(|| format!("{}: no state directory there", records.display()))?;
    let live = dir.join(gateway::live::FILE);
    let text = match std::fs::read_to_string(&live) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", live.display())),
    };
    let month = format!("{}-01", usage::month(&now));
    let start = chrono::NaiveDate::parse_from_str(&month, "%Y-%m-%d")
        .map_err(|e| format!("{month}: {e}"))?
        .and_time(chrono::NaiveTime::MIN)
        .and_utc();
    // The gaps file is read here, not only through `live.json`: one that
    // does not read holds the budgets as a gap would, until it reads.
    let gaps = gateway::records::read_gaps(records)
        .map_err(|e| format!("{e}: the budget is held until the gaps file reads"))?;
    usage::records_trusted(text.as_deref(), &live, gaps.as_deref(), seen, start, now)?;
    let mut store = Store::open(&dir.join("usage.db"))?;
    let mut reading = store.catch_up(records, MAX_READ_BYTES, now)?;
    for _ in 1..CATCH_UP_CALLS {
        if reading.behind_bytes == 0 || reading.first_error.is_some() {
            break;
        }
        reading = store.catch_up(records, MAX_READ_BYTES, now)?;
    }
    if let Some(e) = reading.first_error {
        return Err(e);
    }
    if reading.unreadable > 0 {
        return Err(format!(
            "{}: {} lines did not read",
            records.display(),
            reading.unreadable
        ));
    }
    if reading.behind_bytes > 0 {
        return Err(format!(
            "{}: still catching up, {} bytes left to read",
            records.display(),
            reading.behind_bytes
        ));
    }
    let mut spending = store.spent_since(&month)?;
    spending.add_reconciled(
        gaps.into_iter()
            .flatten()
            .filter_map(|(g, tokens)| Some((g, tokens?)))
            .collect(),
        start,
    );
    Ok(spending)
}

/// The whole of `usage --json` at `now`, for the records file at `records`,
/// of one factory only. `usage.db` and `live.json` sit beside it. A missing
/// state directory fails, and nothing is made in its place. Only a directory
/// that is there with no records file in it is a gateway that has written
/// nothing yet.
///
/// `factory` is the one the request named, and the only name the answer can
/// hold: the records of a mesh name every caller that used the gateway, so a
/// verb that printed them all would tell the caller about factories they did
/// not ask about. What a request cannot answer is a request refused: a name
/// that is not a factory of `[workshop]` never reaches here (industry's `gate::parse`).
pub fn answer_at(records: &Path, now: DateTime<Utc>, factory: &str) -> Result<Answer, String> {
    let dir = records
        .parent()
        .filter(|d| d.is_dir())
        .ok_or_else(|| format!("{}: no state directory there", records.display()))?;
    let mut store = Store::open(&dir.join("usage.db"))?;
    let reading = store.catch_up(records, MAX_READ_BYTES, now)?;
    let stored = store.stored(now, factory)?;
    let live = std::fs::read_to_string(dir.join(gateway::live::FILE)).ok();
    Ok(usage::answer(
        now,
        usage::read_live(live.as_deref(), now),
        reading.behind_bytes,
        &stored,
        reading.unreadable,
        reading.first_error,
        factory,
    ))
}

/// The ledger the loop's turn asks for its budgets (IND-G10 S1): the
/// gateway's `usage.db` beside its records file, brought up to date and
/// totalled for the month. rusqlite stays on this side, and the turn takes
/// what the budgets have spent from [`crate::tick::Totals`]. This file is not
/// the only place that knows the names of the gateway's files: `usage` and
/// the `industry` program hold some of them too. Any doubt here is
/// [`crate::tick::Totals::Unreadable`], said as the one line [`spending`]
/// says it in. The turn then counts every budget as spent.
pub struct UsageDb;

impl crate::tick::Ledger for UsageDb {
    fn month(
        &self,
        records: &Path,
        at: DateTime<Utc>,
        seen: &mut Vec<gateway::records::Gap>,
    ) -> crate::tick::Totals {
        spending(records, at, seen)
            .map_or_else(crate::tick::Totals::Unreadable, crate::tick::Totals::Known)
    }
}
