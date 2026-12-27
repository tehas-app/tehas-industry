//! One factory's part of a memory that several factories wrote: what goes
//! into the factory's own memory, what does not, and that the memory of before
//! stays as it was. Each law runs the program as `workshop create` does, one
//! process that gives and one that takes.

use std::path::Path;
use std::process::{Command, Stdio};

use rusqlite::Connection;
use testing::TestDir;

/// A word that every row and record of the factory f2 has.
const THEIRS: &str = "gooseberry";

/// A memory of f1 and f2 in one folder, and an empty folder for f1's own.
struct Ground {
    dir: TestDir,
}

impl Ground {
    fn new(tag: &str) -> Ground {
        let g = Ground {
            dir: TestDir::new(&format!("memory-part-{tag}")),
        };
        for folder in ["before", "scratch", "own"] {
            std::fs::create_dir(g.dir.join(folder)).unwrap();
        }
        g
    }

    fn mem(&self, folder: &str, factory: &str, args: &[&str]) -> (i32, String, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_industry-millwright"));
        c.arg("mem")
            .args(args)
            .env_clear()
            .env("MW_INDUSTRY", "i1")
            .env("MW_FACTORY", factory)
            .env("HOME", self.dir.path())
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("MW_MEMORY", self.dir.join(folder).join("memory.db"));
        ended(c)
    }

    fn ok(&self, folder: &str, factory: &str, args: &[&str]) -> String {
        let (code, out, why) = self.mem(folder, factory, args);
        assert_eq!(code, 0, "{args:?}: {why}");
        out.trim().to_owned()
    }

    /// f1's part, given and taken.
    fn part(&self) {
        let program = env!("CARGO_BIN_EXE_industry-millwright");
        let mut give = Command::new(program)
            .args(["memory-part", "give", "f1"])
            .args([self.dir.join("before"), self.dir.join("scratch")])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut take = Command::new(program);
        take.args(["memory-part", "take", "f1"])
            .arg(self.dir.join("own"))
            .stdin(give.stdout.take().unwrap());
        let (code, _, why) = ended(take);
        assert!(give.wait().unwrap().success());
        assert_eq!(code, 0, "{why}");
    }

    fn sql(&self, folder: &str) -> Connection {
        Connection::open(self.dir.join(folder).join("memory.db")).unwrap()
    }

    fn one(&self, folder: &str, q: &str) -> String {
        let value = self
            .sql(folder)
            .query_row(q, [], |r| r.get::<_, rusqlite::types::Value>(0));
        match value.unwrap_or_else(|e| panic!("{q}: {e}")) {
            rusqlite::types::Value::Integer(n) => n.to_string(),
            rusqlite::types::Value::Text(t) => t,
            other => format!("{other:?}"),
        }
    }

    /// Both factories wrote of everything a memory has.
    fn both_wrote(&self) {
        for (factory, word) in [("f2", THEIRS), ("f1", "own")] {
            let ok = |args: &[&str]| self.ok("before", factory, args);
            let case = ok(&["case", "add", "7", word, word, word, word]);
            ok(&["lesson", "add", "factory", word, word, word, &case]);
            ok(&[
                "lesson",
                "add",
                "global",
                &format!("g-{word}"),
                word,
                word,
                &case,
            ]);
            ok(&["act", "7", "label", word]);
            ok(&["observe", word, word]);
            ok(&[
                "triage",
                "add",
                "7",
                "fixed",
                "loop",
                "2026-12-01T00:00:00Z",
                word,
            ]);
            ok(&["audit", "start", word, "security", "abc"]);
        }
        let db = self.sql("before");
        for (factory, word) in [("f2", THEIRS), ("f1", "own")] {
            db.execute(
                "INSERT INTO asks (at, industry, factory, issue, question)
                 VALUES ('2026-12-01T00:00:00Z', 'i1', ?1, 7, ?2)",
                [factory, word],
            )
            .unwrap();
        }
        for (industry, factory, word) in [("i1", "f1", "own"), ("i1", "f2", THEIRS)] {
            let at = self.dir.join("before/approvals").join(industry);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(factory), word).unwrap();
        }
    }
}

fn ended(mut c: Command) -> (i32, String, String) {
    let out = c.output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (
        out.status.code().unwrap_or(-1),
        text(&out.stdout),
        text(&out.stderr),
    )
}

