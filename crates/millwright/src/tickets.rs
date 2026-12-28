//! The tickets index (spec, "What millwright knows"): every project's issues,
//! pull requests and comments, as tehas's ports gave them, with full-text
//! search. It holds nothing the site does not, so a lost index is rebuilt.
//!
//! Schema 3: a comment is keyed by the site's opaque id
//! within its project, its text is kept without our markers, the park sig
//! and the decision are read from the markers the adapter gave, and its
//! author's kind and id are kept beside the login, so whose a comment is
//! is told by kind and id, never by login. An index below the version is
//! emptied when it is opened, and the site is read again, one bounded
//! page a pass: `catching_up` is true until that ends, and the readers
//! say the index partial, as after a deleted index.

use std::fmt::Display;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use tehas_ports::{At, ChangeDigest, ChangeState, CloseReason, Comment, TicketChange, TicketState};

use tehas_ports::AccountKind;

use crate::facts::{self, iso};
use crate::marker;

/// The index's schema: 3 since an older index is emptied when opened, not brought over.
pub(crate) const VERSION: i64 = 3;

/// The cursor that says a project's deltas held more when last read: the
/// index is still reading its history.
pub const MORE: &str = "more";

/// The row that holds the site's id of the factory's own App's bot account,
/// as the last run read it by login: what the index's readers tell that
/// bot's comments by. None for a factory that posts as millwright's App.
pub const BOT_ID: &str = "bot-id";

/// The cursors of the three deltas, as the sync names them.
pub const TICKETS: &str = "tickets";
pub const BLUEPRINTS: &str = "blueprints";
pub const CHANGES: &str = "changes";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS tickets (
  project TEXT NOT NULL,
  number INTEGER NOT NULL,
  pull INTEGER NOT NULL,
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  state TEXT NOT NULL,
  state_reason TEXT,
  merged INTEGER NOT NULL,
  labels TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  closed_at TEXT,
  PRIMARY KEY (project, number)
);
CREATE TABLE IF NOT EXISTS comments (
  project TEXT NOT NULL,
  number INTEGER NOT NULL,
  id TEXT NOT NULL,
  author TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  body TEXT NOT NULL,
  park_sig TEXT,
  decision TEXT,
  author_kind TEXT NOT NULL DEFAULT 'unknown',
  author_id TEXT,
  PRIMARY KEY (project, id)
);
CREATE INDEX IF NOT EXISTS comments_ticket ON comments (project, number, created_at);
CREATE INDEX IF NOT EXISTS comments_sig ON comments (park_sig);
CREATE TABLE IF NOT EXISTS cursors (
  project TEXT NOT NULL,
  what TEXT NOT NULL,
  since TEXT NOT NULL,
  PRIMARY KEY (project, what)
);
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5 (
  project UNINDEXED, number UNINDEXED, title, body
);
";

/// An issue or pull request as the index keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub number: u64,
    pub pull: bool,
    pub title: String,
    pub body: String,
    /// `open` or `closed`.
    pub state: String,
    pub state_reason: Option<String>,
    pub merged: bool,
    pub labels: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub closed_at: Option<String>,
}

/// A comment as the index keeps it: its text without our markers, and
/// what two of its markers say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TicketComment {
    pub number: u64,
    /// The site's id of the comment, opaque.
    pub id: String,
    /// The author's login, folded.
    pub author: String,
    pub created_at: String,
    /// When an account other than its writer, or nobody named, last edited
    /// it; else when it was written. Where the two times differ the park's
    /// sig is not kept ([`Index::open`]).
    pub updated_at: String,
    pub body: String,
    /// The sig of the factory's park it carries, if any. Empty, a park with
    /// no sig, where another account than its writer edited the comment, or
    /// may have: GitHub's feed names no editor, so there any edit empties
    /// it, the bot's own too. An edit in the second of the writing is not
    /// seen.
    pub park_sig: Option<String>,
    /// The word of millwright's decision it carries, if any.
    pub decision: Option<String>,
    /// What kind of account wrote it: `ours`, `bot`, `person`, `unknown`.
    pub author_kind: String,
    /// The site's id of that account, where it gave one.
    pub author_id: Option<String>,
}

