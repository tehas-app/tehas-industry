//! The millwright's memory: `init`, `case` and `lesson`, run as
//! `industry-millwright mem` the way `mw-mem` runs it, against a file in a
//! scratch directory. These are the script's cases from
//! `skills/millwright/scripts/test.sh`.
//!
//! Set `MW_MEM_SCRIPT` to a `mw-mem` from before the move to run the same
//! cases against the script, with the settings in a file as it reads them:
//! the cases that are the binary's alone say so and are left out then.

use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;
use testing::TestDir;

struct Factory {
    industry: &'static str,
    name: &'static str,
    traits: &'static str,
}

const F1: Factory = Factory {
    industry: "i1",
    name: "f1",
    traits: "lang=bash shape=platform",
};
const F2: Factory = Factory {
    industry: "i1",
    name: "f2",
    traits: "lang=bash lang=rust",
};
const F3: Factory = Factory {
    industry: "i2",
    name: "f3",
    traits: "lang=rust",
};

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

struct Mem {
    dir: TestDir,
    db: PathBuf,
}

fn script() -> Option<PathBuf> {
    std::env::var_os("MW_MEM_SCRIPT").map(PathBuf::from)
}

impl Mem {
    fn new() -> Mem {
        let dir = TestDir::new("mw-mem");
        let conf = dir.join(".config/millwright");
        std::fs::create_dir_all(&conf).unwrap();
        for f in [F1, F2, F3] {
            std::fs::write(
                conf.join(format!("{}.env", f.name)),
                format!(
                    "MW_INDUSTRY={}\nMW_FACTORY={}\nMW_REPO=o/r\nMW_ADAPTER=tehas\nMW_TRAITS=\"{}\"\n",
                    f.industry, f.name, f.traits
                ),
            )
            .unwrap();
        }
        let db = dir.join("m.db");
        Mem { dir, db }
    }

    /// One verb as factory `f`, with `env` added.
    fn run_as(&self, f: &Factory, env: &[(&str, &str)], args: &[&str]) -> Out {
        let mut c = match script() {
            Some(s) => Command::new(s),
            None => {
                let mut c = Command::new(env!("CARGO_BIN_EXE_industry-millwright"));
                c.arg("mem");
                c
            }
        };
        c.args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.dir)
            .env("MW_FACTORY", f.name)
            .env("MW_MEMORY", &self.db)
            .env("GIT_CEILING_DIRECTORIES", &self.dir);
        if script().is_none() {
            c.env("MW_INDUSTRY", f.industry).env("MW_TRAITS", f.traits);
        }
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().expect("the memory runs");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    fn run(&self, args: &[&str]) -> Out {
        self.run_as(&F1, &[], args)
    }

    /// The verb's output, which must succeed.
    fn ok(&self, args: &[&str]) -> String {
        self.ok_with(&[], args)
    }

    fn ok_with(&self, env: &[(&str, &str)], args: &[&str]) -> String {
        let o = self.run_as(&F1, env, args);
        assert_eq!(o.code, 0, "{args:?}: {}", o.stderr);
        o.stdout.trim_end_matches('\n').to_owned()
    }

    fn code(&self, args: &[&str]) -> i32 {
        self.run(args).code
    }

    fn sql(&self) -> Connection {
        Connection::open(&self.db).unwrap()
    }

    fn one(&self, q: &str) -> String {
        self.sql()
            .query_row(q, [], |r| {
                let v: rusqlite::types::Value = r.get(0)?;
                Ok(match v {
                    rusqlite::types::Value::Null => String::new(),
                    rusqlite::types::Value::Integer(n) => n.to_string(),
                    rusqlite::types::Value::Text(t) => t,
                    other => format!("{other:?}"),
                })
            })
            .unwrap()
    }

    fn age(&self, id: &str, days: u32) {
        self.sql()
            .execute(
                &format!(
                    "UPDATE lessons SET last_seen = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{days} days') WHERE id = {id}"
                ),
                [],
            )
            .unwrap();
    }
}

