//! What industry-workshop keeps between restarts: each factory's chat lines, the
//! administrator's order of its queue, its events cursor, the colours
//! of the token panel, a managed factory's ticket state, holds and
//! history, and each person's chat about a ticket.
//!
//! Raw pi output is not kept here: it goes to `<state>/transcripts/` as it
//! came.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use queue::ticket::{Hold, Source, Ticket};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use tehas_ports::WorkItem;

use crate::board::Book;
use crate::open_work::{self, KeptHolds};
use workshop_sessions::{Keep, Left, Line, ShiftEnd};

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
CREATE TABLE IF NOT EXISTS shift_skill_repos (
    shift INTEGER NOT NULL REFERENCES shifts (id),
    repo TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    PRIMARY KEY (shift, repo)
);
CREATE TABLE IF NOT EXISTS skill_reads (
    shift INTEGER NOT NULL REFERENCES shifts (id),
    path TEXT NOT NULL,
    count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (shift, path)
);
CREATE TABLE IF NOT EXISTS tickets (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    state TEXT NOT NULL,
    seen INTEGER,
    updated INTEGER NOT NULL,
    PRIMARY KEY (factory, issue)
);
CREATE TABLE IF NOT EXISTS ticket_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    at INTEGER NOT NULL,
    before TEXT NOT NULL,
    after TEXT NOT NULL,
    source TEXT NOT NULL,
    what TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS ticket_history_once
    ON ticket_history (factory, issue, at, source, what);
CREATE TABLE IF NOT EXISTS ticket_chat (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    login TEXT NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    logged TEXT,
    shaped INTEGER NOT NULL DEFAULT 0,
    account TEXT
);
CREATE INDEX IF NOT EXISTS ticket_chat_of ON ticket_chat (factory, issue, login, id);
CREATE TABLE IF NOT EXISTS answers (
    factory TEXT NOT NULL,
    id INTEGER NOT NULL,
    answer TEXT NOT NULL,
    PRIMARY KEY (factory, id)
);
CREATE TABLE IF NOT EXISTS not_answered (
    factory TEXT NOT NULL,
    id INTEGER NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (factory, id)
);
CREATE TABLE IF NOT EXISTS guard_holds (
    factory TEXT NOT NULL,
    day TEXT NOT NULL,
    count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (factory, day)
);
CREATE TABLE IF NOT EXISTS pending (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    kind TEXT NOT NULL,
    choice TEXT,
    by TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (factory, issue)
);
CREATE TABLE IF NOT EXISTS cut_presses (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    login TEXT NOT NULL,
    cut TEXT NOT NULL,
    PRIMARY KEY (factory, issue, login)
);
CREATE TABLE IF NOT EXISTS comment_keys (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    login TEXT NOT NULL,
    key TEXT NOT NULL,
    url TEXT,
    at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (factory, issue, login, key)
);
CREATE TABLE IF NOT EXISTS said_keys (
    seq INTEGER PRIMARY KEY,
    factory TEXT NOT NULL,
    login TEXT NOT NULL,
    key TEXT NOT NULL,
    at INTEGER NOT NULL,
    UNIQUE (factory, login, key)
);
CREATE TABLE IF NOT EXISTS sent_keys (
    factory TEXT NOT NULL,
    sender TEXT NOT NULL,
    key TEXT NOT NULL,
    text_sum BLOB NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (factory, sender, key)
);
CREATE TABLE IF NOT EXISTS holds (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    by TEXT NOT NULL,
    reason TEXT NOT NULL,
    waited_on TEXT NOT NULL,
    PRIMARY KEY (factory, issue)
);
CREATE TABLE IF NOT EXISTS read_holds (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    at INTEGER NOT NULL,
    hold TEXT,
    PRIMARY KEY (factory, issue)
);
";

/// How long the key of a chat message is kept, in seconds: longer than a
/// page holds a text it has no word of.
pub const SAID_KEPT: i64 = 7 * 24 * 60 * 60;
/// How many keys one person has in one factory's chat, the newest.
pub const SAID_KEYS_MAX: u32 = 1000;
/// How long the key of a sender's message is kept, in seconds, from the
/// message on: far longer than a sender tries, over a long weekend. The
/// contract names it.
pub const SENT_KEPT: i64 = 7 * 24 * 60 * 60;

/// What became of a sender's message under a key ([`Store::append_sent`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// The message is new: its number.
    Taken(i64),
    /// The same text is in the chat under this key: that message's number.
    Repeated(i64),
    /// The key belongs to a message with another text.
    OtherText,
    /// The message is new, and the caller did not allow it.
    NotAllowed,
}

/// One change of a ticket's state: when, the state before and after in the
/// page's words, who or what made it, and what happened in plain words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRow {
    pub at: i64,
    pub before: String,
    pub after: String,
    pub source: Source,
    pub what: String,
}

/// What one row of a person's chat about a ticket is. Only a press is kept
/// since 2.3. The other kinds are rows a person kept before it: they read,
/// stay in the store and are shown to nobody.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatKind {
    /// A message the person wrote.
    Say,
    /// A press that posted to the logbook: its text is what it did, in
    /// plain words. Everyone's chat about the ticket shows it.
    Press,
    /// The answer of the assistant the chat had.
    Assistant,
    /// A press the assistant proposed.
    Propose,
    /// A file the person attached, read to text.
    File,
}

impl ChatKind {
    fn as_str(self) -> &'static str {
        match self {
            ChatKind::Say => "say",
            ChatKind::Press => "press",
            ChatKind::Assistant => "assistant",
            ChatKind::Propose => "propose",
            ChatKind::File => "file",
        }
    }

    fn of(s: &str) -> Option<ChatKind> {
        match s {
            "say" => Some(ChatKind::Say),
            "press" => Some(ChatKind::Press),
            "assistant" => Some(ChatKind::Assistant),
            "propose" => Some(ChatKind::Propose),
            "file" => Some(ChatKind::File),
            _ => None,
        }
    }
}

/// One row of a person's chat about a ticket. `logged` is the address of
/// the comment it became on GitHub, once someone pressed for it. `shaped`
/// was an answer of the assistant made with the words of a plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRow {
    pub id: i64,
    pub login: String,
    pub at: i64,
    pub kind: ChatKind,
    pub text: String,
    pub logged: Option<String>,
    #[serde(default)]
    pub shaped: bool,
    /// The number of the account whose row it is. None in a row from before
    /// industry kept it. It is for [`Whose::made`] alone and goes nowhere.
    #[serde(skip)]
    pub account: Option<String>,
}

/// Whose a row is: the login of a sign-in and the number of its account, as
/// the sign-in has them. The number is empty where the sign-in has none.
#[derive(Clone, Copy, Debug)]
pub struct Whose<'a> {
    pub login: &'a str,
    pub account: &'a str,
}