/// Who the index takes as millwright and as the factory's bot: millwright
/// is the App the site acts as (`ours`); the bot is that App too, or the
/// factory's own App by its account's id. The logins decide only for the
/// comments a schema 1 index brought over.
#[derive(Clone, Debug)]
pub struct Machine {
    pub me: String,
    pub bot: String,
    pub bot_is_me: bool,
    pub bot_id: Option<String>,
}

impl Ticket {
    /// An issue's row from the tickets' delta, its marks as the site spells
    /// them (`labels`). None for a ticket that is no issue number.
    pub fn of_ticket(t: &TicketChange, labels: Vec<String>) -> Option<Ticket> {
        let tehas_ports::TicketKey::Number(n) = &t.digest.key else {
            return None;
        };
        let (state, state_reason) = match &t.digest.state {
            TicketState::Open => ("open", None),
            TicketState::Closed(r) => ("closed", Some(reason(r))),
        };
        Some(Ticket {
            number: n.get(),
            pull: false,
            title: t.digest.title.clone(),
            body: t.text.clone(),
            state: state.to_owned(),
            state_reason: state_reason.map(str::to_owned),
            merged: false,
            labels,
            created_at: iso(t.digest.created),
            updated_at: iso(t.digest.updated),
            closed_at: t.closed.map(iso),
        })
    }

    /// A pull request's row from the changes' delta. Its body is kept when
    /// the delta gave one.
    pub fn of_change(c: &ChangeDigest, labels: Vec<String>) -> Ticket {
        let (state, merged, closed) = match &c.state {
            ChangeState::Merged { at, .. } => ("closed", true, Some(*at)),
            ChangeState::Closed { at } => ("closed", false, Some(*at)),
            // Open, or a state this copy does not know: not ended.
            _ => ("open", false, None),
        };
        Ticket {
            number: c.no.get(),
            pull: true,
            title: c.title.clone(),
            body: c.body.clone().unwrap_or_default(),
            state: state.to_owned(),
            state_reason: None,
            merged,
            labels,
            created_at: iso(c.created),
            updated_at: iso(c.updated),
            closed_at: closed.map(iso),
        }
    }
}

/// Why a ticket closed, in the word the index keeps.
fn reason(r: &CloseReason) -> &'static str {
    match r {
        CloseReason::Done => "completed",
        CloseReason::NotPlanned => "not_planned",
        CloseReason::Duplicate(_) => "duplicate",
    }
}

impl TicketComment {
    /// Comment `c` of item `number`, its park and decision read from its
    /// markers. The park counts only as its writer left it.
    pub fn of(number: u64, c: &Comment) -> TicketComment {
        let past_its_writer = facts::edited_past_its_writer(c);
        TicketComment {
            number,
            id: c.id.as_str().to_owned(),
            author: facts::login(c.author.as_ref()),
            created_at: iso(c.created),
            updated_at: iso(if past_its_writer {
                c.edited.unwrap_or(c.created)
            } else {
                c.created
            }),
            body: c.body.clone(),
            park_sig: marker::park_sig(&c.markers, number)
                .map(|sig| if past_its_writer { String::new() } else { sig }),
            decision: marker::decision(&c.markers, number).map(|a| a.word().to_owned()),
            author_kind: kind_word(c.author.as_ref().map(|a| a.kind)).to_owned(),
            author_id: c
                .author
                .as_ref()
                .and_then(|a| a.id.as_ref())
                .map(|i| i.as_str().to_owned()),
        }
    }
}

/// The word the index keeps for an author's kind.
fn kind_word(kind: Option<AccountKind>) -> &'static str {
    match kind {
        Some(AccountKind::Ours) => "ours",
        Some(AccountKind::Bot) => "bot",
        Some(AccountKind::Person) => "person",
        Some(AccountKind::Unknown) | None => "unknown",
    }
}

/// A comment of a precedent, as the model reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Said {
    pub id: String,
    pub by: String,
    pub at: String,
    pub text: String,
}

/// A past ticket that may guide a decision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub project: String,
    pub issue: u64,
    pub title: String,
    pub resolution: String,
    pub closed_at: Option<String>,
    /// `sig`: a park of it stopped the same way; `text`: its words match.
    pub found_by: &'static str,
    pub comments: Vec<Said>,
}