#[test]
fn a_case_is_added_closed_and_listed() {
    let m = Mem::new();
    let c1 = m.ok(&[
        "case",
        "add",
        "12",
        "cap-a",
        "it's the host",
        "blocked by=9",
        "file:1",
    ]);
    assert_eq!(c1, "1", "case add prints an id, quotes and all");
    assert_eq!(
        m.one("SELECT cause FROM cases WHERE id = 1"),
        "it's the host"
    );
    assert_eq!(m.code(&["case", "add", "x", "cap-a", "c", "a"]), 64);
    assert_eq!(m.code(&["case", "add", "12", "cap-a", "c"]), 64);
    let open = m.ok(&["case", "open"]);
    assert_eq!(open.lines().filter(|l| l.contains(" 12 ")).count(), 1);
    m.ok(&["case", "outcome", &c1, "shipped", "34", "merged"]);
    assert_eq!(m.ok(&["case", "open"]), "", "an outcome closes the case");
    assert_eq!(
        m.one("SELECT outcome || '|' || pr || '|' || note || '|' || (outcome_at IS NOT NULL) FROM cases WHERE id = 1"),
        "shipped|34|merged|1"
    );
    assert_eq!(m.code(&["case", "outcome", "99", "shipped"]), 1);
    let c9 = m.ok(&["case", "add", "14", "cap-a", "c", "a"]);
    let o = m.run(&["case", "outcome", &c9, "shipped", "owner/repo#5", "note"]);
    assert_eq!(o.code, 64);
    assert!(
        o.stderr.contains(
            "<pr (the pull request's number, as 5)> wants an integer, not 'owner/repo#5'"
        ),
        "{}",
        o.stderr
    );
    assert_eq!(m.code(&["case", "outcome", &c9, "landed"]), 64);
    m.ok(&["case", "outcome", &c9, "shipped", "5", "note"]);
    assert_eq!(m.code(&["case", "nosuch"]), 64);
}

#[test]
fn case_open_prints_columns_under_a_header() {
    let m = Mem::new();
    m.ok(&["case", "add", "12", "cap-a", "c", "blocked by=9"]);
    m.ok(&["case", "add", "7", "x", "c", "y"]);
    m.run_as(&F2, &[], &["case", "add", "8", "other", "c", "z"]);
    let open = m.ok(&["case", "open"]);
    let lines: Vec<&str> = open.lines().collect();
    assert_eq!(lines.len(), 4, "{open}");
    assert_eq!(
        lines[0],
        "id  at                    issue  signal  action      "
    );
    assert_eq!(
        lines[1],
        "--  --------------------  -----  ------  ------------"
    );
    assert!(lines[2].starts_with("1   20") && lines[2].ends_with("  12     cap-a   blocked by=9"));
    assert!(
        lines[3].ends_with("  7      x       y           "),
        "{:?}",
        lines[3]
    );
}

#[test]
fn a_case_carries_the_traits_and_the_skills_commit() {
    let m = Mem::new();
    m.ok_with(
        &[("MW_SKILLS_COMMIT", "c1")],
        &["case", "add", "20", "cap-t", "cause", "act"],
    );
    m.run_as(&F2, &[], &["case", "add", "21", "cap-t", "cause", "act"]);
    assert_eq!(
        m.one("SELECT traits || '|' || skills FROM cases WHERE id = 1"),
        "lang=bash shape=platform|c1"
    );
    assert_eq!(
        m.one("SELECT traits FROM cases WHERE id = 2"),
        "lang=bash lang=rust",
        "the traits are stored one space apart"
    );
}

#[test]
fn a_hand_run_session_writes_its_checkouts_commit() {
    if script().is_some() {
        return; // The script reads its own folder; the shim names it here.
    }
    let m = Mem::new();
    let checkout = m.dir.join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(&checkout)
            .args(args)
            .env("GIT_CEILING_DIRECTORIES", &m.dir)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "one",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    let dir = checkout.to_str().unwrap();
    m.ok_with(
        &[("MW_SCRIPTS_DIR", dir)],
        &["case", "add", "1", "cap-a", "cause", "action"],
    );
    assert_eq!(m.one("SELECT skills FROM cases WHERE id = 1"), head);
    std::fs::remove_dir_all(checkout.join(".git")).unwrap();
    m.ok_with(
        &[("MW_SCRIPTS_DIR", dir)],
        &["case", "add", "1", "cap-a", "cause", "action"],
    );
    assert_eq!(
        m.one("SELECT skills FROM cases WHERE id = 2"),
        "",
        "outside git the commit is empty"
    );
}