impl Whose<'_> {
    /// Whether `row` is theirs. The login is matched without case: a row kept
    /// before 2.0 has GitHub's spelling, and a person's login is now the
    /// identity port's, folded to lower case. A row with the number of another
    /// account is not theirs either; one without a number goes by the login
    /// alone.
    pub fn made(&self, row: &ChatRow) -> bool {
        queue::login::same_login(&row.login, self.login)
            && row.account.as_ref().is_none_or(|a| a == self.account)
    }

    /// The two texts a row of theirs is kept under: the one every row is
    /// written with, their account's ([`workshop_auth::counted_as`]), and the
    /// login alone, which an older row has. No login has a space, so the two
    /// are never the same but where nobody signs in: both are empty then.
    ///
    /// A call of the store reads both in one look. A row that ends a press
    /// (a comment's address, an issue's number, a line said) wins and stays
    /// where it is. Of those that wait the later counts, and the write of
    /// the press leaves one, under the first text.
    fn kept_as(&self) -> (String, String) {
        let login = self.login.to_ascii_lowercase();
        if login.is_empty() && self.account.is_empty() {
            return (String::new(), login);
        }
        (workshop_auth::counted_as(&login, self.account), login)
    }
}

/// When the press of a row of `cut_presses` began; NULL in one that does not
/// read.
const CUT_AT: &str = "CASE WHEN json_valid(cut) THEN json_extract(cut, '$.at') END";

/// The most rows of a chat one read gives: the newest of them.
pub const CHAT_MAX: u32 = 500;

/// What the key of every filed draft's row begins with, as 2.0 kept them.
const DRAFTS: &str = "wizard-draft:";

/// What a filing did for one draft of one person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(into = "FiledRow")]
pub enum Filed {
    /// The issue it filed.
    Issue { number: u64, url: String },
    /// A press began and no issue was recorded: GitHub may have made one.
    /// `at` is when the press began; a row kept with no time has none.
    Pending { at: Option<i64> },
}

/// A [`Filed`] as the store keeps it: `{number, url}` or `{pending: true,
/// at}`.
#[derive(Serialize)]
struct FiledRow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pending: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

impl<'de> Deserialize<'de> for Filed {
    /// Any JSON reads: a row with an issue's number and address is that
    /// issue, and every other row is a press that recorded none, with its
    /// time when the row has one, as the workshop has always read a row.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Filed, D::Error> {
        let row = serde_json::Value::deserialize(d)?;
        Ok(match (row["number"].as_u64(), row["url"].as_str()) {
            (Some(number), Some(url)) => Filed::Issue {
                number,
                url: url.to_owned(),
            },
            _ => Filed::Pending {
                at: row["at"].as_i64(),
            },
        })
    }
}

impl Filed {
    /// The row whose text is `kept`. One that is no JSON is a press that
    /// recorded no issue, as JSON of another shape is.
    fn read(kept: &str) -> Filed {
        serde_json::from_str(kept).unwrap_or(Filed::Pending { at: None })
    }
}

impl From<Filed> for FiledRow {
    fn from(f: Filed) -> FiledRow {
        match f {
            Filed::Issue { number, url } => FiledRow {
                pending: None,
                at: None,
                number: Some(number),
                url: Some(url),
            },
            Filed::Pending { at } => FiledRow {
                pending: Some(true),
                at,
                number: None,
                url: None,
            },
        }
    }
}

/// One change a person made to an issue through the workshop: who, and
/// when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeRow {
    pub login: String,
    pub at: i64,
}

/// How long one statement waits for the write lock before it fails. A
/// loaded machine can put a writer to sleep while it holds the lock, so
/// a statement can wait past a few seconds and still get its turn: a
/// press waits rather than fails with database is locked. A statement
/// that waits holds the write connection's mutex while it waits, up to
/// this bound, so other writes on the handle wait with it; reads answer
/// on the read only connection and do not wait, and a claim waits at
/// most once.
const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

const ORDER: &str = "order";
const CURSOR: &str = "cursor";
/// The waits the last reports named, as JSON, so the page and a restart see
/// the same deck the session read from its own replies.
const WAITS: &str = "waits";
/// Under no factory: the landing page's colours are the whole industry's.
const COLOURS: (&str, &str) = ("", "usage colours");
/// A managed factory's releases: one pressed for and not merged yet, and
/// those made, as JSON.
const RELEASES: &str = "releases";

pub struct Store {
    // The write connection, behind a mutex so sessions on other threads
    // append while the web server runs. A statement that waits for the
    // write lock holds this mutex while it waits, up to BUSY_TIMEOUT, so
    // other writes on the handle wait with it; reads answer on the read
    // connection below and do not wait, and a claim waits at most once.
    db: Mutex<Connection>,
    // The same file, opened read only, for every call whose body runs
    // SELECTs alone: a WAL reader never waits on a writer, so a statement
    // waiting for the write lock on the write connection cannot stall a
    // read with it.
    rd: Mutex<Connection>,
    /// The factories a release press is being handled for: one at a time,
    /// so two presses at once cannot both open a bump.
    presses: Mutex<HashSet<String>>,
}

/// A release press being handled for a factory; dropping it ends it.
pub struct Pressing<'a> {
    store: &'a Store,
    factory: String,
}

impl Drop for Pressing<'_> {
    fn drop(&mut self) {
        self.store
            .presses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.factory);
    }
}

fn sqlerr(e: rusqlite::Error) -> String {
    format!("store: {e}")
}

