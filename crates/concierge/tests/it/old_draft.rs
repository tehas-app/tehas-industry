//! A store as 1.0.x's concierge wrote it: its tables, with no version of
//! their own, and a draft card as it was kept, with its row, its line and the
//! day's count. 2.0 writes none of these, and moves them when it first opens
//! the file.

use std::path::Path;

use rusqlite::{Connection, params};

/// The tables of v1.0.0's `store.rs`, to the letter.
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

fn connect(db: &Path) -> Connection {
    let db = Connection::open(db).unwrap();
    db.pragma_update(None, "foreign_keys", "ON").unwrap();
    db
}

/// Makes the file at `db` as 1.0.x's `Store::open` left it: in WAL, with its
/// tables, and no `user_version`.
pub fn store(db: &Path) {
    let db = connect(db);
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.execute_batch(SCHEMA).unwrap();
}

/// The file's `user_version`.
pub fn version(db: &Path) -> i64 {
    connect(db)
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

/// A conversation of `factory` that opens with `secret_hash`, and its id.
pub fn conversation(db: &Path, factory: &str, secret_hash: &[u8; 32], at: i64) -> i64 {
    let db = connect(db);
    db.execute(
        "INSERT INTO conversations (factory, secret_hash, last) VALUES (?1, ?2, ?3)",
        params![factory, &secret_hash[..], at],
    )
    .unwrap();
    db.last_insert_rowid()
}

/// A line of `kind` at the end of `conversation`, with no draft.
pub fn line(db: &Path, conversation: i64, kind: &str, text: &str, at: i64) {
    connect(db)
        .execute(
            "INSERT INTO lines (conversation, seq, at, kind, text)
             VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM lines WHERE conversation = ?1),
                     ?2, ?3, ?4)",
            params![conversation, at, kind, text],
        )
        .unwrap();
}

/// Each line of `conversation` as the file holds it: its number, its time,
/// its kind and its text.
pub fn lines(db: &Path, conversation: i64) -> Vec<(i64, i64, String, String)> {
    let db = connect(db);
    let mut q = db
        .prepare("SELECT seq, at, kind, text FROM lines WHERE conversation = ?1 ORDER BY seq")
        .unwrap();
    q.query_map(params![conversation], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// Keeps a draft and its line in the store at `db`, as 1.0 did. Gives the
/// draft's id.
pub fn keep(db: &Path, conversation: i64, title: &str, body: &str, at: i64) -> i64 {
    keep_filed(db, conversation, title, body, at, None)
}

/// As [`keep`], with `filed` as its issue's URL when it was filed.
pub fn keep_filed(
    db: &Path,
    conversation: i64,
    title: &str,
    body: &str,
    at: i64,
    filed: Option<&str>,
) -> i64 {
    let mut db = connect(db);
    let tx = db.transaction().unwrap();
    let id: i64 = tx
        .query_row(
            "SELECT COUNT(*) + 1 FROM drafts WHERE conversation = ?1",
            params![conversation],
            |r| r.get(0),
        )
        .unwrap();
    tx.execute(
        "INSERT INTO drafts (conversation, id, title, body, filed) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![conversation, id, title, body, filed],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO lines (conversation, seq, at, kind, text, draft)
         VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM lines WHERE conversation = ?1),
                 ?2, 'draft', ?3, ?4)",
        params![conversation, at, title, id],
    )
    .unwrap();
    if filed.is_some() {
        tx.execute(
            "UPDATE conversations SET filed = 1 WHERE id = ?1",
            params![conversation],
        )
        .unwrap();
    }
    tx.execute(
        "INSERT INTO days (factory, day, drafts)
         SELECT factory, ?2 / 86400, 1 FROM conversations WHERE id = ?1
         ON CONFLICT (factory, day) DO UPDATE SET drafts = drafts + 1",
        params![conversation, at],
    )
    .unwrap();
    tx.commit().unwrap();
    id
}
