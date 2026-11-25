//! The memory's one SQLite file: its tables, and bringing an older one up to
//! date in place. The tables are `mw-mem`'s, column for column, so the file a
//! workshop has kept is read and written as it is, by the script's verbs and
//! by these alike.

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

use super::Stop;

/// What `strftime` writes for now, in UTC: the time every row carries.
pub const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// The lessons table, by name: a migration builds it beside the old one.
fn lessons_ddl(name: &str) -> String {
    format!(
        "CREATE TABLE IF NOT EXISTS {name} (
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
);"
    )
}

/// The lenses an audit takes (mw-mem's `audit`), and patrol: 1.x's patrol
/// rows are kept; nothing writes new ones.
const LENSES: &[&str] = &[
    "security",
    "error-handling",
    "type-safety",
    "performance",
    "architecture",
    "simplicity",
    "patrol",
];

fn audits_ddl(name: &str) -> String {
    let lenses = LENSES
        .iter()
        .map(|l| format!("'{l}'"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "CREATE TABLE IF NOT EXISTS {name} (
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

/// What an older memory lacks, each a step that adds it. SQLite cannot alter
/// a CHECK, so the lessons and audits tables are copied into new ones and
/// swapped in, with ids kept so lesson_cases still points at them.
struct Flags {
    traits: bool,
    trait_column: bool,
    trait_scope: bool,
    reviewed: bool,
    case_skills: bool,
    action_skills: bool,
    ask_options: bool,
    ask_subjects: bool,
    setting: bool,
    patrol: bool,
}

impl Flags {
    fn read(db: &Connection) -> rusqlite::Result<Flags> {
        db.query_row(
            "SELECT
    (SELECT count(*) FROM pragma_table_info('cases') WHERE name = 'traits'),
    (SELECT count(*) FROM pragma_table_info('lessons') WHERE name = 'trait'),
    (SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'lessons'
      AND sql LIKE '%''trait''%'),
    (SELECT count(*) FROM pragma_table_info('lessons') WHERE name = 'reviewed_at'),
    (SELECT count(*) FROM pragma_table_info('cases') WHERE name = 'skills'),
    (SELECT count(*) FROM pragma_table_info('actions') WHERE name = 'skills'),
    (SELECT count(*) FROM pragma_table_info('asks') WHERE name = 'options'),
    (SELECT count(*) = 4 FROM pragma_table_info('lessons')
      WHERE name IN ('setting', 'source', 'retired_at', 'retired_by')),
    (SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'audits'
      AND sql LIKE '%''patrol''%'),
    (SELECT count(*) = 2 FROM pragma_table_info('asks') WHERE name IN ('pr', 'restated_at'))",
            [],
            |r| {
                let f = |i| r.get::<_, i64>(i).map(|n| n == 1);
                Ok(Flags {
                    traits: f(0)?,
                    trait_column: f(1)?,
                    trait_scope: f(2)?,
                    reviewed: f(3)?,
                    case_skills: f(4)?,
                    action_skills: f(5)?,
                    ask_options: f(6)?,
                    setting: f(7)?,
                    patrol: f(8)?,
                    ask_subjects: f(9)?,
                })
            },
        )
    }

    fn steps(&self) -> String {
        let mut s = String::new();
        let mut add = |have: bool, step: &str| {
            if !have {
                s.push_str(step);
                s.push('\n');
            }
        };
        add(
            self.ask_options,
            "ALTER TABLE asks ADD COLUMN options TEXT NOT NULL DEFAULT '';",
        );
        add(
            self.ask_subjects,
            "ALTER TABLE asks ADD COLUMN pr INTEGER;
ALTER TABLE asks ADD COLUMN restated_at TEXT;",
        );
        add(
            self.case_skills,
            "ALTER TABLE cases ADD COLUMN skills TEXT NOT NULL DEFAULT '';",
        );
        add(
            self.action_skills,
            "ALTER TABLE actions ADD COLUMN skills TEXT NOT NULL DEFAULT '';",
        );
        add(
            self.traits,
            "ALTER TABLE cases ADD COLUMN traits TEXT NOT NULL DEFAULT '';",
        );
        add(
            self.trait_column,
            "ALTER TABLE lessons ADD COLUMN trait TEXT;",
        );
        add(
            self.reviewed,
            "ALTER TABLE lessons ADD COLUMN reviewed_at TEXT;",
        );
        add(
            self.setting,
            "ALTER TABLE lessons ADD COLUMN setting TEXT;
ALTER TABLE lessons ADD COLUMN source TEXT;
ALTER TABLE lessons ADD COLUMN retired_at TEXT;
ALTER TABLE lessons ADD COLUMN retired_by TEXT;",
        );
        if !self.trait_scope {
            s.push_str(&lessons_ddl("lessons_new"));
            s.push_str(
                "
INSERT INTO lessons_new (id, at, scope, industry, factory, topic, rule, why,
    seen, last_seen, status, trait, reviewed_at, setting, source, retired_at, retired_by)
  SELECT id, at, scope, industry, factory, topic, rule, why,
    seen, last_seen, status, trait, reviewed_at, setting, source, retired_at, retired_by
  FROM lessons;
DROP TABLE lessons;
ALTER TABLE lessons_new RENAME TO lessons;
",
            );
        }
        if !self.patrol {
            s.push_str(&audits_ddl("audits_new"));
            s.push_str(
                "
INSERT INTO audits_new (id, at, industry, factory, target, lens, rev, status, ended_at, findings)
  SELECT id, at, industry, factory, target, lens, rev, status, ended_at, findings FROM audits;
DROP TABLE audits;
ALTER TABLE audits_new RENAME TO audits;
",
            );
        }
        s
    }
}

/// Creates the tables a memory lacks and brings older ones up to date; safe
/// to repeat. Every row stays.
pub fn init(db: &Connection, shown: &Path) -> Result<(), Stop> {
    let create = format!(
        "{CREATE}\n{}\n{AFTER_LESSONS}\n{ASKS}\n{HOLDS}\n{}\n{TRIAGE}",
        lessons_ddl("lessons"),
        audits_ddl("audits")
    );
    db.execute_batch(&create).map_err(Stop::sql)?;
    let steps = Flags::read(db).map_err(Stop::sql)?.steps();
    if steps.is_empty() {
        return Ok(());
    }
    let migrate = format!("PRAGMA foreign_keys = OFF; BEGIN IMMEDIATE;\n{steps}COMMIT;");
    if db.execute_batch(&migrate).is_ok() {
        return Ok(());
    }
    let _ = db.execute_batch("ROLLBACK;");
    // Another run may have migrated it first.
    match Flags::read(db) {
        Ok(f) if f.steps().is_empty() => Ok(()),
        _ => Err(Stop::failed(format!(
            "could not bring {} up to date",
            shown.display()
        ))),
    }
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