#[test]
fn a_lesson_is_added_and_seen_by_id_or_topic() {
    let m = Mem::new();
    let c1 = m.ok(&["case", "add", "12", "cap-a", "c", "a"]);
    let l1 = m.ok(&[
        "lesson", "add", "factory", "topic-f", "rule f", "why f", &c1,
    ]);
    let l2 = m.ok(&["lesson", "add", "industry", "topic-i", "rule i", "why i"]);
    m.ok(&["lesson", "add", "global", "topic-g", "rule g", "why g"]);
    assert_eq!(
        m.one(&format!(
            "SELECT case_id FROM lesson_cases WHERE lesson = {l1}"
        )),
        c1
    );
    assert_eq!(
        m.one(&format!("SELECT scope || '|' || industry || '|' || coalesce(factory, '-') FROM lessons WHERE id = {l2}")),
        "industry|i1|-"
    );
    assert_eq!(
        m.one("SELECT coalesce(industry, '-') || coalesce(factory, '-') FROM lessons WHERE topic = 'topic-g'"),
        "--"
    );
    assert_eq!(
        m.ok(&["lesson", "seen", &l2]),
        format!("seen #{l2} topic-i (now 2)")
    );
    assert_eq!(
        m.ok(&["lesson", "seen", "topic-i", &c1]),
        format!("seen #{l2} topic-i (now 3)")
    );
    assert_eq!(
        m.one(&format!(
            "SELECT count(*) FROM lesson_cases WHERE lesson = {l2}"
        )),
        "1"
    );
    m.ok(&["lesson", "seen", "topic-i", &c1]);
    assert_eq!(
        m.one(&format!(
            "SELECT count(*) FROM lesson_cases WHERE lesson = {l2}"
        )),
        "1",
        "a case links a lesson once"
    );
    assert_eq!(m.code(&["lesson", "seen", "no-such-topic"]), 1);
    assert_eq!(m.code(&["lesson", "seen", "99"]), 1);
    assert_eq!(m.code(&["lesson", "seen", "topic-i", "x"]), 64);
    assert_eq!(
        m.code(&["lesson", "add", "factory", "t", "r", "w", "x"]),
        64
    );
    assert_eq!(m.code(&["lesson", "add", "world", "t", "r", "w"]), 64);
    assert_eq!(m.code(&["lesson", "add", "factory", "t", "r"]), 64);
    assert_eq!(m.code(&["lesson", "nosuch"]), 64);
    // A retired lesson is not seen by its topic.
    m.ok(&["lesson", "set", &l1, "retired", "tester", "the fix merged"]);
    assert_eq!(m.code(&["lesson", "seen", "topic-f"]), 1);
    m.ok(&["lesson", "set", &l1, "adopted"]);
    assert_eq!(
        m.one(&format!("SELECT status FROM lessons WHERE id = {l1}")),
        "adopted"
    );
    m.ok(&["lesson", "set", &l1, "candidate"]);
    assert_eq!(m.code(&["lesson", "set", "99", "adopted"]), 1);
    assert_eq!(m.code(&["lesson", "set", &l1, "gone"]), 64);
    assert_eq!(m.code(&["lesson", "set", "x", "adopted"]), 64);
}

#[test]
fn a_trait_lesson_stores_its_trait() {
    let m = Mem::new();
    let lt = m.ok(&[
        "lesson",
        "add",
        "trait:lang=rust",
        "topic-r",
        "rule r",
        "why r",
    ]);
    assert_eq!(
        m.one(&format!(
            "SELECT scope || ' ' || trait || coalesce(industry, '-') FROM lessons WHERE id = {lt}"
        )),
        "trait lang=rust-"
    );
    assert_eq!(
        m.code(&["lesson", "add", "trait:color=red", "t", "r", "w"]),
        64
    );
}

