//! Built in an export of industry's v1.0.0 tag, as an example of its
//! `millwright` crate, by `cargo xtask store-dumps`: it leaves the two
//! millwright memories the v1.0.0 code makes in the folder its first
//! argument names, running that tag's `industry-millwright`, which its
//! second argument names, as `mw-mem` runs it.
//!
//! `mem-new.db`: a memory v1.0.0 made, with a lesson and a case added.
//! `mem-grown.db`: the oldest memory, with a row in each table, after
//! v1.0.0's `mem init` brought it up to date.
//!
//! v1.0.0 stamps a row with the time it is written. The new memory's stamps
//! are then set to one time, so the dumps come out the same every time.

use std::path::Path;
use std::process::Command;

/// The tables as the oldest memory had them, with a row in each: v1.0.0's
/// own test of `mem init` (tests/it/mem.rs, `OLD`).
const OLD: &str = "
CREATE TABLE cases (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, issue INTEGER NOT NULL, signal TEXT NOT NULL, cause TEXT NOT NULL,
  action TEXT NOT NULL, evidence TEXT NOT NULL DEFAULT '', outcome TEXT NOT NULL DEFAULT 'pending',
  outcome_at TEXT, pr INTEGER, note TEXT NOT NULL DEFAULT '');
CREATE INDEX cases_signal ON cases (signal);
CREATE INDEX cases_issue ON cases (industry, factory, issue);
CREATE TABLE lessons (id INTEGER PRIMARY KEY, at TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('global', 'industry', 'factory')),
  industry TEXT, factory TEXT, topic TEXT NOT NULL, rule TEXT NOT NULL, why TEXT NOT NULL,
  seen INTEGER NOT NULL DEFAULT 1, last_seen TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'candidate' CHECK (status IN ('candidate', 'adopted', 'retired')));
CREATE TABLE lesson_cases (lesson INTEGER NOT NULL REFERENCES lessons (id),
  case_id INTEGER NOT NULL REFERENCES cases (id), PRIMARY KEY (lesson, case_id));
CREATE TABLE actions (at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
  issue INTEGER NOT NULL, verb TEXT NOT NULL, detail TEXT NOT NULL);
CREATE TABLE observations (at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
  key TEXT NOT NULL, value TEXT NOT NULL);
CREATE TABLE audits (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, target TEXT NOT NULL,
  lens TEXT NOT NULL CHECK (lens IN ('security', 'simplicity')), rev TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'done', 'abandoned')),
  ended_at TEXT, findings TEXT NOT NULL DEFAULT '');
CREATE TABLE asks (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, issue INTEGER NOT NULL, question TEXT NOT NULL, answer TEXT,
  answered_at TEXT);
INSERT INTO cases (at, industry, factory, issue, signal, cause, action) VALUES ('t', 'i1', 'f1', 7, 'cap-o', 'c', 'a');
INSERT INTO lessons (at, scope, industry, factory, topic, rule, why, seen, last_seen)
  VALUES ('t', 'factory', 'i1', 'f1', 'topic-o', 'rule o', 'why o', 3, 't');
INSERT INTO lesson_cases VALUES (1, 1);
INSERT INTO actions VALUES ('t', 'i1', 'f1', 7, 'label', 'x');
INSERT INTO observations VALUES ('t', 'i1', 'f1', 'eras', 'v');
INSERT INTO audits (at, industry, factory, target, lens, rev) VALUES ('t', 'i1', 'f1', 'web', 'security', 'abc');
INSERT INTO asks (at, industry, factory, issue, question) VALUES ('t', 'i1', 'f1', 7, 'q?');
";

/// The time the new memory's rows carry.
const AT: &str = "2026-11-23T15:38:50Z";

/// Runs `industry-millwright mem <args>` on `memory` as factory f1 of
/// industry i1, with `home` as its home.
fn mem(bin: &Path, home: &Path, memory: &Path, args: &[&str]) {
    let o = Command::new(bin)
        .arg("mem")
        .args(args)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("GIT_CEILING_DIRECTORIES", home)
        .env("MW_REPO", "o/r")
        .env("MW_FACTORY", "f1")
        .env("MW_INDUSTRY", "i1")
        .env("MW_TRAITS", "lang=bash shape=platform")
        .env("MW_MEMORY", memory)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "mem {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("the folder to write to");
    let bin = args.next().expect("v1.0.0's industry-millwright");
    let (out, bin) = (Path::new(&out), Path::new(&bin));
    let home = out.join("mem-home");
    let conf = home.join(".config/millwright");
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::write(
        conf.join("f1.env"),
        "MW_INDUSTRY=i1\nMW_FACTORY=f1\nMW_REPO=o/r\nMW_ADAPTER=tehas\nMW_TRAITS=\"lang=bash shape=platform\"\n",
    )
    .unwrap();

    let new = out.join("mem-new.db");
    mem(
        bin,
        &home,
        &new,
        &["lesson", "add", "factory", "t", "r", "w"],
    );
    mem(
        bin,
        &home,
        &new,
        &["case", "add", "8", "cap-s", "cause", "action"],
    );
    rusqlite::Connection::open(&new)
        .unwrap()
        .execute_batch(&format!(
            "UPDATE cases SET at = '{AT}'; UPDATE lessons SET at = '{AT}', last_seen = '{AT}';"
        ))
        .unwrap();

    let grown = out.join("mem-grown.db");
    rusqlite::Connection::open(&grown)
        .unwrap()
        .execute_batch(OLD)
        .unwrap();
    mem(bin, &home, &grown, &["init"]);
}
