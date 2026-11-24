//! Built in an export of industry's v1.0.0 tag, as an example of its
//! `wizard` crate, by `cargo xtask store-dumps`: it leaves the two wizard
//! stores the v1.0.0 code makes in the folder its first argument names.
//!
//! `wizard-new.db`: a store v1.0.0 made, with a draft, a person's line, a
//! wizard's line with an offer, and a ticket version plugin skills shaped.
//! `wizard-grown.db`: the oldest store (drafts with no token and no
//! shaped_with, lines with no choices and no issue, ticket versions with no
//! shaped columns) after v1.0.0's `Store::open` added the columns and gave
//! the draft its token.
//!
//! v1.0.0 draws a draft's token at random. Each is then set to the one the
//! tests pin, so the dumps come out the same every time.

use std::path::Path;

use factory_api::Shaping;
use wizard::decide::Kind;
use wizard::store::{Offer, Store, Who};

fn pin_token(path: &Path, token: &str) {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute("UPDATE drafts SET token = ?1 WHERE id = 1", [token])
        .unwrap();
}

fn main() {
    let out = std::env::args().nth(1).expect("the folder to write to");
    let out = Path::new(&out);

    let new = out.join("wizard-new.db");
    let s = Store::open(&new).unwrap();
    let id = s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    s.say(id, "the chat jumps", 101).unwrap();
    let offer = Offer {
        choices: vec!["Yes, that chat".to_owned()],
        issue: Some(12),
    };
    s.append_with(id, Who::Wizard, "Issue 12 is the same.", Some(&offer), 102)
        .unwrap();
    let shaping = Shaping {
        skills: vec!["specs@0123:grill".to_owned(), "specs@0123:spec".to_owned()],
        labels: vec!["Spec interview".to_owned()],
        ..Shaping::default()
    };
    s.set_ticket(id, Kind::Bug, "Panel", "T", "B", &shaping, 103)
        .unwrap();
    drop(s);
    pin_token(&new, "e3e943272f5730045daa739d89fc76c5");

    let grown = out.join("wizard-grown.db");
    rusqlite::Connection::open(&grown)
        .unwrap()
        .execute_batch(
            "CREATE TABLE drafts (
                id INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
                login TEXT NOT NULL, kind TEXT NOT NULL, part TEXT, title TEXT, body TEXT,
                touched INTEGER NOT NULL, kept INTEGER NOT NULL DEFAULT 0,
                filed_number INTEGER, filed_url TEXT, version INTEGER NOT NULL DEFAULT 1,
                tokens INTEGER NOT NULL DEFAULT 0, searched INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE lines (
                draft INTEGER NOT NULL, seq INTEGER NOT NULL, at INTEGER NOT NULL,
                who TEXT NOT NULL, text TEXT NOT NULL, step INTEGER NOT NULL,
                superseded INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (draft, seq)) WITHOUT ROWID;
             CREATE TABLE ticket_versions (
                draft INTEGER NOT NULL, n INTEGER NOT NULL, at INTEGER NOT NULL,
                kind TEXT NOT NULL, part TEXT NOT NULL, title TEXT NOT NULL,
                body TEXT NOT NULL, PRIMARY KEY (draft, n)) WITHOUT ROWID;
             INSERT INTO drafts (factory, login, kind, touched) VALUES ('acme', 'ann', 'bug', 1);
             INSERT INTO lines (draft, seq, at, who, text, step)
             VALUES (1, 1, 100, 'person', 'the chat jumps', 1);
             INSERT INTO ticket_versions VALUES (1, 1, 100, 'bug', 'P', 'Old', 'B');",
        )
        .unwrap();
    drop(Store::open(&grown).unwrap());
    pin_token(&grown, "60f0ce410771ba71f6024742788c502d");
}
