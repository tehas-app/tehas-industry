//! The engineer's own SQLite store (spec, "Where scores are kept"): the
//! cursor of each factory, the cycles found and the queue they form, the
//! scores, and the tokens spent each UTC day. It sits in the state
//! directory, outside the release, so an upgrade keeps it. Reasons and
//! evidence quote cycle records, so the file is its owner's alone.
//!
//! A cycle's `state` is one of:
//!
//! - `found`: merged, its cycle not yet asked for. `waiting_since` and
//!   `why_waiting` say since when and why the factory has not answered.
//! - `queued`: its cycle is `session`, waiting to be scored.
//! - `unscored`: no score will come; `reason` says why.
//! - `scored`: its scores are in `scores`.
//!
//! Cycle findings ([`crate::findings`]) keep their own cursor of each
//! factory in `findings_cursors` and the last pass of each in
//! `findings_passes`. Those two tables only add to the schema, so a store
//! of an earlier build gains them when it opens and readers of the scores
//! are not refused.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::OpenOptions;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use crate::decide::{Pull, Queued};
use crate::tally::Outcome;

/// The schema this build writes, in SQLite's `user_version`. A store of a
/// newer schema is refused rather than written by an older build.
pub const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS cursors (
    factory TEXT PRIMARY KEY,
    merged_since INTEGER NOT NULL,
    read_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS cycles (
    factory TEXT NOT NULL,
    pr INTEGER NOT NULL,
    issue INTEGER NOT NULL,
    url TEXT NOT NULL,
    merged_at INTEGER NOT NULL,
    found_at INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('found', 'queued', 'unscored', 'scored')),
    session TEXT,
    reason TEXT,
    waiting_since INTEGER,
    why_waiting TEXT,
    PRIMARY KEY (factory, pr)
);
CREATE INDEX IF NOT EXISTS cycles_state ON cycles (state, merged_at);
CREATE TABLE IF NOT EXISTS scores (
    factory TEXT NOT NULL,
    pr INTEGER NOT NULL,
    rubric TEXT NOT NULL,
    rubric_commit TEXT NOT NULL,
    label TEXT,
    score REAL CHECK (score IS NULL OR (score >= 0 AND score <= 1)),
    passed INTEGER CHECK (passed IS NULL OR passed IN (0, 1)),
    state TEXT NOT NULL CHECK (state IN ('checked', 'disputed', 'unscored')),
    reason TEXT NOT NULL,
    evidence TEXT NOT NULL DEFAULT '[]',
    score_model TEXT,
    check_model TEXT,
    context TEXT NOT NULL DEFAULT '{}',
    run_seconds INTEGER,
    tokens INTEGER,
    scored_at INTEGER NOT NULL,
    PRIMARY KEY (factory, pr, rubric, rubric_commit),
    FOREIGN KEY (factory, pr) REFERENCES cycles (factory, pr)
);
CREATE TABLE IF NOT EXISTS spend (
    day INTEGER PRIMARY KEY,
    tokens INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS findings_cursors (
    factory TEXT PRIMARY KEY,
    ended_after INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS findings_passes (
    factory TEXT PRIMARY KEY,
    at INTEGER NOT NULL,
    read INTEGER NOT NULL,
    filed INTEGER NOT NULL,
    commented INTEGER NOT NULL,
    dropped INTEGER NOT NULL,
    held TEXT,
    failed TEXT
);
";

/// The last cycle findings pass of one factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingsPass {
    pub factory: String,
    pub at: i64,
    pub read: u64,
    pub filed: u64,
    pub commented: u64,
    pub dropped: u64,
    /// Why no pass ran, when none did.
    pub held: Option<String>,
    /// What failed in the filing, joined on one line.
    pub failed: Option<String>,
}

/// A cycle the store holds as `found`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub factory: String,
    pub pr: u64,
    pub issue: u64,
    pub url: String,
    pub merged_at: i64,
}

/// One cycle as the store holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle {
    pub factory: String,
    pub pr: u64,
    pub issue: u64,
    pub state: String,
    pub session: Option<String>,
    pub reason: Option<String>,
    pub waiting_since: Option<i64>,
    pub why_waiting: Option<String>,
}