/// One of millwright's past decisions, and what came of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Past {
    pub issue: u64,
    pub comment: String,
    pub action: String,
    pub at: String,
    pub then: String,
}

pub struct Index {
    pub(crate) db: Connection,
    /// When this run reads the site, for an index that keeps where each
    /// issue came from ([`Index::keep_origins`]).
    pub(crate) origins: Option<At>,
}

pub(crate) fn sqlerr(e: rusqlite::Error) -> String {
    format!("tickets index: {e}")
}

// SQLite keeps integers as i64 and the index's numbers are u64. Every number
// crosses between the two through these, so one out of range refuses its row
// by field and row instead of a bare number from rusqlite.

/// `n`, the `field` of `row`, as SQLite keeps it.
pub(crate) fn stored(n: u64, field: &str, row: impl Display) -> Result<i64, String> {
    i64::try_from(n)
        .map_err(|_| format!("tickets index: {field} {n} of {row} is too large to keep"))
}

/// `n`, the `field` of `row` as SQLite kept it, as the index's number.
pub(crate) fn unsigned(n: i64, field: &str, row: impl Display) -> Result<u64, String> {
    u64::try_from(n).map_err(|_| format!("tickets index: {field} {n} of {row} is below zero"))
}

/// The words of `text` as an FTS5 query that matches any of them.
fn query(text: &str) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        let w = w.to_lowercase();
        if w.chars().count() >= 4 && !words.contains(&w) {
            words.push(w);
        }
        if words.len() == 16 {
            break;
        }
    }
    (!words.is_empty()).then(|| {
        words
            .iter()
            .map(|w| format!("\"{w}\""))
            .collect::<Vec<_>>()
            .join(" OR ")
    })
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Puts the cursor `what` of `project` at `since`.
pub(crate) fn write_cursor(
    db: &Connection,
    project: &str,
    what: &str,
    since: &str,
) -> Result<(), String> {
    db.execute(
        "INSERT INTO cursors (project, what, since) VALUES (?1, ?2, ?3)
         ON CONFLICT (project, what) DO UPDATE SET since = excluded.since",
        params![project, what, since],
    )
    .map(|_| ())
    .map_err(sqlerr)
}

/// Writes `tickets` of `project`, replacing what the index held of them. The
/// caller has begun the transaction.
pub(crate) fn write_tickets(
    db: &Connection,
    project: &str,
    tickets: &[Ticket],
) -> Result<(), String> {
    for t in tickets {
        let number = stored(
            t.number,
            "number",
            format_args!("ticket {project}#{}", t.number),
        )?;
        let labels = serde_json::to_string(&t.labels).expect("strings");
        db.execute(
            "INSERT INTO tickets (project, number, pull, title, body, state, state_reason, merged,
               labels, created_at, updated_at, closed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT (project, number) DO UPDATE SET pull = excluded.pull,
               title = excluded.title, body = excluded.body, state = excluded.state,
               state_reason = excluded.state_reason, merged = excluded.merged,
               labels = excluded.labels, created_at = excluded.created_at,
               updated_at = excluded.updated_at, closed_at = excluded.closed_at",
            params![
                project,
                number,
                t.pull,
                t.title,
                t.body,
                t.state,
                t.state_reason,
                t.merged,
                labels,
                t.created_at,
                t.updated_at,
                t.closed_at
            ],
        )
        .map_err(sqlerr)?;
        db.execute(
            "DELETE FROM search WHERE project = ?1 AND number = ?2",
            params![project, number],
        )
        .map_err(sqlerr)?;
        db.execute(
            "INSERT INTO search (project, number, title, body) VALUES (?1, ?2, ?3, ?4)",
            params![project, number, t.title, t.body],
        )
        .map_err(sqlerr)?;
    }
    Ok(())
}