#[test]
fn stale_lists_this_factorys_old_lessons_oldest_first() {
    let m = Mem::new();
    let add = |f: &Factory, scope: &str, topic: &str| {
        let o = m.run_as(
            f,
            &[],
            &[
                "lesson",
                "add",
                scope,
                topic,
                &format!("rule {topic}"),
                &format!("why {topic}"),
            ],
        );
        assert_eq!(o.code, 0, "{}", o.stderr);
        o.stdout.trim().to_owned()
    };
    let old = add(&F1, "factory", "s-old");
    let young = add(&F1, "factory", "s-young");
    let global = add(&F1, "global", "s-global");
    let ind = add(&F1, "industry", "s-ind");
    let tr = add(&F1, "trait:lang=bash", "s-trait");
    let other = add(&F2, "factory", "s-other");
    let gone = add(&F1, "factory", "s-gone");
    let adopted = add(&F1, "factory", "s-adopted");
    m.ok(&[
        "lesson",
        "set",
        &gone,
        "retired",
        "tester",
        "the fix merged",
    ]);
    m.ok(&["lesson", "set", &adopted, "adopted"]);
    for id in [&old, &global, &ind, &tr, &other, &gone, &adopted] {
        m.age(id, 30);
    }
    m.age(&young, 3);
    let out = m.ok(&["lesson", "stale", "14"]);
    let topics: Vec<&str> = out
        .lines()
        .map(|l| l.split(" | ").nth(2).unwrap())
        .collect();
    assert_eq!(topics, ["s-old", "s-adopted"], "{out}");
    let first = out.lines().next().unwrap();
    assert!(first.starts_with(&format!("#{old} | ")), "{first}");
    assert!(
        first.ends_with(" | s-old | rule s-old | why s-old"),
        "{first}"
    );

    m.ok(&["lesson", "keep", &old]);
    assert!(
        !m.ok(&["lesson", "stale", "14"]).contains("s-old"),
        "a kept lesson waits until it ages"
    );
    m.sql()
        .execute(
            &format!("UPDATE lessons SET reviewed_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-20 days') WHERE id = {old}"),
            [],
        )
        .unwrap();
    assert!(
        m.ok(&["lesson", "stale", "14"]).contains("s-old"),
        "a lesson kept long ago is listed again"
    );
    assert_eq!(
        m.code(&["lesson", "keep", &other]),
        1,
        "another factory's lesson"
    );
    assert_eq!(
        m.code(&["lesson", "keep", &global]),
        1,
        "a lesson of another scope"
    );
    assert_eq!(
        m.one(&format!("SELECT count(*) FROM lessons WHERE id IN ({other}, {global}) AND reviewed_at IS NOT NULL")),
        "0"
    );
    assert_eq!(m.code(&["lesson", "stale", "soon"]), 64);
    assert_eq!(m.code(&["lesson", "keep", "soon"]), 64);
    assert_eq!(m.code(&["lesson", "stale"]), 64);

    let mut last = String::new();
    for n in 1..=22 {
        last = add(&F1, "factory", &format!("s-many-{n}"));
        m.age(&last, 100 + n);
    }
    let out = m.ok(&["lesson", "stale", "14"]);
    assert_eq!(out.lines().count(), 20, "at most 20");
    assert!(out.starts_with(&format!("#{last} | ")), "oldest first");
}