/// One score to write: a cycle's result against one rubric.
#[derive(Clone, Debug)]
pub struct NewScore<'a> {
    pub rubric: &'a str,
    pub rubric_commit: &'a str,
    pub outcome: &'a Outcome,
    pub score_model: &'a str,
    pub check_model: &'a str,
    pub context: &'a serde_json::Value,
    pub run_seconds: Option<u64>,
    pub tokens: Option<u64>,
}

/// One score as the store holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub rubric: String,
    pub rubric_commit: String,
    pub label: Option<String>,
    pub score: Option<f64>,
    pub passed: Option<bool>,
    pub state: String,
    pub reason: String,
    /// The pieces of evidence and what the check said of each, as JSON.
    pub evidence: String,
    pub score_model: Option<String>,
    pub check_model: Option<String>,
}

pub struct Store {
    pub(crate) db: Connection,
}

pub(crate) fn sqlerr(e: rusqlite::Error) -> String {
    format!("store: {e}")
}

// SQLite keeps integers as i64 and the store's numbers are u64. Every number
// crosses between the two through these, so one out of range refuses its row
// by field and row instead of a bare number from rusqlite.

/// `n`, the `field` of `row`, as SQLite keeps it.
fn int(n: u64, field: &str, row: impl Display) -> Result<i64, String> {
    i64::try_from(n).map_err(|_| format!("store: {field} {n} of {row} is too large to keep"))
}

/// `n`, the `field` of `row` as SQLite kept it, as the store's number.
fn unsigned(n: i64, field: &str, row: impl Display) -> Result<u64, String> {
    u64::try_from(n).map_err(|_| format!("store: {field} {n} of {row} is below zero"))
}