/// What one Obeya comment's key was when the store was asked about it.
/// See [`Store::claim`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentKey {
    /// The row was not there: this call claimed it, its press to make.
    Claimed,
    /// The row was there with no url, claimed within the pending window:
    /// its press may still be on its way, or ended without one.
    Pending,
    /// The row was there with its url: the comment was posted.
    Posted(String),
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, String> {
        let db = Connection::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        // WAL lets the page read lines while a session appends them.
        db.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("{}: {e}", path.display()))?;
        db.busy_timeout(BUSY_TIMEOUT).map_err(sqlerr)?;
        db.execute_batch(SCHEMA)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        // A store made before answers said whether plugin skills shaped
        // them gains the column.
        let shaped: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('ticket_chat') WHERE name = 'shaped'",
                [],
                |r| r.get(0),
            )
            .map_err(sqlerr)?;
        if shaped == 0 {
            db.execute_batch(
                "ALTER TABLE ticket_chat ADD COLUMN shaped INTEGER NOT NULL DEFAULT 0",
            )
            .map_err(sqlerr)?;
        }
        // A store whose chat rows carry no number of their person's account,
        // as an earlier industry and 2.3 make one, gains the column.
        let numbered: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('ticket_chat') WHERE name = 'account'",
                [],
                |r| r.get(0),
            )
            .map_err(sqlerr)?;
        if numbered == 0 {
            db.execute_batch("ALTER TABLE ticket_chat ADD COLUMN account TEXT")
                .map_err(sqlerr)?;
        }
        // A store made before a claim could age out gains its time column;
        // rows without one read as aged, so their press may go again.
        let keyed: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('comment_keys') WHERE name = 'at'",
                [],
                |r| r.get(0),
            )
            .map_err(sqlerr)?;
        if keyed == 0 {
            db.execute_batch("ALTER TABLE comment_keys ADD COLUMN at INTEGER NOT NULL DEFAULT 0")
                .map_err(sqlerr)?;
        }
        // A press of an earlier industry that is no press now waits for
        // nothing, and no later press finishes it.
        db.execute_batch(
            "DELETE FROM pending WHERE kind = 'refine';
             DELETE FROM cut_presses WHERE CASE WHEN json_valid(cut)
                 THEN json_extract(cut, '$.action.kind') END = 'refine';",
        )
        .map_err(sqlerr)?;
        // The read connection opens only after the schema and the column
        // upgrades ran on the write connection, so it finds a built file.
        let rd = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_URI,
        )
        .map_err(|e| format!("{}: {e}", path.display()))?;
        rd.busy_timeout(BUSY_TIMEOUT).map_err(sqlerr)?;
        Ok(Store {
            db: Mutex::new(db),
            rd: Mutex::new(rd),
            presses: Mutex::new(HashSet::new()),
        })
    }

    /// The commit of each skills repository `shift` ran, by repository.
    pub fn shift_skill_repos(&self, shift: i64) -> Result<BTreeMap<String, String>, String> {
        let db = self.rd();
        let mut q = db
            .prepare("SELECT repo, commit_id FROM shift_skill_repos WHERE shift = ?1")
            .map_err(sqlerr)?;
        q.query_map([shift], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sqlerr)?
            .collect::<Result<_, _>>()
            .map_err(sqlerr)
    }

    /// What `shift` read, by path, with how many times.
    pub fn skill_reads(&self, shift: i64) -> Result<Vec<(String, i64)>, String> {
        let db = self.rd();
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

    /// The read only connection, for calls whose body runs SELECTs alone.
    fn rd(&self) -> MutexGuard<'_, Connection> {
        // As with the write connection: a panic leaves the connection
        // usable, a reader changes nothing.
        self.rd.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The line of `factory` numbered `seq`, if it has one.
    pub fn line(&self, factory: &str, seq: i64) -> Result<Option<Line>, String> {
        let got = self.select(
            "SELECT seq, line FROM lines WHERE factory = ?1 AND seq = ?2",
            params![factory, seq],
        )?;
        Ok(got.into_iter().next().map(|(_, l)| l))
    }

    /// The reply to the sender's message whose line is `id`, once a turn
    /// answered it.
    pub fn answer(&self, factory: &str, id: i64) -> Result<Option<String>, String> {
        self.rd()
            .query_row(
                "SELECT answer FROM answers WHERE factory = ?1 AND id = ?2",
                params![factory, id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)
    }

    /// The lines of `factory` from `first` to `last` that are senders'
    /// messages a restart left without an answer, each with when it was
    /// marked. One that has an answer all the same is none of them.
    pub fn not_answered(
        &self,
        factory: &str,
        first: i64,
        last: i64,
    ) -> Result<BTreeMap<i64, i64>, String> {
        let db = self.rd();
        let mut q = db
            .prepare(
                "SELECT id, at FROM not_answered AS n
                 WHERE factory = ?1 AND id BETWEEN ?2 AND ?3
                 AND NOT EXISTS
                     (SELECT 1 FROM answers WHERE factory = n.factory AND id = n.id)",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![factory, first, last], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(sqlerr)?;
        rows.collect::<Result<_, _>>().map_err(sqlerr)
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

    /// The sequence number just before `factory`'s last `n` lines, 0 when it
    /// has no more than `n`: where a new page starts, so it is not handed the
    /// whole history.
    pub fn before_last(&self, factory: &str, n: u32) -> Result<i64, String> {
        let got = self
            .rd()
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
        self.rd()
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
            .rd()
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
        let db = self.rd();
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

    /// What a filing did for `draft` of `who` on `factory`: the issue it
    /// filed, or a press that began and recorded no issue. A retry returns
    /// the first and checks GitHub for the second.
    pub fn filed(
        &self,
        factory: &str,
        who: Whose<'_>,
        draft: &str,
    ) -> Result<Option<Filed>, String> {
        let (own, plain) = Self::draft_keys(who, draft);
        let db = self.rd();
        let mut q = db
            .prepare(
                "SELECT value FROM kv WHERE factory = ?1 AND key IN (?2, ?3)
                 ORDER BY key = ?2",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![factory, own, plain], |r| r.get::<_, String>(0))
            .map_err(sqlerr)?;
        let mut all = Vec::new();
        for row in rows {
            all.push(Filed::read(&row.map_err(sqlerr)?));
        }
        // Of two alike the last, which is the account's.
        Ok(all.into_iter().max_by_key(|f| match f {
            Filed::Issue { .. } => (true, None),
            Filed::Pending { at } => (false, *at),
        }))
    }

    /// Keeps `row` for `draft` of `who`, in place of any press of it that
    /// waits.
    pub fn set_filed(
        &self,
        factory: &str,
        who: Whose<'_>,
        draft: &str,
        row: &Filed,
    ) -> Result<(), String> {
        let json = serde_json::to_string(row).map_err(|e| format!("store: {e}"))?;
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        Self::drop_waiting_drafts(&tx, factory, who, draft)?;
        tx.execute(
            "INSERT INTO kv (factory, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT (factory, key) DO UPDATE SET value = excluded.value",
            params![factory, Self::draft_keys(who, draft).0, json],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)
    }

    /// The issue numbers recorded for the drafts of `factory`, whoever's
    /// they are.
    pub fn filed_numbers(&self, factory: &str) -> Result<BTreeSet<u64>, String> {
        let db = self.rd();
        let mut q = db
            .prepare("SELECT value FROM kv WHERE factory = ?1 AND key GLOB ?2")
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![factory, format!("{DRAFTS}*")], |r| {
                r.get::<_, String>(0)
            })
            .map_err(sqlerr)?;
        let mut out = BTreeSet::new();
        for row in rows {
            if let Filed::Issue { number, .. } = Filed::read(&row.map_err(sqlerr)?) {
                out.insert(number);
            }
        }
        Ok(out)
    }

    /// Drops the press of a draft that waits: GitHub refused, so nothing was
    /// filed. An issue that was filed stays.
    pub fn forget_filed(&self, factory: &str, who: Whose<'_>, draft: &str) -> Result<(), String> {
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        Self::drop_waiting_drafts(&tx, factory, who, draft)?;
        tx.commit().map_err(sqlerr)
    }

    /// Deletes the rows of `who`'s `draft` that name no issue.
    fn drop_waiting_drafts(
        tx: &Connection,
        factory: &str,
        who: Whose<'_>,
        draft: &str,
    ) -> Result<(), String> {
        let (own, plain) = Self::draft_keys(who, draft);
        for key in [own, plain] {
            let row: Option<String> = tx
                .query_row(
                    "SELECT value FROM kv WHERE factory = ?1 AND key = ?2",
                    params![factory, key],
                    |r| r.get(0),
                )
                .optional()
                .map_err(sqlerr)?;
            if let Some(Filed::Pending { .. }) = row.map(|v| Filed::read(&v)) {
                tx.execute(
                    "DELETE FROM kv WHERE factory = ?1 AND key = ?2",
                    params![factory, key],
                )
                .map_err(sqlerr)?;
            }
        }
        Ok(())
    }

    /// `factory`'s releases, empty when none was kept. One that does not
    /// read is an error: an empty one would lose a press that waits for its
    /// merge.
    pub fn releases(&self, factory: &str) -> Result<crate::milestones::Releases, String> {
        match self.get(factory, RELEASES)? {
            Some(v) => serde_json::from_str(&v).map_err(|e| format!("store: releases: {e}")),
            None => Ok(crate::milestones::Releases::default()),
        }
    }

    /// Changes `factory`'s releases as they are now, in one step: nothing
    /// else writes them between the read and the write. A pass and a press
    /// each change only their own fields this way, so neither puts back what
    /// it read before the other wrote. Nothing is written when `change`
    /// fails.
    pub fn update_releases<T>(
        &self,
        factory: &str,
        change: impl FnOnce(&mut crate::milestones::Releases) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let now: Option<String> = tx
            .query_row(
                "SELECT value FROM kv WHERE factory = ?1 AND key = ?2",
                params![factory, RELEASES],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?;
        let mut r = match now {
            Some(v) => serde_json::from_str(&v).map_err(|e| format!("store: releases: {e}"))?,
            None => crate::milestones::Releases::default(),
        };
        let out = change(&mut r)?;
        let json = serde_json::to_string(&r).map_err(|e| format!("store: {e}"))?;
        tx.execute(
            "INSERT INTO kv (factory, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT (factory, key) DO UPDATE SET value = excluded.value",
            params![factory, RELEASES, json],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)?;
        Ok(out)
    }

    /// Starts handling a release press for `factory`, or None while another
    /// one is.
    pub fn pressing(&self, factory: &str) -> Option<Pressing<'_>> {
        let mut on = self.presses.lock().unwrap_or_else(|e| e.into_inner());
        on.insert(factory.to_owned()).then(|| Pressing {
            store: self,
            factory: factory.to_owned(),
        })
    }

    /// Every kept ticket of `factory`: its state and the time of the newest
    /// label event recorded for it.
    pub fn tickets(&self, factory: &str) -> Result<BTreeMap<u64, (Ticket, Option<i64>)>, String> {
        let db = self.rd();
        let mut q = db
            .prepare("SELECT issue, state, seen FROM tickets WHERE factory = ?1")
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![factory], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                ))
            })
            .map_err(sqlerr)?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (issue, json, seen) = row.map_err(sqlerr)?;
            let issue = u64::try_from(issue).map_err(|_| format!("store: ticket {issue}"))?;
            out.insert(issue, (ticket_of(factory, issue, &json)?, seen));
        }
        Ok(out)
    }

    /// One ticket of `factory`: its state and its history, oldest first.
    pub fn ticket(
        &self,
        factory: &str,
        issue: u64,
    ) -> Result<Option<(Ticket, Vec<HistoryRow>)>, String> {
        let n = issue_key(issue)?;
        let db = self.rd();
        let json: Option<String> = db
            .query_row(
                "SELECT state FROM tickets WHERE factory = ?1 AND issue = ?2",
                params![factory, n],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?;
        let Some(json) = json else {
            return Ok(None);
        };
        let mut q = db
            .prepare(
                "SELECT at, before, after, source, what FROM ticket_history
                 WHERE factory = ?1 AND issue = ?2 ORDER BY at, id",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![factory, n], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(sqlerr)?;
        let mut history = Vec::new();
        for row in rows {
            let (at, before, after, source, what) = row.map_err(sqlerr)?;
            let source = serde_json::from_str(&source)
                .map_err(|e| format!("store: history of {factory} #{issue}: {e}"))?;
            history.push(HistoryRow {
                at,
                before,
                after,
                source,
                what,
            });
        }
        Ok(Some((ticket_of(factory, issue, &json)?, history)))
    }

    /// Every hold of `factory`, as the syncs read them, whatever state the
    /// ticket is in and also while it is closed. For a ticket that only an
    /// older workshop read, the hold its kept state names, as of its newest
    /// label event.
    pub fn holds(&self, factory: &str) -> Result<KeptHolds, String> {
        let kept = self.tickets(factory)?.into_iter();
        let held = kept.filter_map(|(n, (ticket, seen))| match ticket {
            Ticket::Held(h) => Some((n, (Some((h, seen.unwrap_or(0))), None))),
            _ => None,
        });
        let mut out: KeptHolds = held.collect();
        let db = self.rd();
        let mut q = db
            .prepare("SELECT issue, at, hold FROM read_holds WHERE factory = ?1")
            .map_err(sqlerr)?;
        let rows = q
            .query_map([factory], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(sqlerr)?;
        for row in rows {
            let (n, at, hold): (i64, i64, Option<String>) = row.map_err(sqlerr)?;
            let hold = hold.map(|h| serde_json::from_str(&h)).transpose();
            let hold = hold.map_err(|e| format!("store: hold of {factory} #{n}: {e}"))?;
            out.insert(n.unsigned_abs(), (hold, Some(at)));
        }
        Ok(out)
    }

    /// Keeps the hold a sync at `at` read on a ticket of `factory` and when
    /// its comment was posted, or that it read none. It is kept beside the
    /// ticket's state, which does not end it.
    pub fn keep_hold(
        &self,
        factory: &str,
        issue: u64,
        hold: Option<&(Hold, i64)>,
        at: i64,
    ) -> Result<(), String> {
        let hold = hold.map(serde_json::to_string).transpose();
        let hold = hold.map_err(|e| format!("store: {e}"))?;
        self.db()
            .execute(
                "INSERT INTO read_holds (factory, issue, at, hold) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (factory, issue) DO UPDATE SET at = excluded.at, hold = excluded.hold",
                params![factory, issue_key(issue)?, at, hold],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    /// Puts the hold kept for `item` of `factory` back on it when it was read
    /// without all of its notes (`open_work::recall`).
    pub fn recall(&self, factory: &str, item: &mut WorkItem) -> Result<(), String> {
        if open_work::notes_cut(item) {
            open_work::recall(item, &self.holds(factory)?);
        }
        Ok(())
    }

    /// The live hold of one ticket of `factory`, as the last sync read it.
    pub fn hold(&self, factory: &str, issue: u64) -> Result<Option<Hold>, String> {
        let got: Option<(String, String, String)> = self
            .rd()
            .query_row(
                "SELECT by, reason, waited_on FROM holds WHERE factory = ?1 AND issue = ?2",
                params![factory, issue_key(issue)?],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(sqlerr)?;
        got.map(|(by, reason, waited_on)| {
            let waited_on = serde_json::from_str(&waited_on)
                .map_err(|e| format!("store: hold of {factory} #{issue}: {e}"))?;
            Ok(Hold {
                by,
                reason,
                waited_on,
            })
        })
        .transpose()
    }

    /// Keeps one ticket's state, its hold (or none), the time of the newest
    /// label event recorded for it, and new history rows, all at once. A row
    /// already kept is kept once.
    pub fn set_ticket(
        &self,
        factory: &str,
        issue: u64,
        state: &Ticket,
        seen: Option<i64>,
        rows: &[HistoryRow],
        at: i64,
    ) -> Result<(), String> {
        let n = issue_key(issue)?;
        let json = serde_json::to_string(state).map_err(|e| format!("store: {e}"))?;
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        tx.execute(
            "INSERT INTO tickets (factory, issue, state, seen, updated) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (factory, issue) DO UPDATE SET
                 state = excluded.state, seen = excluded.seen, updated = excluded.updated",
            params![factory, n, json, seen, at],
        )
        .map_err(sqlerr)?;
        match state {
            Ticket::Held(h) => {
                let waited_on =
                    serde_json::to_string(&h.waited_on).map_err(|e| format!("store: {e}"))?;
                tx.execute(
                    "INSERT INTO holds (factory, issue, by, reason, waited_on) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (factory, issue) DO UPDATE SET
                         by = excluded.by, reason = excluded.reason, waited_on = excluded.waited_on",
                    params![factory, n, h.by, h.reason, waited_on],
                )
                .map_err(sqlerr)?;
            }
            _ => {
                tx.execute(
                    "DELETE FROM holds WHERE factory = ?1 AND issue = ?2",
                    params![factory, n],
                )
                .map_err(sqlerr)?;
            }
        }
        for row in rows {
            let source = serde_json::to_string(&row.source).map_err(|e| format!("store: {e}"))?;
            tx.execute(
                "INSERT OR IGNORE INTO ticket_history
                     (factory, issue, at, before, after, source, what)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![factory, n, row.at, row.before, row.after, source, row.what],
            )
            .map_err(sqlerr)?;
        }
        tx.commit().map_err(sqlerr)
    }

    /// Keeps one row of `who`'s chat about `factory`'s `issue`, and
    /// returns its id. A press's comment is named with [`Store::chat_logged`].
    pub fn chat_add(
        &self,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        at: i64,
        kind: ChatKind,
        text: &str,
    ) -> Result<i64, String> {
        let db = self.db();
        db.execute(
            "INSERT INTO ticket_chat (factory, issue, login, at, kind, text, account)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULLIF(?7, ''))",
            params![
                factory,
                issue_key(issue)?,
                who.login,
                at,
                kind.as_str(),
                text,
                who.account
            ],
        )
        .map_err(sqlerr)?;
        Ok(db.last_insert_rowid())
    }

    /// Everyone's presses on `factory`'s `issue`, the newest [`CHAT_MAX`],
    /// oldest first: what was posted to the logbook from the page, which
    /// every person's page shows. The rows of the chat a ticket had before
    /// 2.3 are not read.
    pub fn presses(&self, factory: &str, issue: u64) -> Result<Vec<ChatRow>, String> {
        self.chat_rows(
            "SELECT id, login, at, kind, text, logged, shaped, account FROM ticket_chat
             WHERE factory = ?1 AND issue = ?2 AND kind = 'press'
             ORDER BY id DESC LIMIT ?3",
            params![factory, issue_key(issue)?, CHAT_MAX],
        )
    }

    /// Row `id` became the comment at `url`.
    pub fn chat_logged(&self, id: i64, url: &str) -> Result<(), String> {
        self.db()
            .execute(
                "UPDATE ticket_chat SET logged = ?2 WHERE id = ?1",
                params![id, url],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// The press on `factory`'s `issue` that waits for the factory to act,
    /// if one does.
    pub fn pending(
        &self,
        factory: &str,
        issue: u64,
    ) -> Result<Option<crate::ticket_chat::Pending>, String> {
        self.rd()
            .query_row(
                "SELECT kind, choice, by, at FROM pending WHERE factory = ?1 AND issue = ?2",
                params![factory, issue_key(issue)?],
                |r| {
                    Ok(crate::ticket_chat::Pending {
                        kind: r.get(0)?,
                        choice: r.get(1)?,
                        by: r.get(2)?,
                        at: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(sqlerr)
    }

    /// Keeps `p` as the press `issue` waits on, in place of any before it.
    pub fn set_pending(
        &self,
        factory: &str,
        issue: u64,
        p: &crate::ticket_chat::Pending,
    ) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT INTO pending (factory, issue, kind, choice, by, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (factory, issue) DO UPDATE SET kind = excluded.kind,
                     choice = excluded.choice, by = excluded.by, at = excluded.at",
                params![factory, issue_key(issue)?, p.kind, p.choice, p.by, p.at],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// The press `who` made on `factory`'s `issue` that GitHub took part of,
    /// if one is kept (`ticket_chat::Cut`): of two the later. One that does
    /// not read is none.
    pub fn cut(
        &self,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
    ) -> Result<Option<crate::ticket_chat::Cut>, String> {
        let (own, plain) = who.kept_as();
        let db = self.rd();
        let mut q = db
            .prepare(
                "SELECT cut FROM cut_presses
                 WHERE factory = ?1 AND issue = ?2 AND login IN (?3, ?4)
                 ORDER BY login = ?3",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![factory, issue_key(issue)?, own, plain], |r| {
                r.get::<_, String>(0)
            })
            .map_err(sqlerr)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sqlerr)?;
        // Of two alike the last, which is the account's.
        Ok(rows
            .iter()
            .filter_map(|t| serde_json::from_str::<crate::ticket_chat::Cut>(t).ok())
            .max_by_key(|c| c.at))
    }

    /// Keeps `cut` as `who`'s cut press on `issue`, in place of any before.
    /// Every cut that is too old to finish at `now` goes, whoever's it is: it
    /// holds what a person wrote.
    pub fn set_cut(
        &self,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        cut: &crate::ticket_chat::Cut,
        now: i64,
    ) -> Result<(), String> {
        let text = serde_json::to_string(cut).map_err(|e| e.to_string())?;
        let issue = issue_key(issue)?;
        let (own, plain) = who.kept_as();
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        tx.execute(
            "DELETE FROM cut_presses WHERE factory = ?1 AND issue = ?2 AND login IN (?3, ?4)",
            params![factory, issue, own, plain],
        )
        .map_err(sqlerr)?;
        tx.execute(
            "INSERT INTO cut_presses (factory, issue, login, cut) VALUES (?1, ?2, ?3, ?4)",
            params![factory, issue, own, text],
        )
        .map_err(sqlerr)?;
        tx.execute(
            &format!("DELETE FROM cut_presses WHERE COALESCE({CUT_AT}, 0) <= ?1"),
            params![now - crate::ticket_chat::PENDING_STALE],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)
    }

    /// A press of `who` on `issue` ended: no cut press of theirs is left.
    pub fn clear_cut(&self, factory: &str, issue: u64, who: Whose<'_>) -> Result<(), String> {
        let (own, plain) = who.kept_as();
        self.db()
            .execute(
                "DELETE FROM cut_presses
                 WHERE factory = ?1 AND issue = ?2 AND login IN (?3, ?4)",
                params![factory, issue_key(issue)?, own, plain],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// Drops a cut press on `issue` that names the login of `who` alone. The
    /// one of their account stays.
    pub fn clear_login_cut(&self, factory: &str, issue: u64, who: Whose<'_>) -> Result<(), String> {
        self.db()
            .execute(
                "DELETE FROM cut_presses WHERE factory = ?1 AND issue = ?2 AND login = ?3",
                params![factory, issue_key(issue)?, who.kept_as().1],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// Drops `who`'s cut presses on `issue` that are too old to finish at
    /// `now` (`ticket_chat::Cut::stale`), and never one kept since.
    pub fn clear_stale_cuts(
        &self,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        now: i64,
    ) -> Result<(), String> {
        let (own, plain) = who.kept_as();
        self.db()
            .execute(
                &format!(
                    "DELETE FROM cut_presses
                     WHERE factory = ?1 AND issue = ?2 AND login IN (?3, ?4)
                       AND COALESCE({CUT_AT}, 0) <= ?5"
                ),
                params![
                    factory,
                    issue_key(issue)?,
                    own,
                    plain,
                    now - crate::ticket_chat::PENDING_STALE
                ],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// Takes `who`'s cut press of `issue`, the one kept since `at`, from
    /// the store: true when this call removed it and false when there was
    /// none to take, so one press of the several waiting on it is the one
    /// that finishes it. It is matched by its press's beginning, so a cut
    /// kept by a later press is not this one's. An earlier one goes with it:
    /// the next press would take that as its own.
    pub fn take_cut(
        &self,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        at: i64,
    ) -> Result<bool, String> {
        let issue = issue_key(issue)?;
        let (own, plain) = who.kept_as();
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        let theirs = "factory = ?1 AND issue = ?2 AND login IN (?3, ?4)";
        let gone = tx
            .execute(
                &format!("DELETE FROM cut_presses WHERE {theirs} AND {CUT_AT} = ?5"),
                params![factory, issue, own, plain, at],
            )
            .map_err(sqlerr)?;
        if gone > 0 {
            tx.execute(
                &format!("DELETE FROM cut_presses WHERE {theirs} AND {CUT_AT} < ?5"),
                params![factory, issue, own, plain, at],
            )
            .map_err(sqlerr)?;
        }
        tx.commit().map_err(sqlerr)?;
        Ok(gone > 0)
    }

    /// Whether `who`'s message under `key` is in `factory`'s chat, as far
    /// as [`Store::append_once`] keeps keys.
    pub fn was_said(&self, factory: &str, who: Whose<'_>, key: &str) -> Result<bool, String> {
        let (own, plain) = who.kept_as();
        self.rd()
            .query_row(
                "SELECT 1 FROM said_keys WHERE factory = ?1 AND login IN (?2, ?4) AND key = ?3",
                params![factory, own, key, plain],
                |_| Ok(()),
            )
            .optional()
            .map(|row| row.is_some())
            .map_err(sqlerr)
    }

    /// Appends `line`, `who`'s message under `key`, and keeps the key, both
    /// or neither: the line's number, or None when a message under that key
    /// is there already. The key goes [`SAID_KEPT`] seconds after `now`, or
    /// when [`SAID_KEYS_MAX`] newer ones of theirs are in the factory's
    /// chat.
    pub fn append_once(
        &self,
        factory: &str,
        line: &Line,
        who: Whose<'_>,
        key: &str,
        now: i64,
    ) -> Result<Option<i64>, String> {
        let json = serde_json::to_string(line).map_err(|e| format!("store: {e}"))?;
        let (own, plain) = who.kept_as();
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        let there = tx
            .query_row(
                "SELECT 1 FROM said_keys WHERE factory = ?1 AND login IN (?2, ?4) AND key = ?3",
                params![factory, own, key, plain],
                |_| Ok(()),
            )
            .optional()
            .map_err(sqlerr)?;
        if there.is_some() {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO lines (factory, line) VALUES (?1, ?2)",
            params![factory, json],
        )
        .map_err(sqlerr)?;
        let seq = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO said_keys (seq, factory, login, key, at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![seq, factory, own, key, now],
        )
        .map_err(sqlerr)?;
        tx.execute(
            "DELETE FROM said_keys WHERE at <= ?1",
            params![now - SAID_KEPT],
        )
        .map_err(sqlerr)?;
        tx.execute(
            "DELETE FROM said_keys WHERE factory = ?1 AND login = ?2 AND seq <=
                 (SELECT seq FROM said_keys WHERE factory = ?1 AND login = ?2
                  ORDER BY seq DESC LIMIT 1 OFFSET ?3)",
            params![factory, own, SAID_KEYS_MAX],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)?;
        Ok(Some(seq))
    }

    /// Appends `line`, the message `text` of `sender` under `key`, and keeps
    /// the key, both or neither, unless a message is there under that key.
    /// `allowed` is asked for a new message alone. All of it is one write, so
    /// of two at the same moment the later finds the earlier. The key goes
    /// [`SENT_KEPT`] seconds after `now`.
    pub fn append_sent(
        &self,
        factory: &str,
        line: &Line,
        (sender, key, text): (&str, &str, &str),
        now: i64,
        allowed: impl FnOnce() -> bool,
    ) -> Result<Sent, String> {
        use sha2::Digest;
        let json = serde_json::to_string(line).map_err(|e| format!("store: {e}"))?;
        // Of the text as it was sent: a line may be kept otherwise.
        let sum = sha2::Sha256::digest(text.as_bytes()).to_vec();
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        let there: Option<(Vec<u8>, i64)> = tx
            .query_row(
                "SELECT text_sum, seq FROM sent_keys
                 WHERE factory = ?1 AND sender = ?2 AND key = ?3 AND at > ?4",
                params![factory, sender, key, now - SENT_KEPT],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sqlerr)?;
        match there {
            Some((first, seq)) if first == sum => return Ok(Sent::Repeated(seq)),
            Some(_) => return Ok(Sent::OtherText),
            None if !allowed() => return Ok(Sent::NotAllowed),
            None => {}
        }
        tx.execute(
            "DELETE FROM sent_keys WHERE at <= ?1",
            params![now - SENT_KEPT],
        )
        .map_err(sqlerr)?;
        tx.execute(
            "INSERT INTO lines (factory, line) VALUES (?1, ?2)",
            params![factory, json],
        )
        .map_err(sqlerr)?;
        let seq = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO sent_keys (factory, sender, key, text_sum, seq, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![factory, sender, key, sum, seq, now],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)?;
        Ok(Sent::Taken(seq))
    }

    /// Claims `key` as `who`'s Obeya comment key on `factory`'s `issue`
    /// at `now`: [`CommentKey::Claimed`] when no row was there or the press
    /// of the one there ended without a url past
    /// [`ticket_chat::PENDING_STALE`], [`CommentKey::Pending`] when a row
    /// with no url is still inside that window, and [`CommentKey::Posted`]
    /// with that url when it carried one. `peek`
    /// answers what the claim would, by the rows as they stand and their age,
    /// and writes nothing, so the keyed
    /// comment can ask it before any wall or guard: a key that already
    /// posted answers its url whatever the ticket state or the sign-in has
    /// since become, and a press the walls refuse leaves no row behind.
    pub fn claim(
        &self,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        key: &str,
        now: i64,
        peek: bool,
    ) -> Result<CommentKey, String> {
        if peek {
            return Self::key_at(&self.rd(), factory, issue, who, key, now).map(|(k, _)| k);
        }
        // The statements share one immediate transaction, so the claim
        // waits for the write lock once, at its opening, whatever the
        // answer, and of two claims at once the later sees the earlier's
        // row. The transaction commits before a claim is answered.
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        let (found, at) = Self::key_at(&tx, factory, issue, who, key, now)?;
        if let CommentKey::Posted(_) = found {
            return Ok(found);
        }
        Self::drop_waiting_key(&tx, factory, issue, who, key)?;
        tx.execute(
            "INSERT INTO comment_keys (factory, issue, login, key, url, at)
             VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
            params![factory, issue_key(issue)?, who.kept_as().0, key, at],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)?;
        Ok(found)
    }

    /// What a claim of `who`'s `key` at `now` finds, and since when the key
    /// is held then: a press on its way keeps its time.
    fn key_at(
        db: &Connection,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        key: &str,
        now: i64,
    ) -> Result<(CommentKey, i64), String> {
        let (own, plain) = who.kept_as();
        let row = db
            .query_row(
                "SELECT url, at FROM comment_keys
                 WHERE factory = ?1 AND issue = ?2 AND login IN (?3, ?5) AND key = ?4
                 ORDER BY url IS NULL, CASE WHEN url IS NULL THEN -at END, login <> ?3
                 LIMIT 1",
                params![factory, issue_key(issue)?, own, key, plain],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()
            .map_err(sqlerr)?;
        Ok(match row {
            Some((Some(url), at)) => (CommentKey::Posted(url), at),
            Some((None, at)) if now - at < crate::ticket_chat::PENDING_STALE => {
                (CommentKey::Pending, at)
            }
            // A press of it ended without a url: the next call may make it.
            Some((None, _)) | None => (CommentKey::Claimed, now),
        })
    }

    /// Records that `who`'s comment keyed `key` on `factory`'s `issue`
    /// was posted at `url`.
    pub fn record(
        &self,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        key: &str,
        url: &str,
    ) -> Result<(), String> {
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        tx.execute(
            "INSERT INTO comment_keys (factory, issue, login, key, url)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (factory, issue, login, key) DO UPDATE SET url = excluded.url",
            params![factory, issue_key(issue)?, who.kept_as().0, key, url],
        )
        .map_err(sqlerr)?;
        Self::drop_waiting_key(&tx, factory, issue, who, key)?;
        tx.commit().map_err(sqlerr)
    }

    /// Frees `who`'s claimed `key` on `factory`'s `issue`, whose press
    /// wrote nothing, so that the next press of it is made at once. A key
    /// that posted is kept.
    pub fn release(
        &self,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        key: &str,
    ) -> Result<(), String> {
        Self::drop_waiting_key(&self.db(), factory, issue, who, key)
    }

    /// Deletes the rows of `who`'s `key` that have no url.
    fn drop_waiting_key(
        db: &Connection,
        factory: &str,
        issue: u64,
        who: Whose<'_>,
        key: &str,
    ) -> Result<(), String> {
        let (own, plain) = who.kept_as();
        db.execute(
            "DELETE FROM comment_keys
             WHERE factory = ?1 AND issue = ?2 AND login IN (?3, ?5) AND key = ?4
               AND url IS NULL",
            params![factory, issue_key(issue)?, own, key, plain],
        )
        .map(|_| ())
        .map_err(sqlerr)
    }

    /// `issue` waits on no press any more.
    pub fn clear_pending(&self, factory: &str, issue: u64) -> Result<(), String> {
        self.db()
            .execute(
                "DELETE FROM pending WHERE factory = ?1 AND issue = ?2",
                params![factory, issue_key(issue)?],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    // The keys keep the words 2.0 stored them under, so the drafts and the
    // changes noted before 2.1 are still found.
    fn draft_keys(who: Whose<'_>, draft: &str) -> (String, String) {
        let (own, plain) = who.kept_as();
        let key = |of: String| format!("{DRAFTS}{of}:{draft}");
        (key(own), key(plain))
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
        all.push(ChangeRow {
            login: login.to_owned(),
            at,
        });
        let json = serde_json::to_string(&all).map_err(|e| format!("store: {e}"))?;
        self.set(factory, &format!("wizard-change:{number}"), &json)
    }

    /// The changes noted for issue `number`, oldest first.
    pub fn changes(&self, factory: &str, number: u64) -> Result<Vec<ChangeRow>, String> {
        match self.get(factory, &format!("wizard-change:{number}"))? {
            Some(v) => serde_json::from_str(&v).map_err(|e| format!("store: changes: {e}")),
            None => Ok(Vec::new()),
        }
    }

    fn chat_rows(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<ChatRow>, String> {
        let db = self.rd();
        let mut q = db.prepare(sql).map_err(sqlerr)?;
        let rows = q
            .query_map(args, |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, bool>(6)?,
                    r.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(sqlerr)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, login, at, kind, text, logged, shaped, account) = row.map_err(sqlerr)?;
            let kind =
                ChatKind::of(&kind).ok_or_else(|| format!("store: chat row {id}: {kind}"))?;
            out.push(ChatRow {
                id,
                login,
                at,
                kind,
                text,
                logged,
                shaped,
                account,
            });
        }
        out.reverse();
        Ok(out)
    }

    fn get(&self, factory: &str, key: &str) -> Result<Option<String>, String> {
        self.rd()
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

impl Keep for Store {
    fn open_shift(
        &self,
        factory: &str,
        started: i64,
        skills: Option<&str>,
        repos: &BTreeMap<String, String>,
    ) -> Result<i64, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        tx.execute(
            "INSERT INTO shifts (factory, started, skills) VALUES (?1, ?2, ?3)",
            params![factory, started, skills],
        )
        .map_err(sqlerr)?;
        let id = tx.last_insert_rowid();
        for (repo, commit) in repos {
            tx.execute(
                "INSERT INTO shift_skill_repos (shift, repo, commit_id) VALUES (?1, ?2, ?3)",
                params![id, repo, commit],
            )
            .map_err(sqlerr)?;
        }
        tx.commit().map_err(sqlerr)?;
        Ok(id)
    }

    fn close_shift(&self, id: i64, end: &ShiftEnd, ended: i64) -> Result<(), String> {
        let peak = i64::try_from(end.peak).unwrap_or(i64::MAX);
        self.db()
            .execute(
                "UPDATE shifts SET ended = ?2, why = ?3, minutes = ?4, peak = ?5 WHERE id = ?1",
                params![id, ended, end.why.as_str(), end.minutes, peak],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    fn add_skill_read(&self, shift: i64, path: &str) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT INTO skill_reads (shift, path, count) VALUES (?1, ?2, 1)
                 ON CONFLICT (shift, path) DO UPDATE SET count = count + 1",
                params![shift, path],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    fn add_guard_hold(&self, factory: &str, day: &str) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT INTO guard_holds (factory, day, count) VALUES (?1, ?2, 1)
                 ON CONFLICT (factory, day) DO UPDATE SET count = count + 1",
                params![factory, day],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    fn guard_holds(&self, factory: &str, day: &str) -> Result<u32, String> {
        let n: Option<i64> = self
            .rd()
            .query_row(
                "SELECT count FROM guard_holds WHERE factory = ?1 AND day = ?2",
                params![factory, day],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?;
        Ok(u32::try_from(n.unwrap_or(0)).unwrap_or(u32::MAX))
    }

    fn append(&self, factory: &str, line: &Line) -> Result<i64, String> {
        let json = serde_json::to_string(line).map_err(|e| format!("store: {e}"))?;
        let db = self.db();
        db.execute(
            "INSERT INTO lines (factory, line) VALUES (?1, ?2)",
            params![factory, json],
        )
        .map_err(sqlerr)?;
        Ok(db.last_insert_rowid())
    }

    fn set_answer(&self, factory: &str, id: i64, answer: &str) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT OR IGNORE INTO answers (factory, id, answer) VALUES (?1, ?2, ?3)",
                params![factory, id, answer],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    fn leave_unanswered(
        &self,
        factory: &str,
        at: i64,
        note: &dyn Fn(&[Left]) -> Option<Line>,
    ) -> Result<(), String> {
        let mut db = self.db();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlerr)?;
        // A line that is no JSON is passed over: it must not keep the others
        // from their mark.
        let left = {
            let mut q = tx
                .prepare(
                    "SELECT seq, COALESCE(json_extract(line, '$.from'), 'unnamed'),
                            json_extract(line, '$.at')
                     FROM lines AS l
                     WHERE factory = ?1
                     AND CASE WHEN json_valid(line)
                         THEN json_extract(line, '$.kind') = 'sender' ELSE 0 END
                     AND NOT EXISTS
                         (SELECT 1 FROM answers WHERE factory = l.factory AND id = l.seq)
                     AND NOT EXISTS
                         (SELECT 1 FROM not_answered WHERE factory = l.factory AND id = l.seq)
                     ORDER BY seq",
                )
                .map_err(sqlerr)?;
            let rows = q
                .query_map(params![factory], |r| {
                    Ok(Left {
                        id: r.get(0)?,
                        sender: r.get(1)?,
                        at: r.get(2)?,
                    })
                })
                .map_err(sqlerr)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sqlerr)?
        };
        if left.is_empty() {
            return Ok(());
        }
        for l in &left {
            tx.execute(
                "INSERT INTO not_answered (factory, id, at) VALUES (?1, ?2, ?3)",
                params![factory, l.id, at],
            )
            .map_err(sqlerr)?;
        }
        if let Some(line) = note(&left) {
            let line = serde_json::to_string(&line).map_err(|e| format!("store: {e}"))?;
            tx.execute(
                "INSERT INTO lines (factory, line) VALUES (?1, ?2)",
                params![factory, line],
            )
            .map_err(sqlerr)?;
        }
        tx.commit().map_err(sqlerr)
    }

    fn unanswered(&self, factory: &str, limit: u32) -> Result<Vec<(Line, i64)>, String> {
        let lines = self.select(
            "SELECT seq, line FROM lines WHERE factory = ?1
             ORDER BY seq DESC LIMIT ?2",
            params![factory, limit],
        )?;
        let (Some((last, _)), Some((first, _))) = (lines.first(), lines.last()) else {
            return Ok(Vec::new());
        };
        let marked = self.not_answered(factory, *first, *last)?;
        let with_mark = |(seq, line)| Some((line, *marked.get(&seq)?));
        Ok(lines.into_iter().filter_map(with_mark).collect())
    }

    fn recent(&self, factory: &str, limit: u32) -> Result<Vec<Line>, String> {
        let mut lines = self.select(
            "SELECT seq, line FROM lines WHERE factory = ?1
             ORDER BY seq DESC LIMIT ?2",
            params![factory, limit],
        )?;
        lines.reverse();
        Ok(lines.into_iter().map(|(_, l)| l).collect())
    }

    fn waits(&self, factory: &str) -> Result<workshop_sessions::Waits, String> {
        match self.get(factory, WAITS)? {
            Some(v) => serde_json::from_str(&v).map_err(|e| format!("store: waits: {e}")),
            None => Ok(workshop_sessions::Waits::default()),
        }
    }

    fn set_waits(&self, factory: &str, w: &workshop_sessions::Waits) -> Result<(), String> {
        let json = serde_json::to_string(w).map_err(|e| format!("store: {e}"))?;
        self.set(factory, WAITS, &json)
    }
}

fn issue_key(issue: u64) -> Result<i64, String> {
    i64::try_from(issue).map_err(|_| format!("store: #{issue} is out of range"))
}

fn ticket_of(factory: &str, issue: u64, json: &str) -> Result<Ticket, String> {
    serde_json::from_str(json).map_err(|e| format!("store: ticket {factory} #{issue}: {e}"))
}
