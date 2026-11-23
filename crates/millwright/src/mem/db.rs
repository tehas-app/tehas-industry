//! The memory's one SQLite file: its tables, and the refusal of one from
//! before millwright 1.0. The tables are `mw-mem`'s, column for column, so
//! the file a workshop has kept is read and written as it is, by the
//! script's verbs and by these alike.

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

use super::Stop;

/// What `strftime` writes for now, in UTC: the time every row carries.
pub const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

const LESSONS: &str = "CREATE TABLE IF NOT EXISTS lessons (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('global', 'industry', 'factory', 'trait')),
  industry TEXT,
  factory TEXT,
  topic TEXT NOT NULL,
  rule TEXT NOT NULL,
  why TEXT NOT NULL,
  seen INTEGER NOT NULL DEFAULT 1,
  last_seen TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'candidate'
    CHECK (status IN ('candidate', 'adopted', 'retired')),
  trait TEXT CHECK ((scope = 'trait') = (trait IS NOT NULL)),
  reviewed_at TEXT,
  setting TEXT,
  source TEXT,
  retired_at TEXT,
  retired_by TEXT
);";

/// The lenses an audit takes, and patrol, which is only a lock (mw-mem's
/// `audit`).
const LENSES: &[&str] = &[
    "security",
    "error-handling",
    "type-safety",
    "performance",
    "architecture",
    "simplicity",
    "patrol",
];

fn audits() -> String {
    let lenses = LENSES
        .iter()
        .map(|l| format!("'{l}'"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "CREATE TABLE IF NOT EXISTS audits (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  target TEXT NOT NULL,
  lens TEXT NOT NULL CHECK (lens IN ({lenses})),
  rev TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'done', 'abandoned')),
  ended_at TEXT,
  findings TEXT NOT NULL DEFAULT ''
);"
    )
}

const CREATE: &str = "CREATE TABLE IF NOT EXISTS cases (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  issue INTEGER NOT NULL,
  signal TEXT NOT NULL,
  cause TEXT NOT NULL,
  action TEXT NOT NULL,
  evidence TEXT NOT NULL DEFAULT '',
  outcome TEXT NOT NULL DEFAULT 'pending',
  outcome_at TEXT,
  pr INTEGER,
  note TEXT NOT NULL DEFAULT '',
  traits TEXT NOT NULL DEFAULT '',
  skills TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS cases_signal ON cases (signal);
CREATE INDEX IF NOT EXISTS cases_issue ON cases (industry, factory, issue);";

const AFTER_LESSONS: &str = "CREATE TABLE IF NOT EXISTS lesson_cases (
  lesson INTEGER NOT NULL REFERENCES lessons (id),
  case_id INTEGER NOT NULL REFERENCES cases (id),
  PRIMARY KEY (lesson, case_id)
);
CREATE TABLE IF NOT EXISTS actions (
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  issue INTEGER NOT NULL,
  verb TEXT NOT NULL,
  detail TEXT NOT NULL,
  skills TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS observations (
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  key TEXT NOT NULL,
  value TEXT NOT NULL
);";

const ASKS: &str = "CREATE TABLE IF NOT EXISTS asks (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  issue INTEGER NOT NULL,
  question TEXT NOT NULL,
  options TEXT NOT NULL DEFAULT '',
  answer TEXT,
  answered_at TEXT,
  pr INTEGER,
  restated_at TEXT
);";

const HOLDS: &str = "CREATE TABLE IF NOT EXISTS holds (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('all', 'factory', 'issues')),
  target TEXT CHECK ((scope = 'all') = (target IS NULL)),
  issues TEXT CHECK ((scope = 'issues') = (issues IS NOT NULL)),
  who TEXT NOT NULL CHECK (who != ''),
  lifts_when TEXT NOT NULL CHECK (lifts_when != ''),
  text TEXT NOT NULL,
  lifted_at TEXT,
  lifted_by TEXT
);";

const TRIAGE: &str = "CREATE TABLE IF NOT EXISTS triage (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  item INTEGER NOT NULL,
  verdict TEXT NOT NULL CHECK (verdict IN ('fixed','moot','duplicate','batch','factory','by-hand','other-team','split','owner','security')),
  source TEXT NOT NULL CHECK (source IN ('millwright', 'loop', 'other')),
  filed_at TEXT NOT NULL,
  planned TEXT NOT NULL,
  security INTEGER NOT NULL DEFAULT 0,
  ticket TEXT,
  applied_at TEXT,
  outcome TEXT CHECK (outcome IN ('shipped', 'dropped', 'merged')),
  outcome_at TEXT,
  note TEXT NOT NULL DEFAULT ''
);";

/// How many things a memory lacks that every one millwright 1.0 opened has:
/// a column 0.x added to a table that is there, the `trait` scope of a
/// lesson, the `patrol` lens of an audit. A table that is not there counts
/// for nothing, since `init` makes it whole.
///
/// Every release up to 1.0.x added these to an older memory each time it
/// opened one. Industry 2.0 updates from 1.0.x only, so it adds nothing, and
/// this is the one question that tells such a memory from one it can read.
const OLDER: &str = "
WITH need (tbl, col) AS (VALUES
    ('cases', 'traits'), ('cases', 'skills'), ('actions', 'skills'),
    ('asks', 'options'), ('asks', 'pr'), ('asks', 'restated_at'),
    ('lessons', 'trait'), ('lessons', 'reviewed_at'), ('lessons', 'setting'),
    ('lessons', 'source'), ('lessons', 'retired_at'), ('lessons', 'retired_by'))
SELECT
    (SELECT count(*) FROM need
      JOIN sqlite_master m ON m.type = 'table' AND m.name = need.tbl
      WHERE NOT EXISTS
        (SELECT 1 FROM pragma_table_info(need.tbl) c WHERE c.name = need.col))
  + (SELECT count(*) FROM sqlite_master WHERE type = 'table'
      AND ((name = 'lessons' AND sql NOT LIKE '%''trait''%')
        OR (name = 'audits' AND sql NOT LIKE '%''patrol''%')))";

/// Creates the tables a memory lacks; safe to repeat. A memory from before
/// millwright 1.0 is refused before anything in it changes: it may be the
/// one on a person's laptop, which no 1.0.x release has opened.
pub fn init(db: &Connection, shown: &Path) -> Result<(), Stop> {
    let lacks: i64 = db.query_row(OLDER, [], |r| r.get(0)).map_err(Stop::sql)?;
    if lacks != 0 {
        return Err(Stop::failed(format!(
            "{} is a memory from before millwright 1.0, and 2.0 does not bring one up to \
             date: run `mw-mem init` with industry 1.0.x's industry-millwright on it once, \
             then this again",
            shown.display()
        )));
    }
    let create = format!(
        "{CREATE}\n{LESSONS}\n{AFTER_LESSONS}\n{ASKS}\n{HOLDS}\n{}\n{TRIAGE}",
        audits()
    );
    db.execute_batch(&create).map_err(Stop::sql)
}

/// Opens the memory at `path`, making its folder and tables when they are
/// missing, and waits 5 s for a lock as `mw-mem` does.
pub fn open(path: &Path) -> Result<Connection, Stop> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| Stop::failed(format!("{}: {e}", dir.display())))?;
    }
    let db = Connection::open(path).map_err(Stop::sql)?;
    db.busy_timeout(Duration::from_secs(5)).map_err(Stop::sql)?;
    init(&db, path)?;
    Ok(db)
}