/// Every file below `at` with its bytes.
fn files(at: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(at).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            out.extend(files(&path));
        } else {
            let bytes = std::fs::read(&path).unwrap();
            out.push((path.display().to_string(), bytes));
        }
    }
    out.sort();
    out
}

fn holds_word(bytes: &[u8], word: &str) -> bool {
    bytes.windows(word.len()).any(|w| w == word.as_bytes())
}

/// The factory's own rows go along with their ids, and no word of another's is
/// in any byte of its memory. The memory of before is as it was, byte for
/// byte.
#[test]
fn a_factorys_own_rows_go_along_and_no_word_of_anothers() {
    let g = Ground::new("own");
    g.both_wrote();
    let before = files(&g.dir.join("before"));
    g.part();
    assert_eq!(files(&g.dir.join("before")), before);
    for table in [
        "cases",
        "actions",
        "observations",
        "asks",
        "triage",
        "audits",
    ] {
        let all = format!("SELECT count(*) FROM {table}");
        assert_eq!(g.one("own", &all), "1", "{table}");
        let foreign = format!("{all} WHERE factory != 'f1'");
        assert_eq!(g.one("own", &foreign), "0", "{table}");
    }
    for table in ["cases", "asks", "triage", "audits", "lessons"] {
        let ids = format!("SELECT group_concat(id) FROM (SELECT id FROM {table} ORDER BY id)");
        let mine = match table {
            "lessons" => "SELECT group_concat(id) FROM (SELECT id FROM lessons WHERE rule = 'own' ORDER BY id)".to_owned(),
            _ => format!("SELECT group_concat(id) FROM {table} WHERE factory = 'f1'"),
        };
        assert_eq!(g.one("own", &ids), g.one("before", &mine), "{table}");
    }
    assert_eq!(g.one("own", "SELECT count(*) FROM lesson_cases"), "2");
    for (at, bytes) in files(&g.dir.join("own")) {
        assert!(!holds_word(&bytes, THEIRS), "{at}");
    }
    assert!(files(&g.dir.join("scratch")).is_empty());
}

/// Of the approvals' records its own alone, and nothing of the pseudonyms: no
/// table, no salt.
#[test]
fn of_the_approvals_and_pseudonyms_only_its_own_record_goes_along() {
    let g = Ground::new("records");
    g.both_wrote();
    for file in ["pseudonyms.tsv", "pseudonym.salt"] {
        std::fs::write(g.dir.join("before").join(file), "a-real-name\tp1\n").unwrap();
    }
    g.part();
    let own = files(&g.dir.join("own"));
    let names: Vec<&str> = own
        .iter()
        .filter_map(|(at, _)| at.split("/own/").nth(1))
        .collect();
    assert_eq!(names, ["approvals/i1/f1", "memory.db"]);
    assert_eq!(own[0].1, b"own");
    assert!(own.iter().all(|(_, b)| !holds_word(b, "a-real-name")));
}

/// Work that was held stays held. A hold on every factory, and one that
/// another factory set on this one, hold it as before and say who to ask, and
/// no column has a word or the name of the one that set it.
#[test]
fn a_hold_that_another_factory_set_holds_and_says_none_of_its_words() {
    let g = Ground::new("holds");
    std::fs::create_dir_all(g.dir.join(".config/millwright")).unwrap();
    std::fs::write(g.dir.join(".config/millwright/f1.env"), "").unwrap();
    std::fs::write(g.dir.join(".config/millwright/f2.env"), "").unwrap();
    let hold = |factory: &str, scope: &str, word: &str| {
        g.ok("before", factory, &["hold", "add", scope, word, word, word])
    };
    let all = hold("f2", "all", THEIRS);
    let on_it = hold("f2", "factory:f1", THEIRS);
    hold("f2", "factory", THEIRS);
    let own = hold("f1", "issues:7", "own");
    let lifted = hold("f2", "all", THEIRS);
    g.ok("before", "f2", &["hold", "lift", &lifted, THEIRS]);
    g.part();
    let (code, held, _) = g.mem("own", "f1", &["hold", "free", "7"]);
    assert_eq!(code, 2, "{held}");
    let ids: Vec<&str> = held.lines().filter_map(|l| l.split('\t').next()).collect();
    assert_eq!(ids, [&*all, &*on_it, &*own], "{held}");
    assert_eq!(held.matches("ask the owner").count(), 4, "{held}");
    assert_eq!(held.matches("another factory").count(), 2, "{held}");
    assert_eq!(g.one("own", "SELECT count(*) FROM holds"), "3");
    let named = "SELECT count(*) FROM holds WHERE factory = 'f2' OR target = 'f2'";
    assert_eq!(g.one("own", named), "0");
    for (at, bytes) in files(&g.dir.join("own")) {
        assert!(!holds_word(&bytes, THEIRS), "{at}");
    }
}

