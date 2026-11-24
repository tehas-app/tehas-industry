//! Built in an export of industry's v1.0.0 tag, as an example of its
//! `workshop` crate, by `cargo xtask store-dumps`: it leaves the two
//! workshop stores the v1.0.0 code makes in the folder its first argument
//! names.
//!
//! `workshop-new.db`: a store v1.0.0 made, with a chat line, a person's
//! chat about a ticket with a shaped answer, and a ticket's state with its
//! history.
//! `workshop-grown.db`: one whose ticket_chat was made before answers said
//! whether plugin skills shaped them, after v1.0.0's `Store::open` added the
//! column.

use std::path::Path;

use workshop::line::Line;
use workshop::store::{ChatKind, HistoryRow, Store};

fn main() {
    let out = std::env::args().nth(1).expect("the folder to write to");
    let out = Path::new(&out);

    let s = Store::open(&out.join("workshop-new.db")).unwrap();
    let line: Line =
        serde_json::from_str(r#"{"kind":"admin","text":"kept","links":[],"at":5}"#).unwrap();
    s.append("alpha", &line).unwrap();
    s.chat_add("alpha", 7, "ann", 10, ChatKind::Say, "why is it stuck?")
        .unwrap();
    s.chat_answer("alpha", 7, "ann", 11, "It waits on a review.", true)
        .unwrap();
    let row: HistoryRow = serde_json::from_str(
        r#"{"at":10,"before":"Not assigned","after":"Assigned to be worked on",
            "source":{"Person":"acme-owner"},"what":"set"}"#,
    )
    .unwrap();
    let queued = serde_json::from_str(r#""Queued""#).unwrap();
    s.set_ticket("alpha", 2, &queued, Some(10), &[row], 11)
        .unwrap();
    drop(s);

    let grown = out.join("workshop-grown.db");
    rusqlite::Connection::open(&grown)
        .unwrap()
        .execute_batch(
            "CREATE TABLE ticket_chat (
            id INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL, issue INTEGER NOT NULL,
            login TEXT NOT NULL, at INTEGER NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL,
            logged TEXT);
             INSERT INTO ticket_chat (factory, issue, login, at, kind, text)
             VALUES ('alpha', 7, 'ann', 10, 'assistant', 'An answer from before.');",
        )
        .unwrap();
    drop(Store::open(&grown).unwrap());
}