impl Index {
    /// The index at `path`, made or opened. An index below the version
    /// is emptied first: what it held is read again from the site. A row
    /// whose comment another account may have edited keeps its park and not
    /// the park's sig, whichever industry wrote the row. An edit in the
    /// second of the writing leaves the two times equal and is not seen.
    pub fn open(path: &Path) -> Result<Index, String> {
        let mut db = Connection::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(sqlerr)?;
        if version < VERSION {
            let tx = db.transaction().map_err(sqlerr)?;
            for table in ["tickets", "comments", "cursors", "search", "origins"] {
                tx.execute(&format!("DROP TABLE IF EXISTS {table}"), [])
                    .map_err(sqlerr)?;
            }
            tx.commit().map_err(sqlerr)?;
        }
        db.execute_batch(SCHEMA).map_err(sqlerr)?;
        db.execute(
            "UPDATE comments SET park_sig = ''
             WHERE park_sig > '' AND updated_at != created_at",
            [],
        )
        .map_err(sqlerr)?;
        let index = Index { db, origins: None };
        index
            .db
            .execute_batch(&format!("PRAGMA user_version = {VERSION}"))
            .map_err(sqlerr)?;
        Ok(index)
    }

    /// Keeps the factory's own App's bot account id the run read, or
    /// none where the factory posts as millwright's App, so the index's
    /// readers tell that bot by id and Bot kind alone.
    pub fn set_bot_id(&self, project: &str, id: Option<&str>) -> Result<(), String> {
        match id {
            Some(id) => self.set_cursor(project, BOT_ID, id),
            None => self
                .db
                .execute(
                    "DELETE FROM cursors WHERE project = ?1 AND what = ?2",
                    params![project, BOT_ID],
                )
                .map(|_| ())
                .map_err(sqlerr),
        }
    }

    /// Whether the last sync of `project` left more of its history to
    /// read: what the index holds of it may be partial.
    pub fn catching_up(&self, project: &str) -> Result<bool, String> {
        Ok(self.cursor(project, MORE)?.as_deref() == Some("1"))
    }

    pub fn memory() -> Index {
        let db = Connection::open_in_memory().expect("an in-memory database");
        db.execute_batch(SCHEMA).expect("the schema");
        Index { db, origins: None }
    }

    /// Where the last sync of `what` of `project` got to.
    pub fn cursor(&self, project: &str, what: &str) -> Result<Option<String>, String> {
        self.db
            .query_row(
                "SELECT since FROM cursors WHERE project = ?1 AND what = ?2",
                params![project, what],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)
    }

    pub fn set_cursor(&self, project: &str, what: &str, since: &str) -> Result<(), String> {
        write_cursor(&self.db, project, what, since)
    }

    /// Write `tickets` of `project`, replacing what the index held of them.
    pub fn put_tickets(&mut self, project: &str, tickets: &[Ticket]) -> Result<(), String> {
        let tx = self.db.transaction().map_err(sqlerr)?;
        write_tickets(&tx, project, tickets)?;
        tx.commit().map_err(sqlerr)
    }

    /// Write `comments` of `project`, replacing what the index held of them.
    pub fn put_comments(
        &mut self,
        project: &str,
        comments: &[TicketComment],
    ) -> Result<(), String> {
        let tx = self.db.transaction().map_err(sqlerr)?;
        for c in comments {
            // Who wrote it is checked when the index is read, against the
            // bot and millwright of that day, by its kind and id.
            let row = format!("comment {} of {project}#{}", c.id, c.number);
            let number = stored(c.number, "number", &row)?;
            tx.execute(
                "INSERT INTO comments (project, number, id, author, created_at, updated_at, body,
                   park_sig, decision, author_kind, author_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT (project, id) DO UPDATE SET
                   number = excluded.number, author = excluded.author,
                   created_at = excluded.created_at, updated_at = excluded.updated_at,
                   body = excluded.body, park_sig = excluded.park_sig, decision = excluded.decision,
                   author_kind = excluded.author_kind, author_id = excluded.author_id",
                params![
                    project,
                    number,
                    c.id,
                    queue::login::login_fold(&c.author),
                    c.created_at,
                    c.updated_at,
                    c.body,
                    c.park_sig,
                    c.decision,
                    c.author_kind,
                    c.author_id
                ],
            )
            .map_err(sqlerr)?;
        }
        tx.commit().map_err(sqlerr)
    }