/// A second part adds nothing where nothing is new, and nothing that this
/// memory lifted since. A hold that was set in the memory of before since
/// then holds, under an id of its own.
#[test]
fn a_second_part_adds_only_the_holds_that_came_since() {
    let g = Ground::new("again");
    g.both_wrote();
    let first = g.ok("before", "f1", &["hold", "add", "factory", "w", "l", "one"]);
    g.part();
    g.ok("own", "f1", &["hold", "lift", &first, "w"]);
    let own = g.ok("own", "f1", &["hold", "add", "factory", "w", "l", "two"]);
    let count = |table: &str| g.one("own", &format!("SELECT count(*) FROM {table}"));
    let before: Vec<String> = ["cases", "holds", "lessons"].map(count).into();
    g.part();
    assert_eq!(before, ["cases", "holds", "lessons"].map(count));
    g.ok(
        "before",
        "f1",
        &["hold", "add", "factory", "w", "l", "three"],
    );
    g.part();
    g.part();
    let held = g.ok("own", "f1", &["hold", "list"]);
    let texts: Vec<&str> = held.lines().filter_map(|l| l.rsplit('\t').next()).collect();
    assert_eq!(texts, ["two", "three"], "{held}");
    assert_eq!(held.lines().next().unwrap().split('\t').next(), Some(&*own));
}

/// Where there was no memory the factory's begins empty, and what it writes
/// itself stays when a memory of before turns up later.
#[test]
fn without_a_memory_of_before_the_factorys_own_begins_empty() {
    let g = Ground::new("none");
    g.part();
    assert_eq!(g.one("own", "SELECT count(*) FROM holds"), "0");
    g.ok("own", "f1", &["case", "add", "9", "s", "c", "a"]);
    g.both_wrote();
    g.part();
    assert_eq!(g.one("own", "SELECT issue FROM cases"), "9");
}

/// A hold on all is set by one session in its own memory, so it holds that
/// factory alone, and the one who sets it reads so.
#[test]
fn a_hold_on_all_in_a_memory_of_one_factory_says_that_it_holds_that_one() {
    let g = Ground::new("all");
    g.part();
    let add = ["hold", "add", "all", "w", "l", "t"];
    let (code, id, why) = g.mem("own", "f1", &add);
    assert_eq!((code, id.trim()), (0, "1"), "{why}");
    assert!(why.contains("f1 alone"), "{why}");
    let (code, _, why) = g.mem("before", "f1", &add);
    assert_eq!((code, &*why), (0, ""));
}

/// A part that did not come whole changes nothing, so the next run gives it
/// again; it is not taken for a memory that was never there.
#[test]
fn a_part_that_was_cut_is_refused_and_leaves_the_memory_to_the_next_one() {
    let g = Ground::new("cut");
    g.both_wrote();
    let program = env!("CARGO_BIN_EXE_industry-millwright");
    let whole = Command::new(program)
        .args(["memory-part", "give", "f1"])
        .args([g.dir.join("before"), g.dir.join("scratch")])
        .output()
        .unwrap()
        .stdout;
    for cut in [&whole[..0], &whole[..whole.len() - 1]] {
        let at = g.dir.join("cut");
        std::fs::write(&at, cut).unwrap();
        let mut take = Command::new(program);
        take.args(["memory-part", "take", "f1"])
            .arg(g.dir.join("own"))
            .stdin(std::fs::File::open(&at).unwrap());
        let (code, _, why) = ended(take);
        assert_eq!(code, 1, "{why}");
        assert!(files(&g.dir.join("own")).is_empty());
    }
    g.part();
    assert_eq!(g.one("own", "SELECT count(*) FROM cases"), "1");
}

