//! What the service keeps: conversations, read one at a time by the hash of
//! their secret, and counts. A secret and an address are never kept as they
//! came, and nothing lists conversations.
//!
//! A line's number, which a visitor sees, counts within the conversation, so
//! it says nothing of other visitors.
//!
//! The file's `user_version` says which release shaped it: 0 is 1.0.x's, or
//! a file nothing has written yet, and 1 is this one's. [`Store::open`] moves
//! a 0 up once, and refuses any other.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use ring::digest::{SHA256, digest};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use serde::Serialize;
use serde_json::{Value, json};
use settings::secrets::hex;

use crate::limits::{ADDRESS_WINDOW_SECS, Count, Refusal};

/// The shape this build reads and writes, in SQLite's `user_version`.
const VERSION: i64 = 1;

// The tables are 1.0.x's, unchanged. The `drafts` table, `lines.draft`,
// `conversations.filed` and `addresses.filed` are left as 1.0.x made them and
// nothing reads or writes them: taking them out would rewrite tables that
// hold what visitors said, and an unused column costs nothing. `days.drafts`
// and `days.filed` are only read, by `stats`.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS conversations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    secret_hash BLOB NOT NULL UNIQUE,
    last INTEGER NOT NULL,
    messages INTEGER NOT NULL DEFAULT 0,
    tokens INTEGER NOT NULL DEFAULT 0,
    filed INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS conversations_last ON conversations (last);