#[test]
fn a_lesson_under_a_setting_records_the_value_and_rests_on_a_source() {
    let m = Mem::new();
    let feed = |v: &'static str| [("MW_FEED", v)];
    let off = m.ok_with(
        &feed("0"),
        &[
            "lesson",
            "add",
            "--under",
            "MW_FEED",
            "--source",
            "instance.env:TEHAS_MILLWRIGHT_FEED",
            "factory",
            "feed-first",
            "give no first ready",
            "the feed is off",
        ],
    );
    assert_eq!(
        m.one(&format!(
            "SELECT setting || '|' || source FROM lessons WHERE id = {off}"
        )),
        "MW_FEED=0|instance.env:TEHAS_MILLWRIGHT_FEED"
    );
    let stale = m.ok_with(&feed("1"), &["lesson", "stale", "14"]);
    assert_eq!(
        stale
            .lines()
            .filter(|l| l.starts_with(&format!("#{off} | "))
                && l.ends_with(" | the feed is off | written under MW_FEED=0, now MW_FEED=1"))
            .count(),
        1,
        "stale lists it once the feed is 1, young as it is: {stale}"
    );
    assert!(
        !m.ok_with(&feed("0"), &["lesson", "stale", "14"])
            .contains("feed-first")
    );
    // Unset reads as the default.
    assert!(!m.ok(&["lesson", "stale", "14"]).contains("feed-first"));

    let refused = |args: &[&str]| m.run_as(&F1, &feed("1"), args).code;
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "factory",
            "feed-rule",
            "treat MW_FEED as 0 regardless",
            "the bot labels"
        ]),
        64
    );
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "factory",
            "feed-rule",
            "read it",
            "TEHAS_MILLWRIGHT_FEED was set"
        ]),
        64
    );
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "--source",
            "observed",
            "factory",
            "feed-rule",
            "treat MW_FEED as 0",
            "w"
        ]),
        64,
        "behaviour is not a source for a setting"
    );
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "--under",
            "MW_FEED",
            "factory",
            "feed-rule",
            "r",
            "on"
        ]),
        64
    );
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "--under",
            "MW_NOSUCH",
            "--source",
            "a.env:X",
            "factory",
            "t",
            "r",
            "w"
        ]),
        64
    );
    assert_eq!(
        refused(&[
            "lesson", "add", "--source", "no colon", "factory", "t", "r", "w"
        ]),
        64
    );
    assert_eq!(
        m.one("SELECT count(*) FROM lessons"),
        "1",
        "nothing refused was stored"
    );

    let read = m.ok_with(
        &feed("1"),
        &[
            "lesson",
            "add",
            "--source",
            "instance.env:TEHAS_MILLWRIGHT_FEED",
            "factory",
            "feed-read",
            "read the feed from MW_FEED",
            "the chat sets it",
        ],
    );
    let obs = m.ok(&[
        "lesson", "add", "--source", "observed", "factory", "t-obs", "r", "w",
    ]);
    assert_eq!(
        m.one(&format!("SELECT source FROM lessons WHERE id = {obs}")),
        "observed"
    );
    let grant = m.ok_with(
        &[("MW_GRANT", "millwright")],
        &[
            "lesson",
            "add",
            "--under",
            "MW_GRANT",
            "--source",
            "a.env:MW_GRANT",
            "industry",
            "g",
            "r",
            "w",
        ],
    );
    assert_eq!(
        m.one(&format!("SELECT setting FROM lessons WHERE id = {grant}")),
        "MW_GRANT=millwright"
    );

    // An older lesson that names the setting with no source, in a scope one
    // factory does not own.
    m.sql()
        .execute(
            "INSERT INTO lessons (at, scope, industry, topic, rule, why, last_seen)
             VALUES ('t', 'industry', 'i1', 'feed-old', 'treat MW_FEED as 0 regardless', 'the bot labels', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            [],
        )
        .unwrap();
    let out = m.ok_with(&feed("1"), &["lesson", "stale", "14"]);
    assert_eq!(
        out.lines()
            .filter(
                |l| l.contains("| feed-old |") && l.ends_with("| names a setting with no source")
            )
            .count(),
        1,
        "{out}"
    );
    assert!(!out.contains(&format!("#{read} ")), "not one with a source");

    let old = m.one("SELECT id FROM lessons WHERE topic = 'feed-old'");
    assert_eq!(m.code(&["lesson", "set", &old, "retired"]), 64);
    assert_eq!(m.code(&["lesson", "set", &old, "retired", "tester"]), 64);
    assert_eq!(
        m.ok(&[
            "lesson",
            "set",
            &old,
            "retired",
            "tester",
            "read as off from the bot's labels"
        ]),
        format!("retired #{old} by tester")
    );
    assert_eq!(
        m.one(&format!("SELECT status || '|' || retired_by || '|' || (retired_at IS NOT NULL) FROM lessons WHERE id = {old}")),
        "retired|tester|1"
    );
    assert_eq!(
        m.one("SELECT verb || '|' || detail || '|' || industry || factory FROM actions WHERE issue = 0"),
        format!("lesson-retired|#{old} by tester: read as off from the bot's labels|i1f1")
    );
    assert_eq!(
        m.code(&["lesson", "set", "999", "retired", "tester", "why"]),
        1
    );
    assert_eq!(
        m.one("SELECT count(*) FROM actions"),
        "1",
        "a failed retirement logs nothing"
    );
}

/// The tables as the oldest memory had them, with a row in each.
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