    /// The index holds this ticket of `project`, and the comment if one is named.
    pub fn holds(&self, project: &str, issue: u64, comment: Option<&str>) -> Result<bool, String> {
        let row = format!("ticket {project}#{issue}");
        let issue = stored(issue, "number", &row)?;
        let n: i64 = match comment {
            None => self.db.query_row(
                "SELECT count(*) FROM tickets WHERE project = ?1 AND number = ?2",
                params![project, issue],
                |r| r.get(0),
            ),
            Some(c) => self.db.query_row(
                "SELECT count(*) FROM comments WHERE project = ?1 AND number = ?2 AND id = ?3",
                params![project, issue, c],
                |r| r.get(0),
            ),
        }
        .map_err(sqlerr)?;
        Ok(n > 0)
    }

    fn ticket(
        &self,
        project: &str,
        issue: u64,
        found_by: &'static str,
    ) -> Result<Option<Found>, String> {
        let name = format!("ticket {project}#{issue}");
        let number = stored(issue, "number", &name)?;
        let row = self
            .db
            .query_row(
                "SELECT title, pull, state, state_reason, merged, labels, closed_at FROM tickets
                 WHERE project = ?1 AND number = ?2",
                params![project, number],
                |r| {
                    let pull: bool = r.get(1)?;
                    let state: String = r.get(2)?;
                    let reason: Option<String> = r.get(3)?;
                    let merged: bool = r.get(4)?;
                    let labels: String = r.get(5)?;
                    Ok((
                        r.get::<_, String>(0)?,
                        queue::ticket::resolution(pull, &state, reason.as_deref(), merged, &labels),
                        r.get::<_, Option<String>>(6)?,
                    ))
                },
            )
            .optional()
            .map_err(sqlerr)?;
        let Some((title, resolution, closed_at)) = row else {
            return Ok(None);
        };
        let mut stmt = self
            .db
            .prepare(
                "SELECT id, author, created_at, body FROM comments WHERE project = ?1 AND number = ?2
                 ORDER BY created_at DESC LIMIT 10",
            )
            .map_err(sqlerr)?;
        let rows: Vec<(String, String, String, String)> = stmt
            .query_map(params![project, number], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(sqlerr)?
            .collect::<Result<_, _>>()
            .map_err(sqlerr)?;
        let mut comments: Vec<Said> = rows
            .into_iter()
            .map(|(id, by, at, text)| Said {
                id,
                by,
                at,
                text: cut(&text, 1500),
            })
            .collect();
        comments.reverse();
        Ok(Some(Found {
            project: project.to_owned(),
            issue,
            title,
            resolution,
            closed_at,
            found_by,
            comments,
        }))
    }

    /// Past tickets of `project` that may guide a decision on `issue`: those
    /// with a park of the same `sig` by the factory's bot, then those whose
    /// words match `text`, newest first, at most `limit`.
    pub fn precedent(
        &self,
        project: &str,
        issue: u64,
        sig: Option<&str>,
        text: &str,
        who: &Machine,
        limit: usize,
    ) -> Result<Vec<Found>, String> {
        let name = format!("ticket {project}#{issue}");
        let issue = stored(issue, "number", &name)?;
        let found = |n: i64| unsigned(n, "number", format_args!("a precedent of {name}"));
        let mut numbers: Vec<(u64, &'static str)> = Vec::new();
        // An empty sig is a park whose words do not count: none is like it.
        if let Some(sig) = sig.filter(|s| !s.is_empty()) {
            let mut stmt = self
                .db
                .prepare(
                    "SELECT c.number FROM comments c JOIN tickets t
                       ON t.project = c.project AND t.number = c.number
                     WHERE c.project = ?1 AND c.park_sig = ?2 AND c.number != ?4
                       AND ((?6 = 1 AND c.author_kind = 'ours')
                         OR (?6 = 0 AND c.author_kind = 'bot' AND c.author_id = ?7)
                         OR (c.author_kind = 'legacy' AND lower(c.author) = ?3))
                     GROUP BY c.number ORDER BY max(t.updated_at) DESC LIMIT ?5",
                )
                .map_err(sqlerr)?;
            let rows = stmt
                .query_map(
                    params![
                        project,
                        sig,
                        queue::login::login_fold(&who.bot),
                        issue,
                        i64::try_from(limit).unwrap_or(i64::MAX),
                        who.bot_is_me,
                        who.bot_id
                    ],
                    |r| r.get::<_, i64>(0),
                )
                .map_err(sqlerr)?;
            for n in rows {
                numbers.push((found(n.map_err(sqlerr)?)?, "sig"));
            }
        }
        if let Some(q) = query(text) {
            let mut stmt = self
                .db
                .prepare(
                    "SELECT number FROM (
                       SELECT s.number AS number, t.updated_at AS updated_at FROM search s
                       JOIN tickets t ON t.project = s.project AND t.number = s.number
                       WHERE search MATCH ?1 AND s.project = ?2 AND s.number != ?3 AND t.state = 'closed'
                       ORDER BY bm25(search) LIMIT 40)
                     ORDER BY updated_at DESC",
                )
                .map_err(sqlerr)?;
            let rows = stmt
                .query_map(params![q, project, issue], |r| r.get::<_, i64>(0))
                .map_err(sqlerr)?;
            for n in rows {
                let n = found(n.map_err(sqlerr)?)?;
                if !numbers.iter().any(|(m, _)| *m == n) {
                    numbers.push((n, "text"));
                }
            }
        }
        numbers.truncate(limit);
        let mut out = Vec::new();
        for (n, by) in numbers {
            if let Some(f) = self.ticket(project, n, by)? {
                out.push(f);
            }
        }
        Ok(out)
    }

    /// Millwright's past decisions in `project` that started a cycle, newest
    /// first, with what came after: a park by the factory's bot, or how the
    /// ticket ended.
    pub fn past(&self, project: &str, who: &Machine, limit: usize) -> Result<Vec<Past>, String> {
        let mut stmt = self
            .db
            .prepare(
                "SELECT c.number, c.id, c.decision, c.created_at,
                   (SELECT count(*) FROM comments p WHERE p.project = c.project AND p.number = c.number
                      AND ((?5 = 1 AND p.author_kind = 'ours')
                        OR (?5 = 0 AND p.author_kind = 'bot' AND p.author_id = ?6)
                        OR (p.author_kind = 'legacy' AND lower(p.author) = ?3))
                      AND p.park_sig IS NOT NULL AND p.created_at > c.created_at),
                   t.pull, t.state, t.state_reason, t.merged, t.labels
                 FROM comments c JOIN tickets t ON t.project = c.project AND t.number = c.number
                 WHERE c.project = ?1
                   AND (c.author_kind = 'ours' OR (c.author_kind = 'legacy' AND lower(c.author) = ?2))
                   AND c.decision IN ('retry', 'change')
                 ORDER BY c.created_at DESC LIMIT ?4",
            )
            .map_err(sqlerr)?;
        let rows = stmt
            .query_map(
                params![
                    project,
                    queue::login::login_fold(&who.me),
                    queue::login::login_fold(&who.bot),
                    i64::try_from(limit).unwrap_or(i64::MAX),
                    who.bot_is_me,
                    who.bot_id
                ],
                |r| {
                    let parked: i64 = r.get(4)?;
                    let state: String = r.get(6)?;
                    let reason: Option<String> = r.get(7)?;
                    let labels: String = r.get(9)?;
                    let then = if parked > 0 {
                        "parked again".to_owned()
                    } else {
                        queue::ticket::resolution(
                            r.get(5)?,
                            &state,
                            reason.as_deref(),
                            r.get(8)?,
                            &labels,
                        )
                    };
                    let (issue, comment): (i64, String) = (r.get(0)?, r.get(1)?);
                    Ok((issue, comment, r.get(2)?, r.get(3)?, then))
                },
            )
            .map_err(sqlerr)?;
        let rows: Vec<(i64, String, String, String, String)> =
            rows.collect::<Result<_, _>>().map_err(sqlerr)?;
        rows.into_iter()
            .map(|(issue, comment, action, at, then)| {
                let row = format!("decision {comment} of {project}#{issue}");
                Ok(Past {
                    issue: unsigned(issue, "number", &row)?,
                    comment,
                    action,
                    at,
                    then,
                })
            })
            .collect()
    }
}