CREATE TABLE IF NOT EXISTS lines (
    conversation INTEGER NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    draft INTEGER,
    PRIMARY KEY (conversation, seq)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS drafts (
    conversation INTEGER NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    id INTEGER NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    filed TEXT,
    PRIMARY KEY (conversation, id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS salts (
    day INTEGER PRIMARY KEY,
    salt BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS addresses (
    day INTEGER NOT NULL,
    address TEXT NOT NULL,
    conversations INTEGER NOT NULL DEFAULT 0,
    filed INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, address)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS windows (
    window INTEGER NOT NULL,
    address TEXT NOT NULL,
    messages INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (window, address)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS days (
    factory TEXT NOT NULL,
    day INTEGER NOT NULL,
    conversations INTEGER NOT NULL DEFAULT 0,
    messages INTEGER NOT NULL DEFAULT 0,
    tokens INTEGER NOT NULL DEFAULT 0,
    drafts INTEGER NOT NULL DEFAULT 0,
    filed INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (factory, day)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS refusals (
    factory TEXT NOT NULL,
    day INTEGER NOT NULL,
    word TEXT NOT NULL,
    times INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (factory, day, word)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS gates (
    factory TEXT PRIMARY KEY,
    open INTEGER NOT NULL,
    why TEXT NOT NULL,
    at INTEGER NOT NULL
) WITHOUT ROWID;
";

/// The one move, from 1.0.x's shape: a draft's line becomes a line the
/// concierge said, with the draft's title and body as its text, and the issue
/// it was filed as when it was. The line keeps its number and its time. One
/// whose draft is not there keeps its own text, which was the title.
const DRAFTS_TO_LINES: &str = "
UPDATE lines SET kind = 'concierge', text = COALESCE((
    SELECT 'I drafted this issue:' || char(10) || char(10) || d.title
           || CASE WHEN d.body = '' THEN '' ELSE char(10) || char(10) || d.body END
           || CASE WHEN d.filed IS NULL THEN ''
                   ELSE char(10) || char(10) || 'It was filed as ' || d.filed END
    FROM drafts d WHERE d.conversation = lines.conversation AND d.id = lines.draft
), text)
WHERE kind = 'draft';
";

const DAY_SECS: i64 = 86_400;
/// A conversation is removed this long after its last message, and the day
/// counts with it.
const KEEP_DAYS: i64 = 30;
/// The most one call may add to a count. A model server's figure is not
/// trusted to fit: SQLite turns an integer that overflows into a float.
const TOKENS_MAX: u64 = 1 << 40;

/// The day of `now`, in UTC.
pub fn day(now: i64) -> i64 {
    now / DAY_SECS
}

fn sqlerr(e: rusqlite::Error) -> String {
    format!("store: {e}")
}

fn random() -> Result<[u8; 32], String> {
    settings::secrets::random().map_err(|e| format!("store: {e}"))
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let d = digest(&SHA256, &parts.concat());
    let mut out = [0; 32];
    out.copy_from_slice(d.as_ref());
    out
}

/// A count as it was kept. One that does not fit reads as more than any
/// limit, never as nothing.
fn big(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(u64::MAX)
}

/// What a visitor holds. No `Debug`, so it does not reach a log by accident.
pub struct Secret(String);

impl Secret {
    pub fn new() -> Result<Secret, String> {
        Ok(Secret(hex(&random()?)))
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    /// What is kept of a secret. A copy of the database opens no chat.
    pub fn hash(s: &str) -> [u8; 32] {
        sha256(&[s.as_bytes()])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Visitor,
    Concierge,
    Note,
    /// A card that opens the ticket wizard.
    Wizard,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Visitor => "visitor",
            Kind::Concierge => "concierge",
            Kind::Note => "note",
            Kind::Wizard => "wizard",
        }
    }

    fn of(word: &str) -> Result<Kind, String> {
        match word {
            "visitor" => Ok(Kind::Visitor),
            "concierge" => Ok(Kind::Concierge),
            "note" => Ok(Kind::Note),
            "wizard" => Ok(Kind::Wizard),
            other => Err(format!("store: a line of kind {other:?}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub seq: i64,
    pub at: i64,
    pub kind: Kind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    pub id: i64,
    pub last: i64,
    pub messages: u32,
    pub tokens: u64,
}

pub struct Store {
    // A mutex, so turns on other threads write while the server reads. Each
    // call holds it for one short statement or transaction.
    db: Mutex<Connection>,
    path: PathBuf,
}

fn conversation_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: r.get(0)?,
        last: r.get(1)?,
        messages: r.get(2)?,
        tokens: big(r.get(3)?),
    })
}

/// Every method that keeps an address takes what [`Store::address`] gave. One
/// that is not a hash is refused, so a slip cannot put an address on disk.
fn hashed(address: &str) -> Result<(), String> {
    let ok = address.len() == 64
        && address
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    ok.then_some(())
        .ok_or_else(|| "store: an address that is not a hash".to_owned())
}

fn bump_day(
    tx: &Transaction<'_>,
    factory: &str,
    day: i64,
    column: &str,
    by: i64,
) -> Result<(), String> {
    // `column` is one of this file's constants, never a visitor's word.
    let sql = format!(
        "INSERT INTO days (factory, day, {column}) VALUES (?1, ?2, ?3)
         ON CONFLICT (factory, day) DO UPDATE SET {column} = {column} + excluded.{column}"
    );
    tx.execute(&sql, params![factory, day, by])
        .map(|_| ())
        .map_err(sqlerr)
}

fn bump_address(tx: &Transaction<'_>, day: i64, address: &str, column: &str) -> Result<(), String> {
    let sql = format!(
        "INSERT INTO addresses (day, address, {column}) VALUES (?1, ?2, 1)
         ON CONFLICT (day, address) DO UPDATE SET {column} = {column} + 1"
    );
    tx.execute(&sql, params![day, address])
        .map(|_| ())
        .map_err(sqlerr)
}

fn factory_of(tx: &Transaction<'_>, conversation: i64) -> Result<String, String> {
    tx.query_row(
        "SELECT factory FROM conversations WHERE id = ?1",
        params![conversation],
        |r| r.get(0),
    )
    .optional()
    .map_err(sqlerr)?
    .ok_or_else(|| format!("store: no conversation {conversation}"))
}

/// Puts a line at the end of `conversation` and gives its number.
fn line(
    tx: &Transaction<'_>,
    conversation: i64,
    at: i64,
    kind: Kind,
    text: &str,
) -> Result<i64, String> {
    tx.query_row(
        "INSERT INTO lines (conversation, seq, at, kind, text)
         VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM lines WHERE conversation = ?1),
                 ?2, ?3, ?4)
         RETURNING seq",
        params![conversation, at, kind.word(), text],
        |r| r.get(0),
    )
    .map_err(sqlerr)
}

/// One message less, on `conversation` and on `day`. Never below zero, so a
/// count cannot wrap.
fn take_back(
    tx: &Transaction<'_>,
    conversation: i64,
    factory: &str,
    day: i64,
) -> Result<(), String> {
    tx.execute(
        "UPDATE conversations SET messages = MAX(messages - 1, 0) WHERE id = ?1",
        params![conversation],
    )
    .map_err(sqlerr)?;
    tx.execute(
        "UPDATE days SET messages = MAX(messages - 1, 0) WHERE factory = ?1 AND day = ?2",
        params![factory, day],
    )
    .map(|_| ())
    .map_err(sqlerr)
}

fn version(db: &Connection) -> Result<i64, String> {
    db.pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(sqlerr)
}

/// Brings a file of version 0 to [`VERSION`]: the tables made if nothing has
/// made them, and 1.0.x's draft lines moved, in one transaction that holds the
/// write lock from its start. The version is read again inside it, since
/// another process may have made the move while this one waited for the lock;
/// then nothing is left to do.
fn prepare(db: &mut Connection) -> Result<i64, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sqlerr)?;
    let found = version(&tx)?;
    if found != 0 {
        return Ok(found);
    }
    tx.execute_batch(SCHEMA).map_err(sqlerr)?;
    tx.execute_batch(DRAFTS_TO_LINES).map_err(sqlerr)?;
    tx.pragma_update(None, "user_version", VERSION)
        .map_err(sqlerr)?;
    tx.commit().map_err(sqlerr)?;
    Ok(VERSION)
}

fn refused(db: &Connection, factory: &str, day: i64, word: &str) -> Result<(), String> {
    db.execute(
        "INSERT INTO refusals (factory, day, word, times) VALUES (?1, ?2, ?3, 1)
         ON CONFLICT (factory, day, word) DO UPDATE SET times = times + 1",
        params![factory, day, word],
    )
    .map(|_| ())
    .map_err(sqlerr)
}

/// Removes the salts and the counts of days before `day`, and of windows before
/// `window`, and says how many. Once a salt is gone its hashes link to nothing,
/// and that holds only if they go as well.
fn forget(tx: &Transaction<'_>, day: i64, window: i64) -> Result<usize, String> {
    let salts = tx
        .execute("DELETE FROM salts WHERE day < ?1", params![day])
        .map_err(sqlerr)?;
    let addresses = tx
        .execute("DELETE FROM addresses WHERE day < ?1", params![day])
        .map_err(sqlerr)?;
    let windows = tx
        .execute("DELETE FROM windows WHERE window < ?1", params![window])
        .map_err(sqlerr)?;
    Ok(salts + addresses + windows)
}

/// Moves what the write-ahead log still holds into the database and empties
/// it. Removed text and old salts must not wait there.
fn flush(db: &Connection) -> Result<(), String> {
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .map_err(sqlerr)
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, String> {
        let at = path.display();
        let unknown = |found: i64| {
            format!(
                "{at}: the store's schema is {found}, and this build reads {VERSION}; run the release that wrote it"
            )
        };
        // First through a connection that cannot write, and before the
        // file's mode is set: a store this build does not know is left as it
        // is, its log not moved into it. A file that is not there is new.
        let found = if path.exists() {
            let look = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| format!("{at}: {e}"))?;
            look.busy_timeout(Duration::from_secs(5)).map_err(sqlerr)?;
            version(&look).map_err(|e| format!("{at}: {e}"))?
        } else {
            0
        };
        if !(0..=VERSION).contains(&found) {
            return Err(unknown(found));
        }
        // Before SQLite opens it to write: the log and the shared memory file
        // take their mode from it, and they hold what visitors said.
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .and_then(|f| f.set_permissions(fs::Permissions::from_mode(0o600)))
            .map_err(|e| format!("{at}: {e}"))?;
        let mut db = Connection::open(path).map_err(|e| format!("{at}: {e}"))?;
        db.busy_timeout(Duration::from_secs(5)).map_err(sqlerr)?;
        // WAL lets the page read lines while a turn appends them.
        db.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("{at}: {e}"))?;
        db.pragma_update(None, "foreign_keys", "ON")
            .map_err(sqlerr)?;
        // What is removed is overwritten: a chat at 30 days, and yesterday's
        // salt, which would otherwise let addresses be guessed from a copy.
        db.pragma_update(None, "secure_delete", "ON")
            .map_err(sqlerr)?;
        if found != VERSION {
            let now = prepare(&mut db).map_err(|e| format!("{at}: {e}"))?;
            if now != VERSION {
                return Err(unknown(now));
            }
        }
        Ok(Store {
            db: Mutex::new(db),
            path: path.to_owned(),
        })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock leaves no statement half done:
        // SQLite rolls back what did not commit, so the connection is fine.
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn open_conversation(
        &self,
        factory: &str,
        secret_hash: &[u8; 32],
        address: &str,
        now: i64,
    ) -> Result<i64, String> {
        hashed(address)?;
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        tx.execute(
            "INSERT INTO conversations (factory, secret_hash, last) VALUES (?1, ?2, ?3)",
            params![factory, &secret_hash[..], now],
        )
        .map_err(sqlerr)?;
        let id = tx.last_insert_rowid();
        bump_address(&tx, day(now), address, "conversations")?;
        bump_day(&tx, factory, day(now), "conversations", 1)?;
        tx.commit().map_err(sqlerr)?;
        Ok(id)
    }

    /// The conversation of `factory` that opens with this hash. There is no
    /// other way to one.
    pub fn conversation(
        &self,
        factory: &str,
        secret_hash: &[u8; 32],
    ) -> Result<Option<Conversation>, String> {
        self.db()
            .query_row(
                "SELECT id, last, messages, tokens FROM conversations
                 WHERE factory = ?1 AND secret_hash = ?2",
                params![factory, &secret_hash[..]],
                conversation_row,
            )
            .optional()
            .map_err(sqlerr)
    }

    /// The row of a conversation this service already holds the id of, again:
    /// its counts move during a wait. None once the sweep has removed it.
    pub fn conversation_by_id(
        &self,
        factory: &str,
        id: i64,
    ) -> Result<Option<Conversation>, String> {
        self.db()
            .query_row(
                "SELECT id, last, messages, tokens FROM conversations
                 WHERE factory = ?1 AND id = ?2",
                params![factory, id],
                conversation_row,
            )
            .optional()
            .map_err(sqlerr)
    }

    /// Whether any conversation of any factory opens with this hash. It tells
    /// a secret used on the wrong path from one that opens nothing.
    pub fn secret_is_known(&self, secret_hash: &[u8; 32]) -> Result<bool, String> {
        self.db()
            .query_row(
                "SELECT 1 FROM conversations WHERE secret_hash = ?1",
                params![&secret_hash[..]],
                |_| Ok(()),
            )
            .optional()
            .map(|found| found.is_some())
            .map_err(sqlerr)
    }

    /// Keeps a line and gives its number. A visitor's line adds one message.
    pub fn append(
        &self,
        conversation: i64,
        kind: Kind,
        text: &str,
        now: i64,
    ) -> Result<i64, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let factory = factory_of(&tx, conversation)?;
        let seq = line(&tx, conversation, now, kind, text)?;
        if kind != Kind::Note {
            tx.execute(
                "UPDATE conversations SET last = ?2 WHERE id = ?1",
                params![conversation, now],
            )
            .map_err(sqlerr)?;
        }
        if kind == Kind::Visitor {
            tx.execute(
                "UPDATE conversations SET messages = messages + 1 WHERE id = ?1",
                params![conversation],
            )
            .map_err(sqlerr)?;
            bump_day(&tx, &factory, day(now), "messages", 1)?;
        }
        tx.commit().map_err(sqlerr)?;
        Ok(seq)
    }

    /// Takes back the message a visitor's line counted on `day`, when its turn
    /// gave no answer. The line stays, as the visitor wrote it, and so does
    /// what was spent. So does the address's window: the rate holds down model
    /// calls, and those were made.
    pub fn uncount(&self, conversation: i64, day: i64) -> Result<(), String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let factory = factory_of(&tx, conversation)?;
        take_back(&tx, conversation, &factory, day)?;
        tx.commit().map_err(sqlerr)
    }

    /// Ends the turns a stop cut, as a turn that gives up ends: its Rest note,
    /// and its message taken back. Only for a start, before any turn runs:
    /// every turn that ends has a reply or a note as its last line, so any
    /// other last line belongs to one that was cut. Says how many.
    pub fn end_cut_turns(&self, now: i64) -> Result<u64, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let cut: Vec<(i64, String, i64)> = tx
            .prepare(
                "SELECT c.id, c.factory, l.at FROM conversations c
                 JOIN lines l ON l.conversation = c.id
                 WHERE l.kind = 'visitor'
                   AND l.seq = (SELECT MAX(seq) FROM lines WHERE conversation = c.id)",
            )
            .map_err(sqlerr)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(sqlerr)?
            .collect::<Result<_, _>>()
            .map_err(sqlerr)?;
        for (conversation, factory, at) in &cut {
            let on = day(*at);
            take_back(&tx, *conversation, factory, on)?;
            refused(&tx, factory, on, Refusal::Rest.word())?;
            line(&tx, *conversation, now, Kind::Note, Refusal::Rest.text())?;
        }
        tx.commit().map_err(sqlerr)?;
        Ok(cut.len() as u64)
    }

    /// Up to `limit` lines of `conversation` after number `after`, oldest
    /// first.
    pub fn lines(&self, conversation: i64, after: i64, limit: u32) -> Result<Vec<Line>, String> {
        let db = self.db();
        let mut q = db
            .prepare(
                "SELECT seq, at, kind, text FROM lines
                 WHERE conversation = ?1 AND seq > ?2
                 ORDER BY seq LIMIT ?3",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![conversation, after, limit], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?))
            })
            .map_err(sqlerr)?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, at, kind, text) = row.map_err(sqlerr)?;
            out.push(Line {
                seq,
                at,
                kind: Kind::of(&kind)?,
                text,
            });
        }
        Ok(out)
    }

    /// Adds what a call used to `conversation` and to `factory` on `day`, the
    /// day the turn started.
    pub fn add_tokens(
        &self,
        conversation: i64,
        factory: &str,
        day: i64,
        tokens: u64,
    ) -> Result<(), String> {
        let by = i64::try_from(tokens.min(TOKENS_MAX)).map_err(|e| format!("store: {e}"))?;
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let changed = tx
            .execute(
                "UPDATE conversations SET tokens = tokens + ?2 WHERE id = ?1",
                params![conversation, by],
            )
            .map_err(sqlerr)?;
        if changed != 1 {
            return Err(format!("store: no conversation {conversation}"));
        }
        bump_day(&tx, factory, day, "tokens", by)?;
        tx.commit().map_err(sqlerr)
    }

    /// The hash an address counts under on `day`: the sha256 of that day's
    /// salt and the address. Salts of earlier days go, and what was counted
    /// under them, so a count works within a day and links to no other.
    pub fn address(&self, day: i64, addr: &str) -> Result<String, String> {
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let kept: Option<Vec<u8>> = tx
            .query_row("SELECT salt FROM salts WHERE day = ?1", params![day], |r| {
                r.get(0)
            })
            .optional()
            .map_err(sqlerr)?;
        let salt = match kept {
            Some(salt) => salt,
            None => {
                let salt = random()?.to_vec();
                tx.execute(
                    "INSERT INTO salts (day, salt) VALUES (?1, ?2)",
                    params![day, salt],
                )
                .map_err(sqlerr)?;
                salt
            }
        };
        let old = forget(&tx, day, day * DAY_SECS / ADDRESS_WINDOW_SECS)?;
        tx.commit().map_err(sqlerr)?;
        if old > 0 {
            flush(&db)?;
        }
        Ok(hex(&sha256(&[&salt, addr.as_bytes()])))
    }

    /// What has been used, for the limits. `address` is the hash. A
    /// conversation that is not `factory`'s is an error, not a count of zero.
    pub fn count(
        &self,
        factory: &str,
        conversation: Option<i64>,
        address: &str,
        now: i64,
    ) -> Result<Count, String> {
        let db = self.db();
        let mut c = Count::default();
        if let Some(id) = conversation {
            (c.messages, c.tokens) = db
                .query_row(
                    "SELECT messages, tokens FROM conversations WHERE id = ?1 AND factory = ?2",
                    params![id, factory],
                    |r| Ok((r.get(0)?, big(r.get(1)?))),
                )
                .optional()
                .map_err(sqlerr)?
                .ok_or_else(|| format!("store: no conversation {id} of this factory"))?;
        }
        c.address_window = db
            .query_row(
                "SELECT messages FROM windows WHERE window = ?1 AND address = ?2",
                params![now / ADDRESS_WINDOW_SECS, address],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?
            .unwrap_or(0);
        c.address_conversations = db
            .query_row(
                "SELECT conversations FROM addresses WHERE day = ?1 AND address = ?2",
                params![day(now), address],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlerr)?
            .unwrap_or(0);
        (c.factory_conversations, c.factory_tokens) = db
            .query_row(
                "SELECT conversations, tokens FROM days WHERE factory = ?1 AND day = ?2",
                params![factory, day(now)],
                |r| Ok((r.get(0)?, big(r.get(1)?))),
            )
            .optional()
            .map_err(sqlerr)?
            .unwrap_or((0, 0));
        Ok(c)
    }

    /// One message from `address` in the window of `now`. The window is
    /// fixed: `now` divided by its length.
    pub fn note_window(&self, address: &str, now: i64) -> Result<(), String> {
        hashed(address)?;
        let window = now / ADDRESS_WINDOW_SECS;
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        tx.execute("DELETE FROM windows WHERE window < ?1", params![window])
            .map_err(sqlerr)?;
        tx.execute(
            "INSERT INTO windows (window, address, messages) VALUES (?1, ?2, 1)
             ON CONFLICT (window, address) DO UPDATE SET messages = messages + 1",
            params![window, address],
        )
        .map_err(sqlerr)?;
        tx.commit().map_err(sqlerr)
    }

    pub fn note_refusal(&self, factory: &str, day: i64, word: &str) -> Result<(), String> {
        refused(&self.db(), factory, day, word)
    }

    /// How `factory`'s gate stood at `at`. It lives in the server, and `stats`
    /// is another process, so this is how the operator's view hears of it.
    /// `why` is one of the gate's words.
    pub fn note_gate(&self, factory: &str, open: bool, why: &str, at: i64) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT INTO gates (factory, open, why, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (factory) DO UPDATE
                 SET open = excluded.open, why = excluded.why, at = excluded.at",
                params![factory, open, why, at],
            )
            .map(|_| ())
            .map_err(sqlerr)
    }

    /// Each factory's gate, as last noted.
    pub fn gates(&self) -> Result<Value, String> {
        let db = self.db();
        let mut q = db
            .prepare("SELECT factory, open, why, at FROM gates")
            .map_err(sqlerr)?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    json!({"open": r.get::<_, bool>(1)?, "why": r.get::<_, String>(2)?,
                           "at": r.get::<_, i64>(3)?}),
                ))
            })
            .map_err(sqlerr)?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (factory, gate) = row.map_err(sqlerr)?;
            out.insert(factory, gate);
        }
        Ok(json!(out))
    }

    /// Removes conversations 30 days after their last message, with their
    /// lines and what 1.0.x kept of their drafts, and says how many. Old salts
    /// and address hashes go too: on a quiet day no message comes to
    /// [`Store::address`] to remove them.
    pub fn sweep(&self, now: i64) -> Result<u64, String> {
        let keep = KEEP_DAYS * DAY_SECS;
        let mut db = self.db();
        let tx = db.transaction().map_err(sqlerr)?;
        let removed = tx
            .execute(
                "DELETE FROM conversations WHERE last <= ?1",
                params![now - keep],
            )
            .map_err(sqlerr)?;
        tx.execute(
            "DELETE FROM days WHERE day < ?1",
            params![day(now) - KEEP_DAYS],
        )
        .map_err(sqlerr)?;
        tx.execute(
            "DELETE FROM refusals WHERE day < ?1",
            params![day(now) - KEEP_DAYS],
        )
        .map_err(sqlerr)?;
        let old = forget(&tx, day(now), now / ADDRESS_WINDOW_SECS)?;
        tx.commit().map_err(sqlerr)?;
        if removed + old > 0 {
            flush(&db)?;
        }
        Ok(removed as u64)
    }

    /// The bytes of what is kept: the pages in use and the write-ahead log.
    /// Not the file's length. It never shrinks, as a removed page stays free for
    /// the next write, so a cap on it would never lift.
    pub fn size(&self) -> Result<u64, String> {
        let db = self.db();
        let number = |pragma: &str| {
            db.query_row(&format!("PRAGMA {pragma}"), [], |r| r.get::<_, i64>(0))
                .map_err(sqlerr)
        };
        let pages = number("page_count")?.saturating_sub(number("freelist_count")?);
        let kept = big(pages.saturating_mul(number("page_size")?));
        let mut wal = self.path.clone().into_os_string();
        wal.push("-wal");
        let log = match fs::metadata(&wal) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == ErrorKind::NotFound => 0,
            Err(e) => return Err(format!("{}: {e}", Path::new(&wal).display())),
        };
        Ok(kept.saturating_add(log))
    }

    /// One day's counts by factory. Counts only, so the operator's view of
    /// the service holds nothing a visitor wrote.
    pub fn stats(&self, day: i64) -> Result<Value, String> {
        let db = self.db();
        let mut factories: BTreeMap<String, Value> = BTreeMap::new();
        let empty = || {
            json!({"conversations": 0, "messages": 0, "tokens": 0, "drafts": 0, "filed": 0,
                   "refusals": {}})
        };
        let mut q = db
            .prepare(
                "SELECT factory, conversations, messages, tokens, drafts, filed
                 FROM days WHERE day = ?1",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![day], |r| {
                let number = |i| r.get::<_, i64>(i);
                let counts = [number(1)?, number(2)?, number(3)?, number(4)?, number(5)?];
                Ok((r.get::<_, String>(0)?, counts))
            })
            .map_err(sqlerr)?;
        for row in rows {
            let (factory, [conversations, messages, tokens, drafts, filed]) =
                row.map_err(sqlerr)?;
            let f = factories.entry(factory).or_insert_with(empty);
            f["conversations"] = json!(conversations);
            f["messages"] = json!(messages);
            f["tokens"] = json!(tokens);
            f["drafts"] = json!(drafts);
            f["filed"] = json!(filed);
        }
        let mut q = db
            .prepare("SELECT factory, word, times FROM refusals WHERE day = ?1")
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![day], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(sqlerr)?;
        for row in rows {
            let (factory, word, times) = row.map_err(sqlerr)?;
            let f = factories.entry(factory).or_insert_with(empty);
            f["refusals"][word] = json!(times);
        }
        Ok(json!({"day": day, "factories": factories}))
    }
}