/// A memory that does not read stops the part and is named, whichever of the
/// two it is, and nothing is changed. Put aside in its folder it is out of the
/// way: the factory's own begins without it.
#[test]
fn a_memory_that_does_not_read_is_named_and_out_of_the_way_once_put_aside() {
    let program = env!("CARGO_BIN_EXE_industry-millwright");
    let g = Ground::new("unread");
    let broken = |folder: &str| {
        let at = g.dir.join(folder).join("memory.db");
        std::fs::write(
            &at,
            "no database, and longer than the head of one is".repeat(9),
        )
        .unwrap();
        at
    };
    let aside = |folder: &str| {
        let folder = g.dir.join(folder);
        std::fs::create_dir(folder.join("aside")).unwrap();
        std::fs::rename(folder.join("memory.db"), folder.join("aside/memory.db")).unwrap();
    };
    let named = |c: Command, at: &Path| {
        let was = std::fs::read(at).unwrap();
        let (code, _, why) = ended(c);
        assert_eq!(code, 1, "{why}");
        assert!(why.contains(&at.display().to_string()), "{why}");
        assert_eq!(std::fs::read(at).unwrap(), was);
    };
    let at = broken("before");
    let mut give = Command::new(program);
    give.args(["memory-part", "give", "f1"])
        .args([g.dir.join("before"), g.dir.join("scratch")]);
    named(give, &at);
    aside("before");

    let at = broken("own");
    let none = g.dir.join("none");
    std::fs::write(&none, "0\n").unwrap();
    let mut take = Command::new(program);
    take.args(["memory-part", "take", "f1"])
        .arg(g.dir.join("own"))
        .stdin(std::fs::File::open(&none).unwrap());
    named(take, &at);
    aside("own");
    g.part();
    assert_eq!(g.one("own", "SELECT count(*) FROM holds"), "0");
}

/// One whose head reads and whose rows do not is named too, by the end that
/// meets it.
#[test]
fn a_memory_with_rows_that_do_not_read_is_named() {
    let program = env!("CARGO_BIN_EXE_industry-millwright");
    let g = Ground::new("middle");
    g.both_wrote();
    g.part();
    for folder in ["before", "own"] {
        g.ok("before", "f1", &["hold", "add", "all", "kim", "never", "x"]);
        let at = g.dir.join(folder).join("memory.db");
        let part = Command::new(program)
            .args(["memory-part", "give", "f1"])
            .args([g.dir.join("before"), g.dir.join("scratch")])
            .output()
            .unwrap();
        let given = g.dir.join("given");
        std::fs::write(&given, &part.stdout).unwrap();
        // Where the holds are, which both ends read or write.
        let (page, size) = (
            g.one(
                folder,
                "SELECT rootpage FROM sqlite_master WHERE name = 'holds'",
            ),
            g.one(folder, "PRAGMA page_size"),
        );
        let (page, size): (usize, usize) = (page.parse().unwrap(), size.parse().unwrap());
        let whole = std::fs::read(&at).unwrap();
        let mut bytes = whole.clone();
        bytes[(page - 1) * size..page * size].fill(0xff);
        std::fs::write(&at, bytes).unwrap();
        let mut c = Command::new(program);
        if folder == "before" {
            c.args(["memory-part", "give", "f1"])
                .args([g.dir.join("before"), g.dir.join("scratch")]);
        } else {
            c.args(["memory-part", "take", "f1"])
                .arg(g.dir.join("own"))
                .stdin(std::fs::File::open(&given).unwrap());
        }
        let (code, _, why) = ended(c);
        assert_eq!(code, 1, "{folder}: {why}");
        assert!(why.contains(&at.display().to_string()), "{folder}: {why}");
        std::fs::write(&at, whole).unwrap();
    }
}

/// The holds that stand in a memory are said a line each, for a person who
/// goes back to an earlier release. A lifted one is not, and where there is no
/// memory there is nothing to say.
#[test]
fn the_holds_that_stand_are_said_in_words() {
    let g = Ground::new("holds");
    let holds = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_industry-millwright"));
        c.args(["memory-part", "holds"]).arg(g.dir.join("own"));
        ended(c)
    };
    assert_eq!(holds(), (0, String::new(), String::new()));
    g.ok(
        "own",
        "f1",
        &["hold", "add", "all", "kim", "the audit", "no merges"],
    );
    g.ok(
        "own",
        "f1",
        &["hold", "add", "issues:12,34", "kim", "Monday", "wait"],
    );
    g.ok(
        "own",
        "f1",
        &["hold", "add", "factory", "kim", "never", "gone"],
    );
    g.ok("own", "f1", &["hold", "lift", "3", "kim"]);
    let said = "hold 1 on all, set by kim, until the audit: no merges\n\
                hold 2 on issues 12,34, set by kim, until Monday: wait\n";
    assert_eq!(holds(), (0, said.to_owned(), String::new()));
}