impl Store {
    /// The store at `path`, made with its schema when new. The file is made
    /// mode 600, and an existing one anyone else can read is refused.
    pub fn open(path: &Path) -> Result<Store, String> {
        let at = path.display();
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("{at}: {e}"))?;
        let mode = std::fs::metadata(path)
            .map_err(|e| format!("{at}: {e}"))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(format!(
                "{at}: the store quotes cycle records, so it must be mode 600"
            ));
        }
        let db = Connection::open(path).map_err(|e| format!("{at}: {e}"))?;
        db.busy_timeout(Duration::from_secs(5)).map_err(sqlerr)?;
        db.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("{at}: {e}"))?;
        db.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| format!("{at}: {e}"))?;
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(|e| format!("{at}: {e}"))?;
        if version > SCHEMA_VERSION {
            return Err(format!(
                "{at}: the store's schema is {version}, newer than this build's {SCHEMA_VERSION}; run the release that wrote it"
            ));
        }
        db.execute_batch(SCHEMA).map_err(|e| format!("{at}: {e}"))?;
        db.pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(|e| format!("{at}: {e}"))?;
        Ok(Store { db })
    }

    /// Where the factory's next read starts, or None before its first.
    pub fn cursor(&self, factory: &str) -> Result<Option<i64>, String> {
        self.db
            .query_row(
                "SELECT merged_since FROM cursors WHERE factory = ?1",
                [factory],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)
    }

    /// One read's result, in one transaction: each kept pull request as
    /// `found` for `issue` (one the store already holds is left as it is),
    /// and the cursor moved to `cursor`. A failure leaves both as they were,
    /// so the next read asks for the same pull requests again.
    pub fn record_read(
        &mut self,
        factory: &str,
        kept: &[(Pull, u64)],
        cursor: i64,
        now: i64,
    ) -> Result<usize, String> {
        let tx = self.db.transaction().map_err(sqlerr)?;
        let mut added = 0;
        for (p, issue) in kept {
            added += tx
                .execute(
                    "INSERT OR IGNORE INTO cycles (factory, pr, issue, url, merged_at, found_at, state)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'found')",
                    params![
                        factory,
                        int(p.number, "pr", format_args!("cycle {factory} #{}", p.number))?,
                        int(*issue, "issue", format_args!("cycle {factory} #{}", p.number))?,
                        p.url,
                        p.merged_at,
                        now
                    ],
                )
                .map_err(sqlerr)?;
        }
        tx.execute(
            "INSERT INTO cursors (factory, merged_since, read_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (factory) DO UPDATE SET merged_since = MAX(merged_since, ?2), read_at = ?3",
            params![factory, cursor, now],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)?;
        Ok(added)
    }

    /// The factory's cycles not yet matched to a run, merged first.
    pub fn found(&self, factory: &str) -> Result<Vec<Found>, String> {
        let mut q = self
            .db
            .prepare(
                "SELECT factory, pr, issue, url, merged_at FROM cycles
                 WHERE factory = ?1 AND state = 'found' ORDER BY merged_at, pr",
            )
            .map_err(sqlerr)?;
        let rows: Vec<(String, i64, i64, String, i64)> = q
            .query_map([factory], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map_err(sqlerr)?
            .collect::<Result<_, _>>()
            .map_err(sqlerr)?;
        rows.into_iter()
            .map(|(factory, pr, issue, url, merged_at)| {
                let row = format!("cycle {factory} #{pr}");
                Ok(Found {
                    pr: unsigned(pr, "pr", &row)?,
                    issue: unsigned(issue, "issue", &row)?,
                    factory,
                    url,
                    merged_at,
                })
            })
            .collect()
    }

    /// A found cycle's run is `session`: it joins the queue.
    pub fn queue(&self, factory: &str, pr: u64, session: &str) -> Result<(), String> {
        self.set(
            "UPDATE cycles SET state = 'queued', session = ?3, waiting_since = NULL, why_waiting = NULL
             WHERE factory = ?1 AND pr = ?2 AND state = 'found'",
            factory,
            pr,
            session,
        )
    }

    /// A found or queued cycle will not be scored, for `reason`.
    pub fn unscored(&self, factory: &str, pr: u64, reason: &str) -> Result<(), String> {
        self.set(
            "UPDATE cycles SET state = 'unscored', reason = ?3, waiting_since = NULL, why_waiting = NULL
             WHERE factory = ?1 AND pr = ?2 AND state IN ('found', 'queued')",
            factory,
            pr,
            reason,
        )
    }

    /// A found cycle waits, for `why`. The first time it waited is kept, so
    /// the status can say since when.
    pub fn wait(&self, factory: &str, pr: u64, why: &str, now: i64) -> Result<(), String> {
        self.db
            .execute(
                "UPDATE cycles SET waiting_since = COALESCE(waiting_since, ?3), why_waiting = ?4
                 WHERE factory = ?1 AND pr = ?2 AND state = 'found'",
                params![
                    factory,
                    int(pr, "pr", format_args!("cycle {factory} #{pr}"))?,
                    now,
                    why
                ],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    fn set(&self, sql: &str, factory: &str, pr: u64, text: &str) -> Result<(), String> {
        self.db
            .execute(
                sql,
                params![
                    factory,
                    int(pr, "pr", format_args!("cycle {factory} #{pr}"))?,
                    text
                ],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    /// The queue: every cycle waiting to be scored, merged first.
    pub fn queued(&self) -> Result<Vec<Queued>, String> {
        let mut q = self
            .db
            .prepare(
                "SELECT factory, pr, merged_at FROM cycles WHERE state = 'queued'
                 ORDER BY merged_at, factory, pr",
            )
            .map_err(sqlerr)?;
        let rows: Vec<(String, i64, i64)> = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(sqlerr)?
            .collect::<Result<_, _>>()
            .map_err(sqlerr)?;
        rows.into_iter()
            .map(|(factory, pr, merged_at)| {
                Ok(Queued {
                    pr: unsigned(pr, "pr", format_args!("cycle {factory} #{pr}"))?,
                    factory,
                    merged_at,
                })
            })
            .collect()
    }

    /// One cycle, or None when the store has none of that number.
    pub fn cycle(&self, factory: &str, pr: u64) -> Result<Option<Cycle>, String> {
        let row = format!("cycle {factory} #{pr}");
        let read = self
            .db
            .query_row(
                "SELECT factory, pr, issue, state, session, reason, waiting_since, why_waiting
                 FROM cycles WHERE factory = ?1 AND pr = ?2",
                params![factory, int(pr, "pr", &row)?],
                |r| {
                    Ok((
                        r.get::<_, i64>(2)?,
                        r.get(0)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                    ))
                },
            )
            .optional()
            .map_err(sqlerr)?;
        read.map(
            |(issue, factory, state, session, reason, waiting_since, why_waiting)| {
                Ok(Cycle {
                    factory,
                    pr,
                    issue: unsigned(issue, "issue", &row)?,
                    state,
                    session,
                    reason,
                    waiting_since,
                    why_waiting,
                })
            },
        )
        .transpose()
    }

    /// How many cycles are in each state, and the unscored ones by reason
    /// under `unscored: <reason>`: what `industry status` will say.
    pub fn counts(&self) -> Result<BTreeMap<String, u64>, String> {
        let mut q = self
            .db
            .prepare(
                "SELECT CASE WHEN state = 'unscored' THEN 'unscored: ' || reason ELSE state END,
                        COUNT(*)
                 FROM cycles GROUP BY 1",
            )
            .map_err(sqlerr)?;
        let rows: Vec<(String, i64)> = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sqlerr)?
            .collect::<Result<_, _>>()
            .map_err(sqlerr)?;
        rows.into_iter()
            .map(|(state, n)| {
                let n = unsigned(n, "count", format_args!("state {state}"))?;
                Ok((state, n))
            })
            .collect()
    }

    /// A queued cycle's scores, one per rubric, in one transaction with the
    /// cycle becoming `scored`. A cycle that is not queued, or no scores,
    /// writes nothing.
    pub fn record_scores(
        &mut self,
        factory: &str,
        pr: u64,
        scores: &[NewScore],
        now: i64,
    ) -> Result<(), String> {
        if scores.is_empty() {
            return Err(format!("store: no scores for {factory} #{pr}"));
        }
        let row = format!("cycle {factory} #{pr}");
        let tx = self.db.transaction().map_err(sqlerr)?;
        let moved = tx
            .execute(
                "UPDATE cycles SET state = 'scored' WHERE factory = ?1 AND pr = ?2 AND state = 'queued'",
                params![factory, int(pr, "pr", &row)?],
            )
            .map_err(sqlerr)?;
        if moved != 1 {
            return Err(format!("store: {factory} #{pr} is not queued"));
        }
        for s in scores {
            let (label, score, passed, state, reason) = match s.outcome {
                Outcome::Scored {
                    label,
                    score,
                    passed,
                    state,
                    reason,
                    ..
                } => (
                    Some(label.as_str()),
                    Some(*score),
                    Some(*passed),
                    state.as_str(),
                    reason.as_str(),
                ),
                Outcome::Unscored { reason } => (None, None, None, "unscored", reason.as_str()),
            };
            let of = format!("score {} of {row}", s.rubric);
            let opt = |n: Option<u64>, field| n.map(|n| int(n, field, &of)).transpose();
            tx.execute(
                "INSERT INTO scores (factory, pr, rubric, rubric_commit, label, score, passed, state,
                                     reason, evidence, score_model, check_model, context,
                                     run_seconds, tokens, scored_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                params![
                    factory,
                    int(pr, "pr", &row)?,
                    s.rubric,
                    s.rubric_commit,
                    label,
                    score,
                    passed,
                    state,
                    reason,
                    s.outcome.evidence_json().to_string(),
                    s.score_model,
                    s.check_model,
                    s.context.to_string(),
                    opt(s.run_seconds, "run_seconds")?,
                    opt(s.tokens, "tokens")?,
                    now
                ],
            )
            .map_err(sqlerr)?;
        }
        tx.commit().map_err(sqlerr)
    }

    /// A cycle's scores, by rubric.
    pub fn scores(&self, factory: &str, pr: u64) -> Result<Vec<Score>, String> {
        let mut q = self
            .db
            .prepare(
                "SELECT rubric, rubric_commit, label, score, passed, state, reason, evidence,
                        score_model, check_model
                 FROM scores WHERE factory = ?1 AND pr = ?2 ORDER BY rubric, rubric_commit",
            )
            .map_err(sqlerr)?;
        q.query_map(
            params![
                factory,
                int(pr, "pr", format_args!("cycle {factory} #{pr}"))?
            ],
            |r| {
                Ok(Score {
                    rubric: r.get(0)?,
                    rubric_commit: r.get(1)?,
                    label: r.get(2)?,
                    score: r.get(3)?,
                    passed: r.get(4)?,
                    state: r.get(5)?,
                    reason: r.get(6)?,
                    evidence: r.get(7)?,
                    score_model: r.get(8)?,
                    check_model: r.get(9)?,
                })
            },
        )
        .map_err(sqlerr)?
        .collect::<Result<_, _>>()
        .map_err(sqlerr)
    }

    /// The tokens scoring spent on UTC day `day`.
    pub fn spent(&self, day: i64) -> Result<u64, String> {
        let n: Option<i64> = self
            .db
            .query_row("SELECT tokens FROM spend WHERE day = ?1", [day], |r| {
                r.get(0)
            })
            .optional()
            .map_err(sqlerr)?;
        // A count below zero is a store gone wrong, not a day with room to spend.
        n.map(|n| unsigned(n, "tokens", format_args!("spend of day {day}")))
            .transpose()
            .map(|n| n.unwrap_or(0))
    }

    /// Where the factory's next cycle findings read starts: the end of the
    /// last stopped cycle read. None before its first.
    pub fn findings_cursor(&self, factory: &str) -> Result<Option<i64>, String> {
        self.db
            .query_row(
                "SELECT ended_after FROM findings_cursors WHERE factory = ?1",
                [factory],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)
    }

    /// One factory's findings pass at `now`, and its new cursor when it read
    /// cycles, in one transaction.
    pub fn record_findings(
        &mut self,
        factory: &str,
        done: &crate::findings::Done,
        cursor: Option<i64>,
        now: i64,
    ) -> Result<(), String> {
        let n = |v: usize, f: &str| {
            i64::try_from(v).map_err(|_| format!("store: {f} {v} of {factory} is too large"))
        };
        let failed = (!done.failed.is_empty()).then(|| done.failed.join("; "));
        let tx = self.db.transaction().map_err(sqlerr)?;
        tx.execute(
            "INSERT INTO findings_passes
                 (factory, at, read, filed, commented, dropped, held, failed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (factory) DO UPDATE SET at = ?2, read = ?3, filed = ?4,
                 commented = ?5, dropped = ?6, held = ?7, failed = ?8",
            params![
                factory,
                now,
                n(done.read, "read")?,
                n(done.filed, "filed")?,
                n(done.commented, "commented")?,
                n(done.dropped, "dropped")?,
                done.held,
                failed,
            ],
        )
        .map_err(sqlerr)?;
        if let Some(c) = cursor {
            tx.execute(
                "INSERT INTO findings_cursors (factory, ended_after) VALUES (?1, ?2)
                 ON CONFLICT (factory) DO UPDATE SET ended_after = ?2",
                params![factory, c],
            )
            .map_err(sqlerr)?;
        }
        tx.commit().map_err(sqlerr)
    }

    /// The last findings pass of each factory, by name. A store an earlier
    /// build wrote, read only, has none.
    pub fn findings_passes(&self) -> Result<Vec<FindingsPass>, String> {
        let has: bool = self
            .db
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'findings_passes'",
                [],
                |r| r.get(0),
            )
            .map_err(sqlerr)?;
        if !has {
            return Ok(Vec::new());
        }
        let mut q = self
            .db
            .prepare(
                "SELECT factory, at, read, filed, commented, dropped, held, failed
                 FROM findings_passes ORDER BY factory",
            )
            .map_err(sqlerr)?;
        let count = |v: i64| u64::try_from(v).unwrap_or(0);
        q.query_map([], |r| {
            Ok(FindingsPass {
                factory: r.get(0)?,
                at: r.get(1)?,
                read: count(r.get(2)?),
                filed: count(r.get(3)?),
                commented: count(r.get(4)?),
                dropped: count(r.get(5)?),
                held: r.get(6)?,
                failed: r.get(7)?,
            })
        })
        .map_err(sqlerr)?
        .collect::<Result<_, _>>()
        .map_err(sqlerr)
    }

    /// Adds `tokens` to what day `day` spent.
    pub fn spend(&self, day: i64, tokens: u64) -> Result<(), String> {
        self.db
            .execute(
                "INSERT INTO spend (day, tokens) VALUES (?1, ?2)
                 ON CONFLICT (day) DO UPDATE SET tokens = tokens + ?2",
                params![
                    day,
                    int(tokens, "tokens", format_args!("spend of day {day}"))?
                ],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    /// A whole copy of the store at `to`, consistent while the service
    /// writes: what the archive keeps. `to` must not exist yet.
    pub fn copy_to(&self, to: &Path) -> Result<(), String> {
        let to_text = to
            .to_str()
            .ok_or_else(|| format!("{}: not a path SQLite can take", to.display()))?;
        self.db
            .execute("VACUUM INTO ?1", [to_text])
            .map_err(|e| format!("{}: {e}", to.display()))?;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("{}: {e}", to.display()))
    }
}
