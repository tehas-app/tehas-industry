//! What the wizard keeps: each person's drafts per factory, the talk that
//! shaped them, and what was used, for the limits. Nobody but the person
//! sees a draft, so every read the server makes names the factory and the
//! login (spec, "Drafts").
//!
//! A login is kept in lowercase, as GitHub's are the same in any case.

use std::fs::{self, OpenOptions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

use factory_api::Shaping;

use crate::decide::{self, Count, DraftRow, Expiry, Kind, WINDOW_SECS};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS drafts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    login TEXT NOT NULL,
    kind TEXT NOT NULL,
    part TEXT,
    title TEXT,
    body TEXT,
    touched INTEGER NOT NULL,
    kept INTEGER NOT NULL DEFAULT 0,
    filed_number INTEGER,
    filed_url TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    tokens INTEGER NOT NULL DEFAULT 0,
    searched INTEGER NOT NULL DEFAULT 0,
    token TEXT,
    shaped_with TEXT
);
CREATE INDEX IF NOT EXISTS drafts_owner ON drafts (factory, login);
CREATE TABLE IF NOT EXISTS lines (
    draft INTEGER NOT NULL REFERENCES drafts (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    who TEXT NOT NULL,
    text TEXT NOT NULL,
    step INTEGER NOT NULL,
    superseded INTEGER NOT NULL DEFAULT 0,
    choices TEXT,
    issue INTEGER,
    PRIMARY KEY (draft, seq)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS ticket_versions (
    draft INTEGER NOT NULL REFERENCES drafts (id) ON DELETE CASCADE,
    n INTEGER NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    part TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    shaped TEXT,
    shaped_with TEXT,
    PRIMARY KEY (draft, n)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS uses (
    factory TEXT NOT NULL,
    login TEXT NOT NULL,
    at INTEGER NOT NULL,
    what TEXT NOT NULL,
    amount INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS uses_at ON uses (at);
";

const DAY_SECS: i64 = 86_400;
/// What was used is kept two days: the limits read today and ten minutes.
const USES_KEEP_SECS: i64 = 2 * DAY_SECS;
/// A new draft's token: random, so a draft's filing key is not that of a
/// draft with the same id in a store made again.
const NEW_TOKEN: &str = "lower(hex(randomblob(16)))";
/// The most one model call may add. A server's figure is not trusted to fit.
const TOKENS_MAX: u64 = 1 << 40;

fn sqlerr(e: rusqlite::Error) -> String {
    format!("store: {e}")
}

/// Adds `column` to `table` of a store made before it had one. The names
/// are this file's own, never a caller's.
fn add_column(db: &Connection, table: &str, column: &str, kind: &str) -> Result<(), String> {
    let has: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
            params![table, column],
            |r| r.get(0),
        )
        .map_err(sqlerr)?;
    if has == 0 {
        db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))
            .map_err(sqlerr)?;
    }
    Ok(())
}

/// A count as it was kept. One that does not fit reads as more than any
/// limit, never as nothing.
fn big(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(u64::MAX)
}

fn small(v: i64) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// A JSON list of strings as it was kept; none for NULL.
fn list(kept: Option<String>) -> Vec<String> {
    kept.and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// One ticket the review card showed, as the model proposed it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TicketVersion {
    /// 1 for the first card of the draft.
    pub n: u32,
    pub at: i64,
    pub kind: String,
    pub part: String,
    pub title: String,
    pub body: String,
    /// `<plugin>@<commit>:<id>` of each plugin skill in the turn's prompt.
    pub shaped: Vec<String>,
    /// The labels of those skills' plugins: "Shaped with" on the card.
    pub shaped_with: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    /// What the person wrote.
    Person,
    /// What the model answered.
    Wizard,
    /// What the service said: a limit, a failure.
    Note,
    /// The ticket text changed; its title is the line's text.
    Card,
}

impl Who {
    fn word(self) -> &'static str {
        match self {
            Who::Person => "person",
            Who::Wizard => "wizard",
            Who::Note => "note",
            Who::Card => "card",
        }
    }

    fn of(word: &str) -> Result<Who, String> {
        match word {
            "person" => Ok(Who::Person),
            "wizard" => Ok(Who::Wizard),
            "note" => Ok(Who::Note),
            "card" => Ok(Who::Card),
            other => Err(format!("store: a line by {other:?}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub seq: i64,
    pub at: i64,
    pub who: Who,
    pub text: String,
    /// The person's answer this line follows, from 1; 0 before the first.
    pub step: u32,
    /// Changed since: kept for the record, not sent to the model.
    pub superseded: bool,
    /// What the wizard offered as buttons with this line, if it did.
    pub choices: Option<Vec<String>>,
    /// An open issue of the project the wizard offered to go to instead of
    /// filing, if it did. The page links it.
    pub issue: Option<u32>,
}

/// What the wizard offers under a line: buttons that say their words, and
/// an open issue to go to instead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub choices: Vec<String>,
    pub issue: Option<u32>,
}

/// What walking back to an answer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walked {
    /// The lines set aside.
    pub lines: u32,
    /// The draft's version after.
    pub version: u32,
    /// The ticket text was set aside with its card, so there is none.
    pub card_cleared: bool,
}

/// Why a draft was not bumped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stale {
    /// Another tab changed it since this one looked.
    Changed,
    Failed(String),
}

pub struct Store {
    // Each call holds it for one short statement or transaction.
    db: Mutex<Connection>,
}

const DRAFT_COLUMNS: &str = "id, factory, login, kind, part, title, body, touched, kept, \
                             filed_number, version, tokens";

fn draft_of(r: &Row<'_>) -> rusqlite::Result<(DraftRow, String)> {
    let kind: String = r.get(3)?;
    Ok((
        DraftRow {
            id: r.get(0)?,
            factory: r.get(1)?,
            login: r.get(2)?,
            // Read below: a kind this file did not write is an error.
            kind: Kind::Feature,
            part: r.get(4)?,
            title: r.get(5)?,
            body: r.get(6)?,
            touched: r.get(7)?,
            kept: r.get::<_, i64>(8)? != 0,
            filed_number: r.get::<_, Option<i64>>(9)?.map(big),
            version: small(r.get(10)?),
            tokens: big(r.get(11)?),
        },
        kind,
    ))
}

fn with_kind((mut d, kind): (DraftRow, String)) -> Result<DraftRow, String> {
    d.kind = Kind::of(&kind).ok_or_else(|| format!("store: a draft of kind {kind:?}"))?;
    Ok(d)
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, String> {
        let at = path.display();
        // Before SQLite opens it: the log takes its mode from it, and it
        // holds what people wrote.
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .and_then(|f| f.set_permissions(fs::Permissions::from_mode(0o600)))
            .map_err(|e| format!("{at}: {e}"))?;
        let db = Connection::open(path).map_err(|e| format!("{at}: {e}"))?;
        db.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("{at}: {e}"))?;
        db.busy_timeout(Duration::from_secs(5)).map_err(sqlerr)?;
        db.pragma_update(None, "foreign_keys", "ON")
            .map_err(sqlerr)?;
        db.pragma_update(None, "secure_delete", "ON")
            .map_err(sqlerr)?;
        db.execute_batch(SCHEMA).map_err(|e| format!("{at}: {e}"))?;
        // A store made before lines had choices, or an issue to go to, gains
        // the column.
        add_column(&db, "lines", "choices", "TEXT")?;
        add_column(&db, "lines", "issue", "INTEGER")?;
        // And one made before ticket versions said what shaped them.
        add_column(&db, "ticket_versions", "shaped", "TEXT")?;
        add_column(&db, "ticket_versions", "shaped_with", "TEXT")?;
        // And one made before drafts said what shaped their turns.
        add_column(&db, "drafts", "shaped_with", "TEXT")?;
        // A store made before drafts had tokens gains the column, and its
        // drafts gain tokens.
        add_column(&db, "drafts", "token", "TEXT")?;
        db.execute(
            &format!("UPDATE drafts SET token = {NEW_TOKEN} WHERE token IS NULL"),
            [],
        )
        .map_err(sqlerr)?;
        Ok(Store { db: Mutex::new(db) })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // SQLite rolls back what did not commit, so a panic while holding
        // the lock leaves the connection fine.
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn new_draft(
        &self,
        factory: &str,
        login: &str,
        kind: Kind,
        now: i64,
    ) -> Result<i64, String> {
        let db = self.db();
        db.execute(
            &format!(
                "INSERT INTO drafts (factory, login, kind, touched, token)
                 VALUES (?1, ?2, ?3, ?4, {NEW_TOKEN})"
            ),
            params![factory, login.to_ascii_lowercase(), kind.word(), now],
        )
        .map_err(sqlerr)?;
        Ok(db.last_insert_rowid())
    }

    pub fn draft(&self, id: i64) -> Result<Option<DraftRow>, String> {
        let row = self
            .db()
            .query_row(
                &format!("SELECT {DRAFT_COLUMNS} FROM drafts WHERE id = ?1"),
                params![id],
                draft_of,
            )
            .optional()
            .map_err(sqlerr)?;
        row.map(with_kind).transpose()
    }

    /// The key the workshop files draft `id` under: its id and its token, so a
    /// store made again does not reuse a key an earlier draft filed with.
    pub fn filing_key(&self, id: i64) -> Result<String, String> {
        let token: Option<String> = self
            .db()
            .query_row("SELECT token FROM drafts WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(sqlerr)?
            .flatten();
        // Fail closed: a key without its token could be one filed before.
        match token {
            Some(t) if t.len() == 32 && t.bytes().all(|b| b.is_ascii_hexdigit()) => {
                Ok(format!("w{id}-{t}"))
            }
            _ => Err(format!("store: draft {id} has no token")),
        }
    }

    /// Draft `id` when it is this person's on this factory. Anyone else's
    /// is not there.
    pub fn owned(&self, id: i64, factory: &str, login: &str) -> Result<Option<DraftRow>, String> {
        Ok(self
            .draft(id)?
            .filter(|d| d.factory == factory && d.login == login.to_ascii_lowercase()))
    }

    /// The person's unfiled drafts on `factory`, in no order.
    pub fn drafts(&self, factory: &str, login: &str) -> Result<Vec<DraftRow>, String> {
        let db = self.db();
        let mut q = db
            .prepare(&format!(
                "SELECT {DRAFT_COLUMNS} FROM drafts
                 WHERE factory = ?1 AND login = ?2 AND filed_number IS NULL"
            ))
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![factory, login.to_ascii_lowercase()], draft_of)
            .map_err(sqlerr)?;
        rows.map(|r| r.map_err(sqlerr).and_then(with_kind))
            .collect()
    }

    /// The step the person's next answer takes: one past the last that
    /// stands.
    fn next_step(db: &Connection, draft: i64) -> Result<u32, String> {
        Self::step_now(db, draft).map(|s| s + 1)
    }

    fn step_now(db: &Connection, draft: i64) -> Result<u32, String> {
        db.query_row(
            "SELECT COALESCE(MAX(step), 0) FROM lines
             WHERE draft = ?1 AND who = 'person' AND superseded = 0",
            params![draft],
            |r| r.get::<_, i64>(0),
        )
        .map(small)
        .map_err(sqlerr)
    }

    fn line(
        db: &Connection,
        draft: i64,
        who: Who,
        text: &str,
        step: u32,
        now: i64,
    ) -> Result<i64, String> {
        Self::line_with(db, draft, who, text, None, step, now)
    }

    fn line_with(
        db: &Connection,
        draft: i64,
        who: Who,
        text: &str,
        offer: Option<&Offer>,
        step: u32,
        now: i64,
    ) -> Result<i64, String> {
        let choices = match offer {
            Some(o) => Some(serde_json::to_string(&o.choices).map_err(|e| format!("store: {e}"))?),
            None => None,
        };
        let issue = offer.and_then(|o| o.issue);
        let seq = db
            .query_row(
                "INSERT INTO lines (draft, seq, at, who, text, step, choices, issue)
                 VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM lines WHERE draft = ?1),
                         ?2, ?3, ?4, ?5, ?6, ?7)
                 RETURNING seq",
                params![draft, now, who.word(), text, step, choices, issue],
                |r| r.get(0),
            )
            .map_err(sqlerr)?;
        // A note is the service's, such as a limit: it does not keep a draft
        // from expiring.
        if who != Who::Note {
            db.execute(
                "UPDATE drafts SET touched = MAX(touched, ?2) WHERE id = ?1",
                params![draft, now],
            )
            .map_err(sqlerr)?;
        }
        Ok(seq)
    }

    /// Keeps what the person wrote as their next answer, and gives its step.
    pub fn say(&self, draft: i64, text: &str, now: i64) -> Result<u32, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let step = Self::next_step(&tx, draft)?;
        Self::line(&tx, draft, Who::Person, text, step, now)?;
        tx.commit().map_err(sqlerr)?;
        Ok(step)
    }

    /// Keeps a line that follows the person's last answer, and gives its
    /// number.
    pub fn append(&self, draft: i64, who: Who, text: &str, now: i64) -> Result<i64, String> {
        self.append_with(draft, who, text, None, now)
    }

    /// `append`, with what the wizard offers under the line.
    pub fn append_with(
        &self,
        draft: i64,
        who: Who,
        text: &str,
        offer: Option<&Offer>,
        now: i64,
    ) -> Result<i64, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let step = Self::step_now(&tx, draft)?;
        let seq = Self::line_with(&tx, draft, who, text, offer, step, now)?;
        tx.commit().map_err(sqlerr)?;
        Ok(seq)
    }

    /// The lines of `draft` after number `after`, oldest first, superseded
    /// ones included.
    pub fn lines(&self, draft: i64, after: i64) -> Result<Vec<Line>, String> {
        let db = self.db();
        let mut q = db
            .prepare(
                "SELECT seq, at, who, text, step, superseded, choices, issue FROM lines
                 WHERE draft = ?1 AND seq > ?2 ORDER BY seq",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![draft, after], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                ))
            })
            .map_err(sqlerr)?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, at, who, text, step, superseded, choices, issue) = row.map_err(sqlerr)?;
            // Written here as a list of strings. Anything else is no list.
            let choices = choices.and_then(|c| serde_json::from_str::<Vec<String>>(&c).ok());
            out.push(Line {
                seq,
                at,
                who: Who::of(&who)?,
                text,
                step: small(step),
                superseded: superseded != 0,
                choices,
                // Written here as a number from 1. Anything else is none.
                issue: issue.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0),
            });
        }
        Ok(out)
    }

    /// The lines the model is given: those that stand.
    pub fn live(&self, draft: i64) -> Result<Vec<Line>, String> {
        Ok(self
            .lines(draft, 0)?
            .into_iter()
            .filter(|l| !l.superseded)
            .collect())
    }

    /// Marks the lines from the person's answer `step` on as superseded.
    /// When that sets aside the latest card, the ticket text goes with it
    /// and the version moves on, so nothing walked back can be filed.
    pub fn supersede(&self, draft: i64, step: u32) -> Result<Walked, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let n = tx
            .execute(
                "UPDATE lines SET superseded = 1
                 WHERE draft = ?1 AND step >= ?2 AND superseded = 0",
                params![draft, step],
            )
            .map_err(sqlerr)?;
        let card_gone = tx
            .query_row(
                "SELECT superseded FROM lines WHERE draft = ?1 AND who = 'card'
                 ORDER BY seq DESC LIMIT 1",
                params![draft],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(sqlerr)?
            == Some(1);
        let cleared = card_gone
            && tx
                .execute(
                    "UPDATE drafts SET title = NULL, body = NULL, part = NULL,
                                       version = version + 1
                     WHERE id = ?1 AND filed_number IS NULL
                       AND (title IS NOT NULL OR body IS NOT NULL OR part IS NOT NULL)",
                    params![draft],
                )
                .map_err(sqlerr)?
                > 0;
        let version = tx
            .query_row(
                "SELECT version FROM drafts WHERE id = ?1",
                params![draft],
                |r| r.get::<_, i64>(0),
            )
            .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)?;
        Ok(Walked {
            lines: u32::try_from(n).unwrap_or(u32::MAX),
            version: small(version),
            card_cleared: cleared,
        })
    }

    /// Moves the draft to its next version when `seen` is the one it is at.
    pub fn bump(&self, draft: i64, seen: u32) -> Result<u32, Stale> {
        let db = self.db();
        let next: Option<i64> = db
            .query_row(
                "UPDATE drafts SET version = version + 1
                 WHERE id = ?1 AND version = ?2 RETURNING version",
                params![draft, seen],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| Stale::Failed(sqlerr(e)))?;
        next.map(small).ok_or(Stale::Changed)
    }

    /// The ticket text as the model proposed it, after the neutral pass,
    /// kept as the draft's next ticket version too, with the plugin skills
    /// of the turn's prompt (`shaping`). False, and nothing changed, when
    /// the draft was filed.
    #[allow(clippy::too_many_arguments)]
    pub fn set_ticket(
        &self,
        draft: i64,
        kind: Kind,
        part: &str,
        title: &str,
        body: &str,
        shaping: &Shaping,
        now: i64,
    ) -> Result<bool, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        // A new version, so a press made before the card changed is stale. A
        // filed ticket is not changed here: it is on GitHub now.
        let changed = tx
            .execute(
                "UPDATE drafts SET kind = ?2, part = ?3, title = ?4, body = ?5,
                                   version = version + 1
                 WHERE id = ?1 AND filed_number IS NULL",
                params![draft, kind.word(), part, title, body],
            )
            .map_err(sqlerr)?;
        if changed == 0 {
            return Ok(false);
        }
        // NULL for a turn no skill shaped, as for a version kept before
        // there were skills.
        let as_json = |l: &[String]| (!l.is_empty()).then(|| serde_json::json!(l).to_string());
        tx.execute(
            "INSERT INTO ticket_versions (draft, n, at, kind, part, title, body, shaped,
                                          shaped_with)
             SELECT ?1, COALESCE(MAX(n), 0) + 1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
             FROM ticket_versions WHERE draft = ?1",
            params![
                draft,
                now,
                kind.word(),
                part,
                title,
                body,
                as_json(&shaping.skills),
                as_json(&shaping.labels)
            ],
        )
        .map_err(sqlerr)?;
        let step = Self::step_now(&tx, draft)?;
        Self::line(&tx, draft, Who::Card, title, step, now)?;
        tx.commit().map_err(sqlerr)?;
        Ok(true)
    }

    /// Every ticket the card showed for `draft`, oldest first. They go with
    /// the draft when it is discarded or swept, and stay when it is filed.
    pub fn ticket_versions(&self, draft: i64) -> Result<Vec<TicketVersion>, String> {
        let db = self.db();
        let mut q = db
            .prepare(
                "SELECT n, at, kind, part, title, body, shaped, shaped_with
                 FROM ticket_versions WHERE draft = ?1 ORDER BY n",
            )
            .map_err(sqlerr)?;
        q.query_map(params![draft], |r| {
            Ok(TicketVersion {
                n: small(r.get(0)?),
                at: r.get(1)?,
                kind: r.get(2)?,
                part: r.get(3)?,
                title: r.get(4)?,
                body: r.get(5)?,
                shaped: list(r.get(6)?),
                shaped_with: list(r.get(7)?),
            })
        })
        .map_err(sqlerr)?
        .collect::<Result<_, _>>()
        .map_err(sqlerr)
    }

    /// The labels of the plugins that shaped `draft`'s latest ticket
    /// version: none when no skill did, or there is no version.
    pub fn shaped_with(&self, draft: i64) -> Result<Vec<String>, String> {
        let kept: Option<Option<String>> = self
            .db()
            .query_row(
                "SELECT shaped_with FROM ticket_versions WHERE draft = ?1
                 ORDER BY n DESC LIMIT 1",
                params![draft],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?;
        Ok(list(kept.flatten()))
    }

    /// The labels of the plugins that shaped any turn of `draft`, with or
    /// without a ticket: none when no skill did.
    pub fn draft_shaped_with(&self, draft: i64) -> Result<Vec<String>, String> {
        let kept: Option<Option<String>> = self
            .db()
            .query_row(
                "SELECT shaped_with FROM drafts WHERE id = ?1",
                params![draft],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?;
        Ok(list(kept.flatten()))
    }

    /// Adds `labels` to those that shaped `draft`'s turns.
    pub fn shape_draft(&self, draft: i64, labels: &[String]) -> Result<(), String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let kept: Option<String> = tx
            .query_row(
                "SELECT shaped_with FROM drafts WHERE id = ?1",
                params![draft],
                |r| r.get(0),
            )
            .map_err(sqlerr)?;
        let mut all = list(kept);
        for l in labels {
            if !all.contains(l) {
                all.push(l.clone());
            }
        }
        tx.execute(
            "UPDATE drafts SET shaped_with = ?2 WHERE id = ?1",
            params![draft, serde_json::json!(all).to_string()],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)
    }

    /// The team's memory was searched for this draft.
    pub fn mark_searched(&self, draft: i64) -> Result<(), String> {
        self.db()
            .execute(
                "UPDATE drafts SET searched = 1 WHERE id = ?1",
                params![draft],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// The version `draft` is at, None when it is gone.
    pub fn version(&self, draft: i64) -> Result<Option<u32>, String> {
        self.db()
            .query_row(
                "SELECT version FROM drafts WHERE id = ?1",
                params![draft],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map(|v| v.map(small))
            .map_err(sqlerr)
    }

    pub fn searched(&self, draft: i64) -> Result<bool, String> {
        self.db()
            .query_row(
                "SELECT searched FROM drafts WHERE id = ?1",
                params![draft],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map(|v| v.unwrap_or(0) != 0)
            .map_err(sqlerr)
    }

    /// "Keep it for later".
    pub fn keep(&self, draft: i64, now: i64) -> Result<(), String> {
        self.db()
            .execute(
                "UPDATE drafts SET kept = 1, touched = MAX(touched, ?2) WHERE id = ?1",
                params![draft, now],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    pub fn mark_filed(&self, draft: i64, number: u64, url: &str) -> Result<(), String> {
        let number = i64::try_from(number).map_err(|_| "store: an issue number too large")?;
        self.db()
            .execute(
                "UPDATE drafts SET filed_number = ?2, filed_url = ?3
                 WHERE id = ?1 AND filed_number IS NULL",
                params![draft, number, url],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// Where the filed issue of `draft` is, once filed.
    pub fn filed_url(&self, draft: i64) -> Result<Option<String>, String> {
        self.db()
            .query_row(
                "SELECT filed_url FROM drafts WHERE id = ?1",
                params![draft],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(sqlerr)
    }

    pub fn discard(&self, draft: i64) -> Result<(), String> {
        self.db()
            .execute("DELETE FROM drafts WHERE id = ?1", params![draft])
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// Discards those of `ids` that are the person's unfiled drafts on
    /// `factory`, and says how many.
    pub fn discard_these(&self, factory: &str, login: &str, ids: &[i64]) -> Result<u32, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let mut n = 0;
        for id in ids {
            n += tx
                .execute(
                    "DELETE FROM drafts WHERE id = ?1 AND factory = ?2 AND login = ?3
                                         AND filed_number IS NULL",
                    params![id, factory, login.to_ascii_lowercase()],
                )
                .map_err(sqlerr)?;
        }
        tx.commit().map_err(sqlerr)?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    /// Discards every unfiled draft of the person on `factory`, and says how
    /// many.
    pub fn discard_all(&self, factory: &str, login: &str) -> Result<u32, String> {
        let n = self
            .db()
            .execute(
                "DELETE FROM drafts WHERE factory = ?1 AND login = ?2 AND filed_number IS NULL",
                params![factory, login.to_ascii_lowercase()],
            )
            .map_err(sqlerr)?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    fn used(
        &self,
        factory: &str,
        login: &str,
        what: &str,
        amount: u64,
        now: i64,
    ) -> Result<(), String> {
        let amount = i64::try_from(amount.min(TOKENS_MAX)).unwrap_or(i64::MAX);
        self.db()
            .execute(
                "INSERT INTO uses (factory, login, at, what, amount) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![factory, login.to_ascii_lowercase(), now, what, amount],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// One message, on the person's window. Kept apart from the draft, so
    /// discarding a draft gives nothing back.
    pub fn note_message(&self, factory: &str, login: &str, now: i64) -> Result<(), String> {
        self.used(factory, login, "message", 1, now)
    }

    pub fn note_filed(&self, factory: &str, login: &str, now: i64) -> Result<(), String> {
        self.used(factory, login, "filed", 1, now)
    }

    /// Takes back one [`Store::note_filed`] of `now`, for a press that
    /// filed nothing.
    pub fn unnote_filed(&self, factory: &str, login: &str, now: i64) -> Result<(), String> {
        self.db()
            .execute(
                "DELETE FROM uses WHERE rowid = (
                     SELECT rowid FROM uses
                     WHERE factory = ?1 AND login = ?2 AND at = ?3 AND what = 'filed'
                     LIMIT 1
                 )",
                params![factory, login.to_ascii_lowercase(), now],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// What one model call used, on the draft and on the factory's day.
    pub fn add_tokens(&self, draft: i64, tokens: u64, now: i64) -> Result<(), String> {
        let d = self.draft(draft)?.ok_or("store: no such draft")?;
        let by = i64::try_from(tokens.min(TOKENS_MAX)).unwrap_or(i64::MAX);
        self.db()
            .execute(
                "UPDATE drafts SET tokens = tokens + ?2 WHERE id = ?1",
                params![draft, by],
            )
            .map_err(sqlerr)?;
        self.used(&d.factory, &d.login, "tokens", tokens, now)
    }

    /// What the limits read, at `now`.
    pub fn count(
        &self,
        factory: &str,
        login: &str,
        draft: Option<i64>,
        now: i64,
    ) -> Result<Count, String> {
        let login = login.to_ascii_lowercase();
        let today = decide::day(now) * DAY_SECS;
        let db = self.db();
        let sum = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<i64, String> {
            db.query_row(sql, p, |r| r.get::<_, i64>(0)).map_err(sqlerr)
        };
        let person_window = sum(
            "SELECT COALESCE(SUM(amount), 0) FROM uses
             WHERE login = ?1 AND what = 'message' AND at > ?2",
            &[&login, &(now - WINDOW_SECS)],
        )?;
        let person_filed = sum(
            "SELECT COALESCE(SUM(amount), 0) FROM uses
             WHERE login = ?1 AND what = 'filed' AND at >= ?2",
            &[&login, &today],
        )?;
        let factory_tokens = sum(
            "SELECT COALESCE(SUM(amount), 0) FROM uses
             WHERE factory = ?1 AND what = 'tokens' AND at >= ?2",
            &[&factory, &today],
        )?;
        let person_drafts = sum(
            "SELECT COUNT(*) FROM drafts
             WHERE factory = ?1 AND login = ?2 AND filed_number IS NULL",
            &[&factory, &login],
        )?;
        let (draft_messages, draft_tokens) = match draft {
            Some(id) => (
                sum(
                    "SELECT COUNT(*) FROM lines WHERE draft = ?1 AND who = 'person'",
                    &[&id],
                )?,
                sum(
                    "SELECT COALESCE(MAX(tokens), 0) FROM drafts WHERE id = ?1",
                    &[&id],
                )?,
            ),
            None => (0, 0),
        };
        Ok(Count {
            person_window: small(person_window),
            person_drafts: small(person_drafts),
            person_filed: small(person_filed),
            factory_tokens: big(factory_tokens),
            draft_messages: small(draft_messages),
            draft_tokens: big(draft_tokens),
        })
    }

    /// Deletes the drafts [`decide::expiry`] says are gone, and what was used
    /// before the limits look. A filed draft is never swept. Says how many
    /// drafts went.
    pub fn sweep(&self, now: i64) -> Result<u32, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let old: Vec<(i64, i64)> = {
            let mut q = tx
                .prepare("SELECT id, touched FROM drafts WHERE filed_number IS NULL")
                .map_err(sqlerr)?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sqlerr)?
                .collect::<Result<_, _>>()
                .map_err(sqlerr)?
        };
        let mut gone = 0;
        for (id, touched) in old {
            if decide::expiry(touched, now) == Expiry::Gone {
                tx.execute("DELETE FROM drafts WHERE id = ?1", params![id])
                    .map_err(sqlerr)?;
                gone += 1;
            }
        }
        tx.execute(
            "DELETE FROM uses WHERE at < ?1",
            params![now - USES_KEEP_SECS],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)?;
        Ok(gone)
    }
}
