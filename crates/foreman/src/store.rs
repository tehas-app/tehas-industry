//! What industry-foreman keeps between restarts: each factory's chat lines, the
//! administrator's order of its queue, its events cursor, and the colours
//! of the token panel.
//!
//! Raw pi output is not kept here: it goes to `<state>/transcripts/` as it
//! came.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use crate::line::Line;
use crate::shift::ShiftEnd;
use crate::usage::Book;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS lines (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    line TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS lines_factory ON lines (factory, seq);
CREATE TABLE IF NOT EXISTS kv (
    factory TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (factory, key)
);
CREATE TABLE IF NOT EXISTS shifts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    started INTEGER NOT NULL,
    ended INTEGER,
    why TEXT,
    minutes INTEGER,
    peak INTEGER,
    skills TEXT
);
CREATE TABLE IF NOT EXISTS skill_reads (
    shift INTEGER NOT NULL REFERENCES shifts (id),
    path TEXT NOT NULL,
    count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (shift, path)
);
";

const ORDER: &str = "order";
const CURSOR: &str = "cursor";
/// The waits the last reports named, as JSON, so the page and a restart see
/// the same deck the session read from its own replies.
const WAITS: &str = "waits";
/// Under no factory: the landing page's colours are the whole industry's.
const COLOURS: (&str, &str) = ("", "usage colours");

pub struct Store {
    // A mutex, so sessions on other threads append while the web server
    // reads. Each call holds it for one short statement.
    db: Mutex<Connection>,
}