#[test]
fn init_brings_an_older_memory_up_to_date_and_keeps_every_row() {
    let m = Mem::new();
    m.sql().execute_batch(OLD).unwrap();
    m.ok(&["init"]);
    assert_eq!(
        m.one(
            "SELECT (SELECT count(*) FROM cases) || (SELECT count(*) FROM lessons)
            || (SELECT count(*) FROM lesson_cases) || (SELECT count(*) FROM actions)
            || (SELECT count(*) FROM observations) || (SELECT count(*) FROM audits)
            || (SELECT count(*) FROM asks)"
        ),
        "1111111"
    );
    assert_eq!(
        m.one("SELECT l.id || '|' || l.seen || '|' || lc.case_id FROM lessons l JOIN lesson_cases lc ON lc.lesson = l.id"),
        "1|3|1",
        "the lesson keeps its id, count and case"
    );
    for (table, column) in [
        ("cases", "traits"),
        ("cases", "skills"),
        ("actions", "skills"),
        ("asks", "options"),
        ("lessons", "trait"),
        ("lessons", "reviewed_at"),
        ("lessons", "setting"),
        ("lessons", "source"),
        ("lessons", "retired_at"),
        ("lessons", "retired_by"),
    ] {
        assert_eq!(
            m.one(&format!(
                "SELECT count(*) FROM pragma_table_info('{table}') WHERE name = '{column}'"
            )),
            "1",
            "{table}.{column}"
        );
    }
    for table in ["holds", "triage"] {
        assert_eq!(
            m.one(&format!(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = '{table}'"
            )),
            "1",
            "{table}"
        );
    }
    m.ok(&["lesson", "add", "trait:lang=bash", "topic-n", "r", "w"]);
    m.sql()
        .execute("INSERT INTO audits (at, industry, factory, target, lens, rev) VALUES ('t', 'i1', 'f1', 'o/r', 'patrol', 'd')", [])
        .expect("the audits table takes a patrol");
    m.ok_with(
        &[("MW_SKILLS_COMMIT", "c1")],
        &["case", "add", "8", "cap-s", "cause", "action"],
    );
    assert_eq!(m.one("SELECT skills FROM cases WHERE issue = 8"), "c1");
    assert_eq!(
        m.one("SELECT skills FROM cases WHERE issue = 7"),
        "",
        "an old row has no commit"
    );
    m.ok(&["init"]);
    assert_eq!(
        m.one("SELECT count(*) FROM lessons"),
        "2",
        "migrating twice changes nothing"
    );
}

#[test]
fn a_memory_from_before_the_setting_columns_gains_them() {
    let m = Mem::new();
    m.ok(&["lesson", "add", "factory", "t", "r", "w"]);
    m.sql()
        .execute_batch(
            "ALTER TABLE lessons DROP COLUMN setting; ALTER TABLE lessons DROP COLUMN source;
             ALTER TABLE lessons DROP COLUMN retired_at; ALTER TABLE lessons DROP COLUMN retired_by;
             ALTER TABLE lessons DROP COLUMN reviewed_at;",
        )
        .unwrap();
    m.ok(&["lesson", "stale", "1"]);
    assert_eq!(
        m.one("SELECT (SELECT count(*) FROM pragma_table_info('lessons') WHERE name IN ('setting', 'source', 'retired_at', 'retired_by', 'reviewed_at')) || ' ' || (SELECT count(*) FROM lessons)"),
        "5 1"
    );
}

#[test]
fn init_makes_the_folder_and_is_safe_to_repeat() {
    let m = Mem::new();
    let deep = m.dir.join("a/b/memory.db");
    let deep = deep.to_str().unwrap();
    m.ok_with(&[("MW_MEMORY", deep)], &["init"]);
    m.ok_with(&[("MW_MEMORY", deep)], &["init"]);
    assert!(Path::new(deep).is_file());
}

/// A missing or malformed setting stops the verb before the memory is
/// touched. The script's own loader is tested in test.sh.
#[test]
fn a_bad_setting_stops_before_the_memory_is_made() {
    if script().is_some() {
        return;
    }
    let m = Mem::new();
    let bin = env!("CARGO_BIN_EXE_industry-millwright");
    let run = |env: &[(&str, &str)]| {
        let mut c = Command::new(bin);
        c.args(["mem", "case", "add", "1", "s", "c", "a"])
            .env_clear()
            .env("HOME", &m.dir)
            .env("MW_MEMORY", &m.db)
            .env("MW_INDUSTRY", "i1")
            .env("MW_FACTORY", "f1");
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    };
    for (env, says) in [
        (&[("MW_FACTORY", "")][..], "MW_FACTORY is not set"),
        (&[("MW_INDUSTRY", "")][..], "MW_INDUSTRY is not set"),
        (
            &[("MW_TRAITS", "lang=bash color=red")][..],
            "outside traits/README.md: color=red",
        ),
        (&[("MW_FEED", "2")][..], "MW_FEED is 0 or 1, not 2"),
        (
            &[("MW_GRANT", "anyone")][..],
            "MW_GRANT is owner or millwright",
        ),
        (&[("MW_REACH", "http")][..], "MW_REACH is ssh or mcp"),
        (
            &[("MW_STALE_HOURS", "0")][..],
            "MW_STALE_HOURS is whole hours, 1 to 720, not 0",
        ),
        (&[("MW_STALE_HOURS", "721")][..], "1 to 720"),
    ] {
        let (code, err) = run(env);
        assert_eq!(code, Some(78), "{env:?}: {err}");
        assert!(err.contains(says), "{env:?}: {err}");
        assert!(!m.db.exists(), "{env:?} made the memory");
    }
    assert_eq!(run(&[]).0, Some(0));
}
