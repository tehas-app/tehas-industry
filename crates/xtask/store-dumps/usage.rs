//! Built in an export of industry's v1.0.0 tag, as an example of its
//! `industry` crate, by `cargo xtask store-dumps`: it leaves the two usage.db
//! files the v1.0.0 code makes in the folder its first argument names.
//!
//! `usage-new.db`: a file v1.0.0 made, with one record read.
//! `usage-grown.db`: a file of version 1, as a release before 0.9.0 made
//! it, after v1.0.0's `Store::open` moved it up to 4.

use std::path::Path;

use chrono::{DateTime, TimeZone, Utc};
use gateway::records::{Record, Tokens};
use gateway::usage::Usage;
use industry::usage_db::{MAX_READ_BYTES, Store};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 7).unwrap()
}

fn main() {
    let out = std::env::args().nth(1).expect("the folder to write to");
    let out = Path::new(&out);

    let new = out.join("usage-new");
    std::fs::create_dir_all(&new).unwrap();
    let record = serde_json::to_string(&Record {
        time: now(),
        caller: "acme-web".to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: Some("m".to_owned()),
        status: 200,
        stream: false,
        tokens: Tokens::Counted(Usage {
            input: 10,
            output: 1,
            cached: None,
        }),
        ended: None,
    })
    .unwrap();
    std::fs::write(new.join("records.jsonl"), format!("{record}\n")).unwrap();
    let mut store = Store::open(&new.join("usage.db")).unwrap();
    store
        .catch_up(&new.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    drop(store);
    std::fs::rename(new.join("usage.db"), out.join("usage-new.db")).unwrap();

    let grown = out.join("usage-grown.db");
    rusqlite::Connection::open(&grown)
        .unwrap()
        .execute_batch(
            "CREATE TABLE totals (
               span TEXT NOT NULL, at TEXT NOT NULL, factory TEXT NOT NULL,
               pool TEXT NOT NULL, model TEXT NOT NULL,
               requests INTEGER NOT NULL, unknown INTEGER NOT NULL,
               input INTEGER NOT NULL, output INTEGER NOT NULL, cached INTEGER NOT NULL,
               PRIMARY KEY (span, at, factory, pool, model));
             CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO totals VALUES ('day', '2026-11-01', 'acme-web', 'main', 'm', 3, 1, 40, 5, 2);
             INSERT INTO kv VALUES ('offset', '0');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    Store::open(&grown).unwrap();
}