fn sqlerr(e: rusqlite::Error) -> String {
    format!("store: {e}")
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, String> {
        let db = Connection::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        // WAL lets the page read lines while a session appends them.
        db.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("{}: {e}", path.display()))?;
        db.busy_timeout(Duration::from_secs(5)).map_err(sqlerr)?;
        db.execute_batch(SCHEMA)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Store { db: Mutex::new(db) })
    }

    /// A new pi's shift, which runs the skills of `skills`. Its row stays
    /// open when pi crashes: no `ended` is how a crash shows.
    pub fn open_shift(
        &self,
        factory: &str,
        started: i64,
        skills: Option<&str>,
    ) -> Result<i64, String> {
        let db = self.db();
        db.execute(
            "INSERT INTO shifts (factory, started, skills) VALUES (?1, ?2, ?3)",
            params![factory, started, skills],
        )
        .map_err(sqlerr)?;
        Ok(db.last_insert_rowid())
    }

    pub fn close_shift(&self, id: i64, end: &ShiftEnd, ended: i64) -> Result<(), String> {
        let peak = i64::try_from(end.peak).unwrap_or(i64::MAX);
        self.db()
            .execute(
                "UPDATE shifts SET ended = ?2, why = ?3, minutes = ?4, peak = ?5 WHERE id = ?1",
                params![id, ended, end.why.as_str(), end.minutes, peak],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    pub fn add_skill_read(&self, shift: i64, path: &str) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT INTO skill_reads (shift, path, count) VALUES (?1, ?2, 1)
                 ON CONFLICT (shift, path) DO UPDATE SET count = count + 1",
                params![shift, path],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    /// What `shift` read, by path, with how many times.
    pub fn skill_reads(&self, shift: i64) -> Result<Vec<(String, i64)>, String> {
        let db = self.db();
        let mut q = db
            .prepare("SELECT path, count FROM skill_reads WHERE shift = ?1 ORDER BY path")
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![shift], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sqlerr)?;
        rows.collect::<Result<_, _>>().map_err(sqlerr)
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock leaves no statement half done:
        // SQLite rolls back what did not commit, so the connection is fine.
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keep `line` of `factory`, and return its sequence number. Numbers grow
    /// across all factories, so a page asks for what came after the last one
    /// it has.
    pub fn append(&self, factory: &str, line: &Line) -> Result<i64, String> {
        let json = serde_json::to_string(line).map_err(|e| format!("store: {e}"))?;
        let db = self.db();
        db.execute(
            "INSERT INTO lines (factory, line) VALUES (?1, ?2)",
            params![factory, json],
        )
        .map_err(sqlerr)?;
        Ok(db.last_insert_rowid())
    }

    /// Up to `limit` lines of `factory` after sequence number `after`, oldest
    /// first.
    pub fn since(&self, factory: &str, after: i64, limit: u32) -> Result<Vec<(i64, Line)>, String> {
        self.select(
            "SELECT seq, line FROM lines WHERE factory = ?1 AND seq > ?2
             ORDER BY seq LIMIT ?3",
            params![factory, after, limit],
        )
    }

    /// The last `limit` lines of `factory`, oldest first: what a restarted
    /// pi is told it said.
    pub fn recent(&self, factory: &str, limit: u32) -> Result<Vec<Line>, String> {
        let mut lines = self.select(
            "SELECT seq, line FROM lines WHERE factory = ?1
             ORDER BY seq DESC LIMIT ?2",
            params![factory, limit],
        )?;
        lines.reverse();
        Ok(lines.into_iter().map(|(_, l)| l).collect())
    }

    /// The sequence number just before `factory`'s last `n` lines, 0 when it
    /// has no more than `n`: where a new page starts, so it is not handed the
    /// whole history.
    pub fn before_last(&self, factory: &str, n: u32) -> Result<i64, String> {
        let got = self
            .db()
            .query_row(
                "SELECT seq FROM lines WHERE factory = ?1
                 ORDER BY seq DESC LIMIT 1 OFFSET ?2",
                params![factory, n],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?;
        Ok(got.unwrap_or(0))
    }

    /// The sequence number of `factory`'s last line, 0 when it has none.
    pub fn last_seq(&self, factory: &str) -> Result<i64, String> {
        self.db()
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) FROM lines WHERE factory = ?1",
                params![factory],
                |r| r.get(0),
            )
            .map_err(sqlerr)
    }

    /// Whether `factory`'s last question came after the administrator's
    /// last message: the tab's dot.
    pub fn waits_for_admin(&self, factory: &str) -> Result<bool, String> {
        let kind: Option<String> = self
            .db()
            .query_row(
                "SELECT json_extract(line, '$.kind') AS k FROM lines
                 WHERE factory = ?1 AND k IN ('question', 'admin')
                 ORDER BY seq DESC LIMIT 1",
                params![factory],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?;
        Ok(kind.as_deref() == Some("question"))
    }

    fn select(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<(i64, Line)>, String> {
        let db = self.db();
        let mut q = db.prepare(sql).map_err(sqlerr)?;
        let rows = q
            .query_map(args, |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(sqlerr)?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, json) = row.map_err(sqlerr)?;
            let line =
                serde_json::from_str(&json).map_err(|e| format!("store: line {seq}: {e}"))?;
            out.push((seq, line));
        }
        Ok(out)
    }

    /// The administrator's order of `factory`'s queue, empty when none was
    /// kept.
    pub fn order(&self, factory: &str) -> Result<queue::Order, String> {
        match self.get(factory, ORDER)? {
            None => Ok(queue::Order {
                priority: Vec::new(),
                epics: Vec::new(),
                loose: Vec::new(),
            }),
            // A kept order that does not read is an error, not an empty
            // order: an empty one would lose the administrator's priority.
            Some(json) => {
                serde_json::from_str(&json).map_err(|e| format!("store: order of {factory}: {e}"))
            }
        }
    }

    pub fn set_order(&self, factory: &str, o: &queue::Order) -> Result<(), String> {
        let json = serde_json::to_string(o).map_err(|e| format!("store: {e}"))?;
        self.set(factory, ORDER, &json)
    }

    /// Where `factory`'s events were last read to.
    pub fn cursor(&self, factory: &str) -> Result<Option<String>, String> {
        self.get(factory, CURSOR)
    }

    pub fn set_cursor(&self, factory: &str, cursor: &str) -> Result<(), String> {
        self.set(factory, CURSOR, cursor)
    }

    /// Which model holds which colour on the token panel, empty when none
    /// was kept.
    pub fn colours(&self) -> Result<Book, String> {
        match self.get(COLOURS.0, COLOURS.1)? {
            None => Ok(Book::default()),
            Some(json) => serde_json::from_str(&json).map_err(|e| format!("store: colours: {e}")),
        }
    }

    pub fn set_colours(&self, book: &Book) -> Result<(), String> {
        let json = serde_json::to_string(book).map_err(|e| format!("store: {e}"))?;
        self.set(COLOURS.0, COLOURS.1, &json)
    }

    /// What the reports say waits on the administrator, and the press that
    /// took a row. Held in the store because the session that reads the
    /// reports and the server that serves the page share the store and
    /// nothing else: a second copy would be a second answer.
    pub fn waits(&self, factory: &str) -> Result<crate::ask::Waits, String> {
        match self.get(factory, WAITS)? {
            Some(v) => serde_json::from_str(&v).map_err(|e| format!("store: waits: {e}")),
            None => Ok(crate::ask::Waits::default()),
        }
    }

    pub fn set_waits(&self, factory: &str, w: &crate::ask::Waits) -> Result<(), String> {
        let json = serde_json::to_string(w).map_err(|e| format!("store: {e}"))?;
        self.set(factory, WAITS, &json)
    }

    /// What the wizard did for `draft` of `login` on `factory`: the issue it
    /// filed, `{number, url}`, or `{pending: true}` when a press began and no
    /// issue was recorded. A retry returns the first and checks GitHub for
    /// the second.
    pub fn filed(
        &self,
        factory: &str,
        login: &str,
        draft: &str,
    ) -> Result<Option<serde_json::Value>, String> {
        match self.get(factory, &Self::draft_key(login, draft))? {
            Some(v) => serde_json::from_str(&v)
                .map(Some)
                .map_err(|e| format!("store: filed draft: {e}")),
            None => Ok(None),
        }
    }

    pub fn set_filed(
        &self,
        factory: &str,
        login: &str,
        draft: &str,
        row: &serde_json::Value,
    ) -> Result<(), String> {
        self.set(factory, &Self::draft_key(login, draft), &row.to_string())
    }

    /// Drops a draft's row: GitHub refused, so nothing was filed.
    pub fn forget_filed(&self, factory: &str, login: &str, draft: &str) -> Result<(), String> {
        self.db()
            .execute(
                "DELETE FROM kv WHERE factory = ?1 AND key = ?2",
                params![factory, Self::draft_key(login, draft)],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    fn draft_key(login: &str, draft: &str) -> String {
        format!("wizard-draft:{}:{draft}", login.to_ascii_lowercase())
    }

    /// Records that `login` changed issue `number` of `factory` at `at`.
    pub fn note_change(
        &self,
        factory: &str,
        number: u64,
        login: &str,
        at: i64,
    ) -> Result<(), String> {
        let mut all = self.changes(factory, number)?;
        all.push(serde_json::json!({ "login": login, "at": at }));
        self.set(
            factory,
            &format!("wizard-change:{number}"),
            &serde_json::Value::Array(all).to_string(),
        )
    }

    /// The changes noted for issue `number`, oldest first.
    pub fn changes(&self, factory: &str, number: u64) -> Result<Vec<serde_json::Value>, String> {
        match self.get(factory, &format!("wizard-change:{number}"))? {
            Some(v) => serde_json::from_str(&v).map_err(|e| format!("store: changes: {e}")),
            None => Ok(Vec::new()),
        }
    }

    fn get(&self, factory: &str, key: &str) -> Result<Option<String>, String> {
        self.db()
            .query_row(
                "SELECT value FROM kv WHERE factory = ?1 AND key = ?2",
                params![factory, key],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)
    }

    fn set(&self, factory: &str, key: &str, value: &str) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT INTO kv (factory, key, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT (factory, key) DO UPDATE SET value = excluded.value",
                params![factory, key, value],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }
}
