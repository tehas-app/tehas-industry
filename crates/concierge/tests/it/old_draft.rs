//! A draft card as 1.0's concierge kept it: its row, its line and the day's
//! count. 2.0 writes none, but a store from 1.0.x may still hold one, and the
//! page still shows it as a card.

use std::path::Path;

use rusqlite::{Connection, params};

/// Keeps a draft and its line in the store at `db`, as 1.0 did, with `filed`
/// as its issue's URL when it was filed. Gives the draft's id.
pub fn keep(db: &Path, conversation: i64, title: &str, body: &str, at: i64) -> i64 {
    keep_filed(db, conversation, title, body, at, None)
}

pub fn keep_filed(
    db: &Path,
    conversation: i64,
    title: &str,
    body: &str,
    at: i64,
    filed: Option<&str>,
) -> i64 {
    let mut db = Connection::open(db).unwrap();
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
