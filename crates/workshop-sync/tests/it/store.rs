use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use queue::ticket::{Hold, Source, Ticket};
use queue::{Order, Pin};
use testing::TestDir;
use workshop_sessions::{Keep, Kind, Left, Line, ShiftEnd, Waits, Why, waits_of};
use workshop_sync::ticket_chat::{PENDING_STALE, thread};
use workshop_sync::{
    ChangeRow, ChatKind, CommentKey, Filed, HistoryRow, SAID_KEPT, SAID_KEYS_MAX, SENT_KEPT, Sent,
    Store, Whose,
};

fn dir() -> TestDir {
    TestDir::new("chat-store")
}

fn line(kind: Kind, text: &str, at: i64) -> Line {
    Line {
        kind,
        text: text.to_string(),
        links: Vec::new(),
        at,
        from: None,
    }
}

fn open(p: &Path) -> Store {
    Store::open(p).unwrap()
}

#[test]
fn lines_survive_reopen() {
    let d = dir();
    let first = line(Kind::Admin, "start #2 first", 100);
    let second = Line {
        kind: Kind::Question,
        text: "Can you approve #7?".into(),
        links: vec!["https://github.com/acme/acme-web/issues/7".into()],
        at: 101,
        from: None,
    };
    let (a, b) = {
        let s = open(&d.join("chat.db"));
        (
            s.append("acme", &first).unwrap(),
            s.append("acme", &second).unwrap(),
        )
    };
    assert!(b > a);
    let s = open(&d.join("chat.db"));
    assert_eq!(
        s.since("acme", 0, 10).unwrap(),
        vec![(a, first), (b, second)]
    );
}

#[test]
fn since_pages_in_order() {
    let d = dir();
    let s = open(&d.join("chat.db"));
    let seqs: Vec<i64> = (0..5)
        .map(|i| {
            s.append("acme", &line(Kind::Millwright, &format!("line {i}"), i))
                .unwrap()
        })
        .collect();

    let page = s.since("acme", 0, 2).unwrap();
    assert_eq!(page.iter().map(|(n, _)| *n).collect::<Vec<_>>(), seqs[..2]);
    assert_eq!(page[0].1.text, "line 0");

    let next = s.since("acme", page[1].0, 2).unwrap();
    assert_eq!(next.iter().map(|(n, _)| *n).collect::<Vec<_>>(), seqs[2..4]);

    let last = s.since("acme", next[1].0, 2).unwrap();
    assert_eq!(last.iter().map(|(n, _)| *n).collect::<Vec<_>>(), seqs[4..]);

    assert!(s.since("acme", seqs[4], 2).unwrap().is_empty());
}

#[test]
fn factories_are_separate() {
    let d = dir();
    let s = open(&d.join("chat.db"));
    s.append("acme", &line(Kind::Note, "acme restarted", 1))
        .unwrap();
    s.append("acme-web", &line(Kind::Note, "acme-web restarted", 2))
        .unwrap();
    s.set_order(
        "acme",
        &Order {
            priority: vec![Pin::Issue(9)],
            epics: vec![],
            loose: vec![9],
        },
    )
    .unwrap();
    s.set_cursor("acme", "41").unwrap();

    let web = s.since("acme-web", 0, 10).unwrap();
    assert_eq!(web.len(), 1);
    assert_eq!(web[0].1.text, "acme-web restarted");
    assert_eq!(s.since("acme", 0, 10).unwrap()[0].1.text, "acme restarted");
    assert!(s.order("acme-web").unwrap().priority.is_empty());
    assert_eq!(s.cursor("acme-web").unwrap(), None);
    assert_eq!(s.cursor("acme").unwrap().as_deref(), Some("41"));
}

#[test]
fn order_round_trips() {
    let d = dir();
    let o = Order {
        priority: vec![Pin::Epic(1), Pin::Issue(9)],
        epics: vec![1, 4],
        loose: vec![9, 6, 2],
    };
    {
        let s = open(&d.join("chat.db"));
        s.set_order("acme", &o).unwrap();
        let later = Order {
            priority: vec![],
            ..o.clone()
        };
        s.set_order("acme", &later).unwrap();
        s.set_order("acme", &o).unwrap();
        s.set_cursor("acme", "7").unwrap();
        s.set_cursor("acme", "8").unwrap();
    }
    let s = open(&d.join("chat.db"));
    assert_eq!(s.order("acme").unwrap(), o);
    assert_eq!(s.cursor("acme").unwrap().as_deref(), Some("8"));
}

#[test]
fn empty_order_when_none() {
    let d = dir();
    let s = open(&d.join("chat.db"));
    assert_eq!(
        s.order("acme").unwrap(),
        Order {
            priority: vec![],
            epics: vec![],
            loose: vec![],
        }
    );
    assert_eq!(s.cursor("acme").unwrap(), None);
}

#[test]
fn a_store_that_cannot_open_says_where() {
    let d = dir();
    let missing = d.path().join("no-such-dir").join("chat.db");
    let e = Store::open(&missing).err().unwrap();
    assert!(e.contains("chat.db"), "{e}");
}

#[test]
fn an_order_that_does_not_read_is_an_error() {
    let d = dir();
    open(&d.join("chat.db"));
    let db = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    db.execute(
        "INSERT INTO kv (factory, key, value) VALUES ('acme', 'order', 'not json')",
        [],
    )
    .unwrap();
    let e = open(&d.join("chat.db")).order("acme").err().unwrap();
    assert!(e.contains("acme"), "{e}");
}

#[test]
fn recent_is_the_last_lines_oldest_first() {
    let d = dir();
    let s = open(&d.join("chat.db"));
    for i in 0..5 {
        s.append("acme-web", &line(Kind::Note, &format!("web {i}"), i))
            .unwrap();
        s.append("acme-api", &line(Kind::Note, &format!("api {i}"), i))
            .unwrap();
    }
    let texts: Vec<String> = s
        .recent("acme-web", 3)
        .unwrap()
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert_eq!(texts, ["web 2", "web 3", "web 4"]);
    assert!(s.recent("acme-none", 3).unwrap().is_empty());
}

#[test]
fn store_is_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<Store>();
}

#[test]
fn waits_for_admin_after_a_question_until_a_reply() {
    let d = dir();
    let s = open(&d.join("chat.db"));
    assert!(!s.waits_for_admin("acme").unwrap());
    s.append("acme", &line(Kind::Admin, "hello", 1)).unwrap();
    s.append("acme", &line(Kind::Question, "Can you approve #7?", 2))
        .unwrap();
    // Notes and other lines after the question do not answer it.
    s.append("acme", &line(Kind::Note, "Viewer 1 has control", 3))
        .unwrap();
    s.append("acme", &line(Kind::Millwright, "Still waiting.", 4))
        .unwrap();
    assert!(s.waits_for_admin("acme").unwrap());
    // Another factory's reply is not this one's.
    s.append("other", &line(Kind::Admin, "done", 5)).unwrap();
    assert!(s.waits_for_admin("acme").unwrap());
    s.append("acme", &line(Kind::Admin, "done", 6)).unwrap();
    assert!(!s.waits_for_admin("acme").unwrap());
}

#[test]
fn last_seq_is_the_factory_s_own() {
    let d = dir();
    let s = open(&d.join("chat.db"));
    assert_eq!(s.last_seq("acme").unwrap(), 0);
    let a = s.append("acme", &line(Kind::Admin, "one", 1)).unwrap();
    s.append("other", &line(Kind::Admin, "two", 2)).unwrap();
    assert_eq!(s.last_seq("acme").unwrap(), a);
}

#[test]
fn before_last_is_where_the_last_lines_start() {
    let d = dir();
    let s = open(&d.join("chat.db"));
    assert_eq!(s.before_last("acme", 3).unwrap(), 0);
    let seqs: Vec<i64> = (0..5)
        .map(|i| {
            s.append("acme", &line(Kind::Millwright, &format!("line {i}"), i))
                .unwrap()
        })
        .collect();
    s.append("other", &line(Kind::Note, "elsewhere", 9))
        .unwrap();
    assert_eq!(s.before_last("acme", 2).unwrap(), seqs[2]);
    let tail = s
        .since("acme", s.before_last("acme", 2).unwrap(), 10)
        .unwrap();
    assert_eq!(tail.iter().map(|(n, _)| *n).collect::<Vec<_>>(), seqs[3..]);
    // Fewer lines than asked for: all of them.
    assert_eq!(s.before_last("acme", 5).unwrap(), 0);
    assert_eq!(s.before_last("acme", 50).unwrap(), 0);
}

#[test]
fn a_shift_keeps_its_commit_its_end_and_what_it_read() {
    let d = dir();
    let store = Store::open(&d.join("chat.db")).unwrap();
    let first = store
        .open_shift("alpha", 100, Some("abc"), &BTreeMap::new())
        .unwrap();
    let second = store
        .open_shift("alpha", 200, None, &BTreeMap::new())
        .unwrap();
    assert_ne!(first, second);
    store.add_skill_read(first, "millwright/SKILL.md").unwrap();
    store.add_skill_read(first, "millwright/SKILL.md").unwrap();
    store
        .add_skill_read(first, "millwright-shape/SKILL.md")
        .unwrap();
    assert_eq!(
        store.skill_reads(first).unwrap(),
        vec![
            ("millwright-shape/SKILL.md".to_string(), 1),
            ("millwright/SKILL.md".to_string(), 2),
        ],
    );
    assert!(store.skill_reads(second).unwrap().is_empty());
    let end = ShiftEnd {
        why: Why::Context,
        minutes: 40,
        peak: 56000,
        start_size: None,
        first_size: None,
        first_tools: Vec::new(),
    };
    store.close_shift(first, &end, 2500).unwrap();
    let db = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    let row: (i64, String, i64, i64, String) = db
        .query_row(
            "SELECT ended, why, minutes, peak, skills FROM shifts WHERE id = ?1",
            [first],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        (2500, "context".to_string(), 40, 56000, "abc".to_string())
    );
    let open: Option<i64> = db
        .query_row("SELECT ended FROM shifts WHERE id = ?1", [second], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(open, None);
}

#[test]
fn a_shift_keeps_the_commit_of_each_skills_repository() {
    let d = dir();
    let store = Store::open(&d.join("chat.db")).unwrap();
    let repos = BTreeMap::from([
        (
            "acme/skills".to_owned(),
            "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b".to_owned(),
        ),
        (
            "other/more".to_owned(),
            "0123456789abcdef0123456789abcdef01234567".to_owned(),
        ),
    ]);
    let with = store.open_shift("alpha", 100, Some("abc"), &repos).unwrap();
    let without = store
        .open_shift("alpha", 200, Some("abc"), &BTreeMap::new())
        .unwrap();
    assert_eq!(store.shift_skill_repos(with).unwrap(), repos);
    assert!(store.shift_skill_repos(without).unwrap().is_empty());
}

#[test]
fn a_store_from_before_skills_repositories_opens_and_records_them() {
    let d = dir();
    let old = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    old.execute_batch(
        "CREATE TABLE shifts (id INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
             started INTEGER NOT NULL, ended INTEGER, why TEXT, minutes INTEGER, peak INTEGER,
             skills TEXT);
         INSERT INTO shifts (factory, started, skills) VALUES ('alpha', 1, 'abc');",
    )
    .unwrap();
    drop(old);
    let store = Store::open(&d.join("chat.db")).unwrap();
    let repos = BTreeMap::from([(
        "acme/skills".to_owned(),
        "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b".to_owned(),
    )]);
    let id = store.open_shift("alpha", 2, None, &repos).unwrap();
    assert_eq!(store.shift_skill_repos(id).unwrap(), repos);
    assert!(store.shift_skill_repos(1).unwrap().is_empty());
}

#[test]
fn a_store_from_before_shifts_keeps_its_lines() {
    let d = dir();
    let old = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    old.execute_batch(
        "CREATE TABLE lines (seq INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
             line TEXT NOT NULL);
         INSERT INTO lines (factory, line) VALUES ('alpha', 'kept');",
    )
    .unwrap();
    drop(old);
    let store = Store::open(&d.join("chat.db")).unwrap();
    assert!(store.open_shift("alpha", 1, None, &BTreeMap::new()).is_ok());
    let db = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    let kept: i64 = db
        .query_row("SELECT count(*) FROM lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 1);
}

fn row(at: i64, what: &str) -> HistoryRow {
    HistoryRow {
        at,
        before: "Not assigned".into(),
        after: "Assigned to be worked on".into(),
        source: Source::Person("acme-owner".into()),
        what: what.into(),
    }
}

/// A store made from `sql`, a dump of what industry v1.0.0 left on disk,
/// opened as 2.0 opens it.
fn left_by_1_0_0(sql: &str) -> (TestDir, Store) {
    let d = dir();
    rusqlite::Connection::open(d.join("chat.db"))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    let store = open(&d.join("chat.db"));
    (d, store)
}

/// Whose rows: a sign-in whose number is not known.
fn who(login: &str) -> Whose<'_> {
    Whose { login, account: "" }
}

/// The rows of the chat a ticket had before 2.3, presses among them, as they
/// lie in the store: their text and whether plugin skills shaped them.
fn kept(d: &TestDir) -> Vec<(String, bool)> {
    let db = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    let mut rows = db
        .prepare("SELECT text, shaped FROM ticket_chat ORDER BY id")
        .unwrap();
    let rows = rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.map(Result::unwrap).collect()
}

fn said(rows: &[(&str, bool)]) -> Vec<(String, bool)> {
    rows.iter().map(|(t, s)| ((*t).to_owned(), *s)).collect()
}

/// Industry 2.0 updates from 1.0.x: a store v1.0.0 made opens
/// under 2.0 as it is and keeps its lines, chat and tickets.
#[test]
fn a_store_as_1_0_0_made_it_opens_and_keeps_what_it_held() {
    let (d, store) = left_by_1_0_0(include_str!("../fixtures/store-1.0.0-new.sql"));
    assert_eq!(store.recent("alpha", 10).unwrap()[0].text, "kept");
    assert_eq!(
        kept(&d),
        said(&[("why is it stuck?", false), ("It waits on a review.", true)])
    );
    let (state, history) = store.ticket("alpha", 2).unwrap().unwrap();
    assert_eq!((state, history), (Ticket::Queued, vec![row(10, "set")]));
    store
        .chat_add("alpha", 7, who("ann"), 12, ChatKind::Press, "ann held this")
        .unwrap();
    assert_eq!(kept(&d).len(), 3);
    // The rows of the chat a ticket had before 2.3 are kept and drawn for
    // nobody, the person they are of among them.
    let drawn = thread(&store.presses("alpha", 7).unwrap(), &[], who("ann"));
    let texts: Vec<&str> = drawn.iter().filter_map(|r| r["text"].as_str()).collect();
    assert_eq!(texts, ["ann held this"], "{drawn:?}");
}

/// And one whose chat table is from before answers said what shaped them,
/// which v1.0.0 added the column to when it opened it: the answer from
/// before reads as one nothing shaped, and is kept beside a new press.
#[test]
fn a_store_1_0_0_brought_up_to_date_opens_and_keeps_its_chat() {
    let (d, store) = left_by_1_0_0(include_str!("../fixtures/store-1.0.0-grown.sql"));
    store
        .chat_add("alpha", 7, who("ann"), 12, ChatKind::Press, "New.")
        .unwrap();
    assert_eq!(
        kept(&d),
        said(&[("An answer from before.", false), ("New.", false)])
    );
    assert!(store.open_shift("alpha", 1, None, &BTreeMap::new()).is_ok());
}

#[test]
fn an_older_store_opens_and_gains_the_tables() {
    let d = dir();
    let old = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    old.execute_batch(
        "CREATE TABLE lines (seq INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
             line TEXT NOT NULL);
         CREATE TABLE kv (factory TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL,
             PRIMARY KEY (factory, key));
         INSERT INTO lines (factory, line) VALUES ('alpha', 'kept');",
    )
    .unwrap();
    drop(old);
    let store = Store::open(&d.join("chat.db")).unwrap();
    assert_eq!(store.ticket("alpha", 2).unwrap(), None);
    store
        .set_ticket("alpha", 2, &Ticket::Queued, Some(10), &[row(10, "set")], 11)
        .unwrap();
    let (state, history) = store.ticket("alpha", 2).unwrap().unwrap();
    assert_eq!(state, Ticket::Queued);
    assert_eq!(history, vec![row(10, "set")]);
    let db = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    let kept: i64 = db
        .query_row("SELECT count(*) FROM lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 1);
}

#[test]
fn a_ticket_keeps_its_hold_only_while_held_and_each_row_once() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    let hold = Hold {
        by: "acme-owner".into(),
        reason: "waits for the design review".into(),
        waited_on: vec![3, 4],
    };
    store
        .set_ticket(
            "alpha",
            7,
            &Ticket::Held(hold.clone()),
            Some(5),
            &[row(5, "held")],
            6,
        )
        .unwrap();
    assert_eq!(store.hold("alpha", 7).unwrap(), Some(hold.clone()));
    assert_eq!(store.hold("beta", 7).unwrap(), None);

    // The same row again, and a new one: the first is kept once.
    store
        .set_ticket(
            "alpha",
            7,
            &Ticket::Queued,
            Some(8),
            &[row(5, "held"), row(8, "released")],
            9,
        )
        .unwrap();
    assert_eq!(store.hold("alpha", 7).unwrap(), None);
    let (state, history) = store.ticket("alpha", 7).unwrap().unwrap();
    assert_eq!(state, Ticket::Queued);
    assert_eq!(history, vec![row(5, "held"), row(8, "released")]);
    let kept = store.tickets("alpha").unwrap();
    assert_eq!(kept.get(&7), Some(&(Ticket::Queued, Some(8))));
    assert!(store.tickets("beta").unwrap().is_empty());
}

/// The hold a sync read is kept beside the state, which neither ends it nor
/// brings one back. A store of an older workshop has the state alone, and an
/// older one reads this store as it did its own.
#[test]
fn a_read_hold_is_kept_beside_the_state() {
    let d = dir();
    let path = d.join("chat.db");
    let hold = |reason: &str| Hold {
        by: "acme-owner".into(),
        reason: reason.into(),
        waited_on: vec![3],
    };
    let store = open(&path);
    let set = |s: &Store, t: Ticket| s.set_ticket("alpha", 7, &t, Some(5), &[], 6).unwrap();
    set(&store, Ticket::Held(hold("old")));
    drop(store);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("DROP TABLE read_holds").unwrap();
    let store = open(&path);
    let holds = |s: &Store| s.holds("alpha").unwrap().remove(&7);
    assert_eq!(holds(&store), Some((Some((hold("old"), 5)), None)));

    let new = (hold("new"), 8);
    store.keep_hold("alpha", 7, Some(&new), 9).unwrap();
    for state in [Ticket::Running, Ticket::Done, Ticket::Held(hold("old"))] {
        set(&store, state);
        assert_eq!(holds(&store), Some((Some(new.clone()), Some(9))));
    }
    assert!(store.holds("beta").unwrap().is_empty());
    store.keep_hold("alpha", 7, None, 10).unwrap();
    assert_eq!(holds(&store), Some((None, Some(10))));

    // What an older workshop reads of a hold follows the state alone.
    store.keep_hold("alpha", 7, Some(&new), 11).unwrap();
    set(&store, Ticket::Done);
    assert_eq!(store.hold("alpha", 7).unwrap(), None);
}

#[test]
fn guard_holds_are_counted_by_factory_and_day_and_survive_a_reopen() {
    let d = dir();
    let path = d.path().join("chat.db");
    let s = open(&path);
    assert_eq!(s.guard_holds("tehas", "2026-11-04").unwrap(), 0);
    s.add_guard_hold("tehas", "2026-11-04").unwrap();
    s.add_guard_hold("tehas", "2026-11-04").unwrap();
    s.add_guard_hold("tehas", "2026-11-05").unwrap();
    s.add_guard_hold("lab", "2026-11-04").unwrap();
    drop(s);
    let s = open(&path);
    assert_eq!(s.guard_holds("tehas", "2026-11-04").unwrap(), 2);
    assert_eq!(s.guard_holds("tehas", "2026-11-05").unwrap(), 1);
    assert_eq!(s.guard_holds("lab", "2026-11-04").unwrap(), 1);
}

/// A filed draft's row, as `Store` and as the store kept it before the rows
/// were typed: the JSON text is the same, so a kept row still reads.
#[test]
fn a_filed_draft_keeps_its_row_as_before() {
    let d = dir();
    let p = d.path().join("chat.db");
    let s = open(&p);
    assert_eq!(s.filed("acme-web", who("Jules"), "d1").unwrap(), None);
    let pending = Filed::Pending { at: Some(1_700) };
    s.set_filed("acme-web", who("Jules"), "d1", &pending)
        .unwrap();
    assert_eq!(
        s.filed("acme-web", who("jules"), "d1").unwrap(),
        Some(pending)
    );
    let made = |number| Filed::Issue {
        number,
        url: format!("https://github.com/acme/acme-web/issues/{number}"),
    };
    let issue = made(42);
    s.set_filed("acme-web", who("jules"), "d2", &issue).unwrap();
    s.set_filed("acme-web", who("jules"), "d3", &Filed::Pending { at: None })
        .unwrap();
    let kept = |key: &str| -> String {
        rusqlite::Connection::open(&p)
            .unwrap()
            .query_row(
                "SELECT value FROM kv WHERE factory = 'acme-web' AND key = ?1",
                [key],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(
        kept("wizard-draft:login jules:d1"),
        r#"{"pending":true,"at":1700}"#
    );
    assert_eq!(
        kept("wizard-draft:login jules:d2"),
        r#"{"number":42,"url":"https://github.com/acme/acme-web/issues/42"}"#
    );
    assert_eq!(kept("wizard-draft:login jules:d3"), r#"{"pending":true}"#);
    assert_eq!(
        s.filed("acme-web", who("jules"), "d2").unwrap(),
        Some(issue)
    );
    // The numbers of every person's drafts on the factory, and no pending
    // press, other factory's row or other key.
    s.set_filed("acme-web", who("Amy"), "d2", &made(43))
        .unwrap();
    s.set_filed("lab", who("jules"), "d2", &made(44)).unwrap();
    let other = r#"{"number":45,"url":"https://code.example/45"}"#;
    s.set_cursor("acme-web", other).unwrap();
    assert_eq!(s.filed_numbers("acme-web").unwrap(), [42, 43].into());
    assert_eq!(s.filed_numbers("none").unwrap(), [].into());
    // A press that waits is dropped, and an issue that was filed stays.
    s.forget_filed("acme-web", who("jules"), "d1").unwrap();
    s.forget_filed("acme-web", who("jules"), "d2").unwrap();
    assert_eq!(s.filed("acme-web", who("jules"), "d1").unwrap(), None);
    assert_eq!(s.filed_numbers("acme-web").unwrap(), [42, 43].into());
}

/// A kept row of neither shape reads as a press that recorded no issue,
/// with its time when it has one, as the workshop read rows before they were
/// typed: a retry then looks on GitHub, or files again once the press is old.
#[test]
fn a_filed_row_of_neither_shape_is_a_lost_press() {
    let d = dir();
    let p = d.path().join("chat.db");
    let s = open(&p);
    let db = rusqlite::Connection::open(&p).unwrap();
    for (draft, row, at) in [
        ("d1", "{}", None),
        ("d2", r#"{"pending":false,"at":1700}"#, Some(1700)),
        ("d3", r#"{"at":"soon"}"#, None),
        ("d4", r#"{"number":"7","url":"u"}"#, None),
        ("d6", "[]", None),
        ("d7", "\"pending\"", None),
    ] {
        db.execute(
            "INSERT INTO kv (factory, key, value) VALUES ('acme-web', ?1, ?2)",
            [format!("wizard-draft:jules:{draft}"), row.to_owned()],
        )
        .unwrap();
        assert_eq!(
            s.filed("acme-web", who("jules"), draft).unwrap(),
            Some(Filed::Pending { at }),
            "{row}"
        );
    }
}

#[test]
fn changes_are_kept_oldest_first_as_before() {
    let d = dir();
    let p = d.path().join("chat.db");
    let s = open(&p);
    assert!(s.changes("acme-web", 7).unwrap().is_empty());
    s.note_change("acme-web", 7, "jules", 100).unwrap();
    s.note_change("acme-web", 7, "mona", 200).unwrap();
    assert_eq!(
        s.changes("acme-web", 7).unwrap(),
        vec![
            ChangeRow {
                login: "jules".into(),
                at: 100
            },
            ChangeRow {
                login: "mona".into(),
                at: 200
            },
        ]
    );
    let kept: String = rusqlite::Connection::open(&p)
        .unwrap()
        .query_row(
            "SELECT value FROM kv WHERE factory = 'acme-web' AND key = 'wizard-change:7'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        kept,
        r#"[{"login":"jules","at":100},{"login":"mona","at":200}]"#
    );
    assert!(s.changes("acme-web", 8).unwrap().is_empty());
}

/// The store in the words of the rules the session tests' in-memory keeper
/// copies from it (`testing::keeps_as_the_store_does`).
struct Rules(Store);

impl testing::Keeper for Rules {
    type Waits = Waits;
    fn append(&self, factory: &str, text: &str) -> i64 {
        Keep::append(&self.0, factory, &line(Kind::Millwright, text, 1)).unwrap()
    }
    fn recent(&self, factory: &str, limit: u32) -> Vec<String> {
        let lines = Keep::recent(&self.0, factory, limit).unwrap();
        lines.into_iter().map(|l| l.text).collect()
    }
    fn set_answer(&self, factory: &str, id: i64, answer: &str) {
        Keep::set_answer(&self.0, factory, id, answer).unwrap();
    }
    fn ask(&self, factory: &str, text: &str, at: i64) -> i64 {
        let l = Line {
            from: Some("one".to_owned()),
            at,
            ..line(Kind::Sender, text, at)
        };
        Keep::append(&self.0, factory, &l).unwrap()
    }
    fn leave(&self, factory: &str, at: i64, say: Option<&str>) -> Vec<(i64, String, i64)> {
        let seen = std::cell::RefCell::new(Vec::new());
        let note = |left: &[Left]| {
            let words = left.iter().map(|l| (l.id, l.sender.clone(), l.at));
            seen.borrow_mut().extend(words);
            say.map(|text| line(Kind::Note, text, at))
        };
        Keep::leave_unanswered(&self.0, factory, at, &note).unwrap();
        seen.into_inner()
    }
    fn left(&self, factory: &str, limit: u32) -> Vec<(String, i64)> {
        let left = Keep::unanswered(&self.0, factory, limit).unwrap();
        left.into_iter().map(|(l, at)| (l.text, at)).collect()
    }
    fn answer(&self, factory: &str, id: i64) -> Option<String> {
        self.0.answer(factory, id).unwrap()
    }
    fn waits(&self, factory: &str) -> Waits {
        Keep::waits(&self.0, factory).unwrap()
    }
    fn set_waits(&self, factory: &str, w: &Waits) {
        Keep::set_waits(&self.0, factory, w).unwrap();
    }
}

/// The store keeps by the rules the session's in-memory keeper copies.
#[test]
fn the_store_keeps_by_the_keep_rules() {
    let d = dir();
    let mut some = Waits::default();
    some.record(waits_of(
        include_str!("../../../workshop-sessions/tests/fixtures/waits-report.md"),
        1000,
    ));
    testing::keeps_as_the_store_does(&Rules(open(&d.join("chat.db"))), some);
}

/// A press carries the number of the sign-in's account, and it is another's
/// to a sign-in with another number, whatever login both had. A row without
/// a number is its login's, spelled in any case. Presses are everyone's to
/// read.
#[test]
fn a_press_is_the_account_s_that_made_it() {
    let d = dir();
    let store = open(&d.path().join("chat.db"));
    let of = |login, account| Whose { login, account };
    for (who, text) in [
        (of("JuleS", ""), "No number."),
        (of("jules", "11"), "The first's."),
        (of("jules", "22"), "The second's."),
        (of("jule", ""), "Someone else's."),
    ] {
        store
            .chat_add("alpha", 7, who, 10, ChatKind::Press, text)
            .unwrap();
    }
    let presses = store.presses("alpha", 7).unwrap();
    assert_eq!(presses.len(), 4);
    let theirs = |who| {
        let drawn = thread(&presses, &[], who);
        assert_eq!(drawn.len(), 4, "{drawn:?}");
        let own = drawn.iter().filter(|r| r["kind"] == "press");
        own.map(|r| r["text"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(theirs(of("jules", "11")), ["No number.", "The first's."]);
    assert_eq!(theirs(of("jules", "22")), ["No number.", "The second's."]);
    assert_eq!(theirs(of("jules", "")), ["No number."]);
    assert_eq!(theirs(of("jule", "11")), ["Someone else's."]);
}

/// The table of a chat's rows as it was made without a number.
const NO_NUMBER: &str = "CREATE TABLE IF NOT EXISTS ticket_chat (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    login TEXT NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    logged TEXT,
    shaped INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS ticket_chat_of ON ticket_chat (factory, issue, login, id);";

/// A store whose rows have no number opens, shows its presses as their
/// login's and gains the column. The statements that made it still work on
/// it then, as they name their columns, and what they write has no number.
#[test]
fn a_store_made_without_the_number_gains_it_and_still_serves_its_maker() {
    let d = dir();
    let path = d.join("chat.db");
    let ann = |account| Whose {
        login: "ann",
        account,
    };
    let theirs = |text: &str| {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(NO_NUMBER).unwrap();
        let sql = "INSERT INTO ticket_chat (factory, issue, login, at, kind, text)
             VALUES ('alpha', 7, 'ann', 10, 'press', ?1)";
        db.execute(sql, [text]).unwrap();
        let mut rows = db
            .prepare(
                "SELECT id, login, at, kind, text, logged, shaped FROM ticket_chat
                 WHERE factory = ?1 AND issue = ?2 AND kind = 'press'
                 ORDER BY id DESC LIMIT ?3",
            )
            .unwrap();
        let rows = rows.query_map(("alpha", 7, 500), |r| r.get::<_, String>(4));
        rows.unwrap().map(Result::unwrap).count()
    };
    let own = |account| {
        let rows = open(&path).presses("alpha", 7).unwrap();
        let own = rows.into_iter().filter(|r| ann(account).made(r));
        own.map(|r| r.text).collect::<Vec<_>>()
    };
    assert_eq!(theirs("Old."), 1);
    assert_eq!(own("5"), ["Old."]);
    open(&path)
        .chat_add("alpha", 7, ann("5"), 12, ChatKind::Press, "With it.")
        .unwrap();
    assert_eq!(theirs("By the maker."), 3);
    assert_eq!(own("5"), ["Old.", "With it.", "By the maker."]);
    assert_eq!(own("6"), ["Old.", "By the maker."]);
}

/// A cut is the end of one press: the take has one winner, and a take of
/// a cut kept by another press, or of one already gone, takes nothing.
#[test]
fn a_cut_press_is_taken_by_one_finisher_only() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    let action = queue::ticket::Action::Log {
        text: "One word.".to_owned(),
    };
    let step = tehas_ports::Step {
        note: Some("One word.".to_owned()),
        ..tehas_ports::Step::default()
    };
    let first = workshop_sync::ticket_chat::Cut::of(&action, &step, &[], None, 1_000_000);
    store
        .set_cut("alpha", 7, who("ann"), &first, 1_000_100)
        .unwrap();
    // The press that takes it finishes it; the next finds nothing to take.
    assert!(store.take_cut("alpha", 7, who("ann"), 1_000_000).unwrap());
    assert!(!store.take_cut("alpha", 7, who("ann"), 1_000_000).unwrap());
    assert!(store.cut("alpha", 7, who("ann")).unwrap().is_none());
    // A cut of a later press is that press's alone: a take of another
    // press's beginning leaves it, and its own take takes it.
    let second = workshop_sync::ticket_chat::Cut::of(&action, &step, &[], None, 1_000_100);
    store
        .set_cut("alpha", 7, who("ann"), &second, 1_000_100)
        .unwrap();
    assert!(!store.take_cut("alpha", 7, who("ann"), 1_000_000).unwrap());
    assert_eq!(
        store.cut("alpha", 7, who("ann")).unwrap().as_ref(),
        Some(&second)
    );
    assert!(store.take_cut("alpha", 7, who("ann"), 1_000_100).unwrap());
    assert!(store.cut("alpha", 7, who("ann")).unwrap().is_none());
    // Another person's press is not this person's to take.
    store
        .set_cut("alpha", 7, who("bob"), &second, 1_000_100)
        .unwrap();
    assert!(!store.take_cut("alpha", 7, who("ann"), 1_000_100).unwrap());
    assert!(store.cut("alpha", 7, who("bob")).unwrap().is_some());
}

/// One Obeya comment key: claimed once, held while its press is on its
/// way, posted with its url, and claimed afresh once dropped.
#[test]
fn a_comment_key_is_claimed_once_and_recorded() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    let t = 1_000_000;
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Claimed
    );
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Pending
    );
    let url = "https://example.com/acme/acme-web/issues/7#issuecomment-1";
    store.record("alpha", 7, who("ann"), "chat-9", url).unwrap();
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Posted(url.into())
    );
}

/// A Pending holds a press back only within the pending window: inside it
/// the repeat is held, past it the key claims afresh and presses again.
#[test]
fn a_comment_key_pending_ages_out_past_the_pending_window() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    let t = 1_000_000;
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Claimed
    );
    assert_eq!(
        store
            .claim(
                "alpha",
                7,
                who("ann"),
                "chat-9",
                t + PENDING_STALE - 1,
                false
            )
            .unwrap(),
        CommentKey::Pending
    );
    // Looking at the key says the same of its age, and takes nothing.
    for (at, seen) in [
        (t + PENDING_STALE - 1, CommentKey::Pending),
        (t + PENDING_STALE, CommentKey::Claimed),
        (t + PENDING_STALE, CommentKey::Claimed),
    ] {
        let peek = store.claim("alpha", 7, who("ann"), "chat-9", at, true);
        assert_eq!(peek.unwrap(), seen, "{at}");
    }
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", t + PENDING_STALE, false)
            .unwrap(),
        CommentKey::Claimed
    );
    // The reclaimed key presses and records as its own fresh claim.
    store
        .record("alpha", 7, who("ann"), "chat-9", "https://example.com/a#2")
        .unwrap();
    assert_eq!(
        store
            .claim(
                "alpha",
                7,
                who("ann"),
                "chat-9",
                t + PENDING_STALE + 1,
                false
            )
            .unwrap(),
        CommentKey::Posted("https://example.com/a#2".into())
    );
}

/// The key is one entry per person, ticket and factory: the same key of
/// another person, on another ticket or on another factory is its own,
/// each claimed on its own.
#[test]
fn a_comment_key_is_scoped_by_person_ticket_and_factory() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    let t = 1_000_000;
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Claimed
    );
    for (factory, issue, login) in [("beta", 7, "ann"), ("alpha", 8, "ann"), ("alpha", 7, "bob")] {
        assert_eq!(
            store
                .claim(factory, issue, who(login), "chat-9", t, false)
                .unwrap(),
            CommentKey::Claimed,
            "{factory} #{issue} {login}"
        );
    }
    // Each stays its own entry: a record reaches only its own row.
    store
        .record("alpha", 7, who("ann"), "chat-9", "https://example.com/a#1")
        .unwrap();
    assert_eq!(
        store
            .claim("beta", 7, who("ann"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Pending
    );
    assert_eq!(
        store
            .claim("alpha", 7, who("bob"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Pending
    );
}

/// The meeting the racing test's racers come to. A barrier cannot be
/// broken: a racer that fails never comes back to it, and the others wait
/// there for ever. Here the meeting breaks on the first failure: every
/// waiter leaves, the main thread makes no fresh claim once it has seen
/// the break and turns loose no further step, and the racers claim
/// nothing beyond the few steps already turned loose. The race ends at
/// once with that failure named.
struct Meeting {
    state: std::sync::Mutex<MeetingState>,
    turned: std::sync::Condvar,
}

#[derive(Default)]
struct MeetingState {
    /// Racers that came to the current step and wait to be turned loose.
    arrived: u64,
    /// Steps turned loose: the racer of step s claims once this is s + 1.
    released: u64,
    /// A racer or the main thread failed; waiters are leaving.
    broken: bool,
    /// The steps turned loose when the meeting first broke: a step
    /// claimed after the break must sit below this mark, or it was
    /// turned loose after the break.
    released_at_break: Option<u64>,
    /// The moment the meeting first broke: a law times the race's end from it.
    broken_at: Option<std::time::Instant>,
    /// The first failure handed to a broken meeting, kept for the naming.
    first_failure: Option<String>,
}

impl Meeting {
    fn new() -> Meeting {
        Meeting {
            state: std::sync::Mutex::new(MeetingState::default()),
            turned: std::sync::Condvar::new(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, MeetingState> {
        // The lock is held only across counter work and condvar waits,
        // so a panic elsewhere leaves the meeting usable.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A racer comes to the meeting for `step` and waits for its turn.
    /// False when the meeting broke before the step was turned loose:
    /// a step already turned loose stays turned loose, broken or not.
    fn wait_for_turn(&self, step: u64) -> bool {
        let mut st = self.state();
        st.arrived += 1;
        self.turned.notify_all();
        while !st.broken && st.released < step + 1 {
            st = self.turned.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.released > step
    }

    /// Waits for the meeting to break: the racer that never comes to
    /// its step leaves on the break, so the joining can end.
    fn wait_until_broken(&self) {
        let mut st = self.state();
        while !st.broken {
            st = self.turned.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The main thread waits until every racer has come, then turns the
    /// step loose. A broken meeting turns loose no further step: its
    /// racers left already, or will as they come; the wake below lets the
    /// ones still waiting leave at once. The waiting is bounded: racers
    /// that do not all arrive in time break the meeting with a named
    /// failure, so a stalled racer cannot hold the test.
    fn turn_around(&self, step: u64) {
        let mut st = self.state();
        while !st.broken && st.arrived < RACERS {
            let (next, waited) = self
                .turned
                .wait_timeout(st, RACER_WAIT)
                .unwrap_or_else(|e| e.into_inner());
            st = next;
            if waited.timed_out() {
                break;
            }
        }
        if st.broken {
            self.turned.notify_all();
            return;
        }
        if st.arrived < RACERS {
            // break_it takes the lock this guard holds.
            drop(st);
            self.break_it(Some(format!("racer arrivals timed out at step {step}")));
            return;
        }
        st.arrived = 0;
        st.released = step + 1;
        self.turned.notify_all();
    }

    /// Ends the meeting at once: every waiter leaves, the main thread
    /// stops claiming once it has seen the break, and no further step is
    /// turned loose. `failure` names what broke it: the meeting keeps the
    /// first one handed here, so the race names the failure that came
    /// first in time, whatever order the racers are joined in. The meeting
    /// also marks how many steps it had turned loose at that first break,
    /// for the laws to judge the claims made after it, and when it came,
    /// for the law that times the end of the race from the break.
    fn break_it(&self, failure: Option<String>) {
        let mut st = self.state();
        if !st.broken {
            st.released_at_break = Some(st.released);
            st.broken_at = Some(std::time::Instant::now());
        }
        st.broken = true;
        if st.first_failure.is_none() {
            st.first_failure = failure;
        }
        self.turned.notify_all();
    }

    /// The first failure the meeting was broken by, if any.
    fn first_failure(&self) -> Option<String> {
        self.state().first_failure.clone()
    }
}

/// Breaks the meeting when the main thread unwinds before the joining:
/// racers already at the meeting would wait there for ever, and
/// thread::scope joins them before it lets the panic out. The racing
/// body stands the guard down once the meeting is broken for good.
struct MainThreadGuard<'a> {
    meeting: &'a Meeting,
    waiting: bool,
}

impl<'a> MainThreadGuard<'a> {
    fn new(meeting: &'a Meeting) -> MainThreadGuard<'a> {
        MainThreadGuard {
            meeting,
            waiting: true,
        }
    }

    /// Stands the guard down: the meeting is broken already, so no
    /// racer can wait for the main thread any more.
    fn stand_down(&mut self) {
        self.waiting = false;
    }
}

impl Drop for MainThreadGuard<'_> {
    fn drop(&mut self) {
        if self.waiting {
            self.meeting.break_it(Some(
                "the main thread unwound before the race was joined".to_owned(),
            ));
        }
    }
}

const STEPS: u64 = 300;
const RACERS: u64 = 8;

/// How long turn_around waits for every racer to come to a step: a
/// stalled racer must not hold the test for as long as it stalls.
const RACER_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// A racer made to fail: which racer, at which step, and how long it
/// waits once its step is turned loose before failing instead of
/// claiming. The waiting lets one law bring two failures in a named
/// order, the earlier one first in time.
struct MadeToFail {
    racer: u64,
    step: u64,
    wait: std::time::Duration,
}

/// What the racers did after the meeting broke: the steps they claimed
/// on a broken meeting, the mark of steps the meeting had turned loose at
/// its first break, the count of steps it had turned loose when the
/// race ended, the fresh claims the main thread completed after the
/// break, and the moment of the break. A claimed step at or above the
/// mark, or a final count above it, was turned loose after the break,
/// which a broken meeting must never do.
struct LateClaims {
    steps: std::sync::Mutex<Vec<u64>>,
    /// u64::MAX until the race ends broken: the laws read it only then.
    released_at_break: AtomicU64,
    /// The steps turned loose when the race ended. The release inside
    /// turn_around is refused on a broken meeting, so its guard holds
    /// this to the mark. u64::MAX until the race ends broken, like the
    /// mark.
    released_at_end: AtomicU64,
    /// Fresh claims the main thread completed after the meeting broke:
    /// at most the one of the step already in hand when the break landed.
    main_after_break: AtomicU64,
    /// The moment of the first break: Some once the race ended broken,
    /// like the mark above, for the law that times the race from it.
    broken_at: std::sync::Mutex<Option<std::time::Instant>>,
}

impl LateClaims {
    fn new() -> LateClaims {
        LateClaims {
            steps: std::sync::Mutex::new(Vec::new()),
            released_at_break: AtomicU64::new(u64::MAX),
            released_at_end: AtomicU64::new(u64::MAX),
            main_after_break: AtomicU64::new(0),
            broken_at: std::sync::Mutex::new(None),
        }
    }
}

/// The racing body, shared by the test and by its laws. The main thread
/// makes each step's fresh claim and the racers press its aged key
/// together, as the workshop's threads do: each racer goes through its
/// own handle to the store, so separate connections leave one claim's
/// commit window really open under the others' reads. `fail` names the
/// racers made to return an error instead of claiming at a chosen step,
/// so the laws can show that a failing racer ends the race. Once the
/// main thread has seen the break it claims and releases no more and the
/// racers claim nothing beyond the steps already in the water: the race
/// ends at once. Err names the failure the meeting saw first, whatever
/// order the racers are joined in; a racer that panics ends it likewise.
/// When exactly one failure is injected, the injected racer's own error
/// is the one named, whatever else failed: a law asserts its own error,
/// so an unrelated real failure must not steal its naming. `absent`
/// names a racer that never comes to the meeting: it wakes on the break
/// and returns; RACERS means every racer comes. `late` collects the
/// claims made after the meeting broke, the marks of steps loose at the
/// break and at the end, the main thread's late fresh claims, and the
/// moment of the break, for the laws to judge.
fn racing_reclaims(
    path: &Path,
    fail: &[MadeToFail],
    absent: u64,
    late: &LateClaims,
) -> Result<Vec<Vec<CommentKey>>, String> {
    let store = open(path);
    let t = 1_000_000;
    let meeting = Meeting::new();
    std::thread::scope(|calls| {
        // A panic on the main thread, before or while the racers are
        // spawned, leaves none of them waiting for ever.
        let mut guard = MainThreadGuard::new(&meeting);
        let racers: Vec<_> = (0..RACERS)
            .map(|racer| {
                let handle = open(path);
                let meeting = &meeting;
                calls.spawn(move || {
                    let raced = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let mut claims = Vec::new();
                        for step in 0..STEPS {
                            if racer == absent {
                                // The racer that never comes: it wakes on the break and returns.
                                meeting.wait_until_broken();
                                return Ok(claims);
                            }
                            if !meeting.wait_for_turn(step) {
                                return Ok(claims);
                            }
                            if let Some(made) = fail
                                .iter()
                                .find(|made| made.racer == racer && made.step == step)
                            {
                                std::thread::sleep(made.wait);
                                let what = format!("racer {racer} was made to fail at step {step}");
                                meeting.break_it(Some(what.clone()));
                                return Err(what);
                            }
                            match handle.claim(
                                "alpha",
                                7,
                                who("ann"),
                                &format!("chat-{step}"),
                                t + PENDING_STALE,
                                false,
                            ) {
                                Ok(claim) => {
                                    if meeting.state().broken {
                                        late.steps
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .push(step);
                                    }
                                    claims.push(claim);
                                }
                                Err(e) => {
                                    let what = format!("racer {racer} at step {step}: {e}");
                                    meeting.break_it(Some(what.clone()));
                                    return Err(what);
                                }
                            }
                        }
                        Ok(claims)
                    }));
                    match raced {
                        Ok(result) => result,
                        Err(p) => {
                            let what = p
                                .downcast_ref::<String>()
                                .cloned()
                                .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                                .unwrap_or_else(|| "unknown".to_owned());
                            let what = format!("racer {racer} panicked: {what}");
                            meeting.break_it(Some(what.clone()));
                            Err(what)
                        }
                    }
                })
            })
            .collect();
        for step in 0..STEPS {
            // Once the main thread has seen the break the race is over:
            // no fresh claim, no further step turned loose.
            if meeting.state().broken {
                break;
            }
            // Each step's key is new: its fresh claim must be Claimed.
            // Any other answer is a failure of the seam, named as one.
            match store.claim("alpha", 7, who("ann"), &format!("chat-{step}"), t, false) {
                Ok(CommentKey::Claimed) => {
                    // The break may have landed mid-claim: the check's law reads it.
                    if meeting.state().broken {
                        late.main_after_break.fetch_add(1, Ordering::SeqCst);
                    }
                }
                Ok(other) => {
                    meeting.break_it(Some(format!(
                        "the fresh claim of step {step} answered {other:?}, not Claimed"
                    )));
                    break;
                }
                Err(e) => {
                    meeting.break_it(Some(format!("the fresh claim of step {step}: {e}")));
                    break;
                }
            }
            meeting.turn_around(step);
        }
        // The loop ran to its end or stopped at a break: either way the
        // meeting breaks here, every waiter leaves, and joining waits
        // only for the claims already in the water.
        meeting.break_it(None);
        guard.stand_down();
        // The meeting marked the steps it had turned loose at its first
        // break: the laws read that mark to judge the claims made after.
        // One lock for both reads: the guard of an `if let` lives through
        // its block, so a second lock taken inside it waits for ever.
        let st = meeting.state();
        if let Some(mark) = st.released_at_break {
            late.released_at_break.store(mark, Ordering::SeqCst);
            late.released_at_end.store(st.released, Ordering::SeqCst);
            *late.broken_at.lock().unwrap_or_else(|e| e.into_inner()) = st.broken_at;
        }
        drop(st);
        let results: Vec<Result<Vec<CommentKey>, String>> = racers
            .into_iter()
            .map(|racer| {
                racer
                    .join()
                    .unwrap_or_else(|_| Err("a racer thread ended in a panic".to_owned()))
            })
            .collect();
        // The first failure the meeting kept is the one to name, not the
        // failure of the lowest-numbered racer. When a law injects a
        // single failure, name that racer's own: an unrelated real
        // failure must not steal the naming from the racer made to fail.
        if fail.len() == 1
            && let Err(e) = &results[fail[0].racer as usize]
        {
            return Err(e.clone());
        }
        if let Some(e) = meeting.first_failure() {
            return Err(e);
        }
        let mut won = Vec::new();
        for result in results {
            match result {
                Ok(claims) => won.push(claims),
                Err(e) => return Err(e),
            }
        }
        Ok(won)
    })
}

/// Claims of one aged key, released at the same moment from waiting
/// threads, read the row as aged and without a url together: only one
/// may take the press over, the rest are held like any repeat inside
/// the window. Steps repeat so a lost interleaving cannot hide the bug.
#[test]
fn two_racing_reclaims_of_one_aged_key_carry_one_press() {
    let d = dir();
    let late = LateClaims::new();
    let won = racing_reclaims(&d.join("chat.db"), &[], RACERS, &late)
        .expect("every racer claims its aged key without error");
    for step in 0..STEPS {
        let taken = won
            .iter()
            .filter(|claims| claims[step as usize] == CommentKey::Claimed)
            .count();
        assert_eq!(
            taken, 1,
            "step {step}: {} of {RACERS} claims of one aged key took the press",
            taken
        );
    }
}

/// The law of the meeting: a racer made to fail on purpose ends the race
/// at once, with its own error. The main thread makes no fresh claim once
/// it has seen the break and turns loose no step further, and the other
/// racers claim no step beyond those already in the water: only a few
/// claims follow the break, where a meeting that went on claiming made
/// hundreds of them, and the race ends in a time a full run of the 300
/// steps does not reach on a loaded host. The meeting marks the steps it
/// had turned loose at the break: the law asserts every claim made after
/// it is of a step below that mark, not only that there are few, for a
/// step at or above the mark was turned loose after the break. The law
/// also asserts that the count of steps the meeting had turned loose
/// when the race ended equals that mark: a step turned loose past it can
/// slip past the claim check when no racer wins its claim. With a meeting
/// that cannot be broken this law never ends: the failing racer never
/// comes back, and the rest wait at the meeting for ever.
#[test]
fn a_racer_that_fails_ends_the_race_with_its_error() {
    let d = dir();
    let late = LateClaims::new();
    let outcome = racing_reclaims(
        &d.join("chat.db"),
        &[MadeToFail {
            racer: 3,
            step: 1,
            wait: std::time::Duration::ZERO,
        }],
        RACERS,
        &late,
    );
    let e = outcome.expect_err("the racer made to fail ends the race with an error");
    assert!(e.contains("made to fail"), "{e}");
    let steps = late.steps.lock().unwrap_or_else(|e| e.into_inner());
    let count = steps.len() as u64;
    assert!(
        count <= 3 * RACERS,
        "the race claimed {count} steps after the break, not the few already in the water"
    );
    let mark = late.released_at_break.load(Ordering::SeqCst);
    for &step in steps.iter() {
        assert!(
            step < mark,
            "step {step} was claimed after the break, which left only {mark} steps turned loose"
        );
    }
    let released_at_end = late.released_at_end.load(Ordering::SeqCst);
    assert_eq!(
        released_at_end, mark,
        "the meeting had turned loose {released_at_end} steps when the race ended, past the mark of {mark} taken at the break"
    );
    // The bound counts from the break, not from before the stores were
    // opened: a stall before the break must not push a prompt race past it.
    let broken_at = *late.broken_at.lock().unwrap_or_else(|e| e.into_inner());
    let since_break = broken_at
        .expect("a race that broke carries the moment of its break")
        .elapsed();
    assert!(
        since_break < std::time::Duration::from_secs(20),
        "the race took {since_break:?} to end after the break, not seconds"
    );
}

/// The break check at the top of each step of the main loop, guarded
/// on its own: after the break the main thread completes at most the
/// fresh claim already in hand. Without the check it claims every
/// remaining step, yet the failing racer's own law stays green: the
/// meeting releases no further step, so only the race's end bound could
/// notice, on a slow host.
#[test]
fn the_main_thread_claims_no_fresh_key_after_the_break() {
    let d = dir();
    let late = LateClaims::new();
    let outcome = racing_reclaims(
        &d.join("chat.db"),
        &[MadeToFail {
            racer: 3,
            step: 1,
            wait: std::time::Duration::ZERO,
        }],
        RACERS,
        &late,
    );
    outcome.expect_err("the racer made to fail ends the race with an error");
    let main_claims = late.main_after_break.load(Ordering::SeqCst);
    assert!(
        main_claims <= 1,
        "the main thread completed {main_claims} fresh claims after the break, not the one already in hand"
    );
}

/// A racer that stalls without returning must not hold the test for as
/// long as it stalls: the bound on waiting for arrivals breaks the
/// meeting with a named failure and the race ends with that name. The
/// absent racer wakes on that break and returns; the law pays the minute.
#[test]
fn a_racer_that_never_arrives_ends_the_race_with_a_named_timeout() {
    let d = dir();
    let late = LateClaims::new();
    let outcome = racing_reclaims(&d.join("chat.db"), &[], 7, &late);
    let e = outcome.expect_err("the absent racer ends the race with a named timeout");
    assert!(e.contains("racer arrivals timed out at step 0"), "{e}");
}

/// The same hold seen with no threads at all: a meeting that has already
/// broken turns loose nothing, not even for a step its racers never came
/// to. The guard inside turn_around is what holds this: a law with
/// threads catches its removal only when the main thread or a racer
/// reaches the late step before the race ends, which most runs do but
/// not all, so this one, needing no racers, must fail on every run once
/// the guard goes.
#[test]
fn a_broken_meeting_turns_loose_nothing_at_all() {
    let meeting = Meeting::new();
    meeting.break_it(Some("a racer was made to fail".to_owned()));
    meeting.turn_around(0);
    assert_eq!(
        meeting.state().released,
        0,
        "turn_around turned step 0 loose on a broken meeting"
    );
    assert!(
        !meeting.wait_for_turn(0),
        "wait_for_turn answered true for a step never turned loose"
    );
}

/// The first failure in time is the one the race names, even when the
/// later failure belongs to the lower-numbered racer: racer 5 fails as
/// soon as its step is turned loose, racer 2 three seconds after, so the
/// race returns racer 5's error. Naming failures by racer order would
/// answer with racer 2 here. The gap is wide on purpose: the two racers
/// wake from one notify_all, and the slower one must still be sleeping
/// when the faster one breaks the meeting, even on a loaded host.
#[test]
fn the_race_names_the_failure_that_came_first_in_time() {
    let d = dir();
    let late = LateClaims::new();
    let outcome = racing_reclaims(
        &d.join("chat.db"),
        &[
            MadeToFail {
                racer: 5,
                step: 1,
                wait: std::time::Duration::ZERO,
            },
            MadeToFail {
                racer: 2,
                step: 1,
                wait: std::time::Duration::from_secs(3),
            },
        ],
        RACERS,
        &late,
    );
    let e = outcome.expect_err("the racers made to fail end the race with an error");
    assert!(e.contains("racer 5 was made to fail"), "{e}");
    assert!(!e.contains("racer 2"), "{e}");
}

/// A key is stored under the folded login, as the cut press is: the same
/// person's spellings share one entry.
#[test]
fn a_comment_key_folds_the_login() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    let t = 1_000_000;
    assert_eq!(
        store
            .claim("alpha", 7, who("JuleS"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Claimed
    );
    assert_eq!(
        store
            .claim("alpha", 7, who("jules"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Pending
    );
    store
        .record(
            "alpha",
            7,
            who("JULES"),
            "chat-9",
            "https://example.com/a#1",
        )
        .unwrap();
    assert_eq!(
        store
            .claim("alpha", 7, who("jules"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Posted("https://example.com/a#1".into())
    );
}

/// And a store from before the comment keys opens and gains the table:
/// the key of a repeat is claimed there as on any other.
#[test]
fn an_older_store_opens_and_gains_the_comment_keys_table() {
    let d = dir();
    let old = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    old.execute_batch(
        "CREATE TABLE lines (seq INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
             line TEXT NOT NULL);
         CREATE TABLE kv (factory TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL,
             PRIMARY KEY (factory, key));
         INSERT INTO lines (factory, line) VALUES ('alpha', 'kept');",
    )
    .unwrap();
    drop(old);
    let store = Store::open(&d.join("chat.db")).unwrap();
    let t = 1_000_000;
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Claimed
    );
    store
        .record("alpha", 7, who("ann"), "chat-9", "https://example.com/a#1")
        .unwrap();
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", t, false)
            .unwrap(),
        CommentKey::Posted("https://example.com/a#1".into())
    );
    let db = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    let kept: i64 = db
        .query_row("SELECT count(*) FROM lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 1);
}

/// And a store whose comment_keys table predates the claim time gains the
/// column: its row with no time reads as aged, so a press may go again.
#[test]
fn a_store_from_before_the_claim_time_gains_the_column() {
    let d = dir();
    let old = rusqlite::Connection::open(d.join("chat.db")).unwrap();
    old.execute_batch(
        "CREATE TABLE comment_keys (factory TEXT NOT NULL, issue INTEGER NOT NULL,
             login TEXT NOT NULL, key TEXT NOT NULL, url TEXT,
             PRIMARY KEY (factory, issue, login, key));
         INSERT INTO comment_keys VALUES ('alpha', 7, 'ann', 'chat-9', NULL);",
    )
    .unwrap();
    drop(old);
    let store = Store::open(&d.join("chat.db")).unwrap();
    assert_eq!(
        store
            .claim("alpha", 7, who("ann"), "chat-9", 1_000_000, false)
            .unwrap(),
        CommentKey::Claimed,
        "the old row reads as aged and the press may go"
    );
}

/// A claim on a loaded machine waits for the write lock instead of
/// failing. A second connection takes the write lock with BEGIN
/// IMMEDIATE and holds it for six seconds, past the few seconds the
/// store waited by, while the main thread's claim of a fresh key waits
/// on the first connection: the claim must answer Claimed once the
/// writer lets go, and it must have waited, so the law also asks that
/// it took over five seconds. The wait is measured from the moment the
/// writer reports it holds the lock, its Instant sent over the channel,
/// so a descheduled main thread cannot make it read under five seconds;
/// a writer that fails before it takes the lock shows its own error. A
/// claim that never comes back is a failure, never a hang: a watchdog
/// ends the whole run sixty seconds after the claim began.
#[test]
fn a_claim_waits_out_a_writer_that_holds_the_database_for_six_seconds() {
    let d = dir();
    let p = d.join("chat.db");
    let s = open(&p);
    let (held_tx, held_rx) = std::sync::mpsc::channel::<Result<std::time::Instant, String>>();
    let p2 = p.clone();
    let writer = std::thread::spawn(move || -> Result<(), String> {
        let taken = rusqlite::Connection::open(&p2)
            .map_err(|e| format!("writer open: {e}"))
            .and_then(|w| {
                w.execute_batch("BEGIN IMMEDIATE")
                    .map_err(|e| format!("writer begin: {e}"))?;
                Ok(w)
            });
        // Report the lock the moment it is held, so the claim starts
        // while the writer still holds it and the law's clock starts
        // here; or report the writer's own error when it failed before
        // taking the lock.
        let w = match taken {
            Ok(w) => {
                let _ = held_tx.send(Ok(std::time::Instant::now()));
                w
            }
            Err(e) => {
                let _ = held_tx.send(Err(e.clone()));
                return Err(e);
            }
        };
        std::thread::sleep(std::time::Duration::from_secs(6));
        w.execute_batch("COMMIT")
            .map_err(|e| format!("writer commit: {e}"))
    });
    let held_at = held_rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the second connection reported its lock")
        .unwrap_or_else(|e| panic!("the writer failed before it held the lock: {e}"));
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        if done_rx
            .recv_timeout(std::time::Duration::from_secs(60))
            .is_err()
        {
            eprintln!("the claim did not return within sixty seconds");
            std::process::abort();
        }
    });
    let got = s.claim("alpha", 7, who("ann"), "chat-held", 1_000_000, false);
    let waited = held_at.elapsed();
    let _ = done_tx.send(());
    watchdog.join().unwrap();
    writer
        .join()
        .unwrap()
        .expect("the writer held the lock and committed");
    match got {
        Ok(CommentKey::Claimed) => {}
        Ok(other) => panic!("the claim of a fresh key answered {other:?}, not Claimed"),
        Err(e) => panic!("the claim failed while a writer held the lock: {e}"),
    }
    assert!(
        waited > std::time::Duration::from_secs(5),
        "the claim answered after {waited:?}: it did not wait for the writer"
    );
}

/// A page read on the very handle answers while a claim waits for the
/// write lock, so a waiting press does not stall the pages with it. A
/// second connection on the store's file takes the write lock with BEGIN
/// IMMEDIATE and holds it about six seconds on its own thread, signalling
/// once it holds it. A thread runs a claim of a fresh key (peek off) on
/// the shared handle; about half a second later, while that claim is
/// still waiting, the main thread peeks the same key (peek on) and reads
/// one page of the chat, both on the SAME handle: each must answer in
/// under three seconds. Once the writer lets go, the waiting claim
/// answers Claimed. Everything is bounded (channel timeouts, a watchdog):
/// the law fails past sixty seconds, it never hangs.
#[test]
fn a_read_answers_while_a_claim_waits() {
    let d = dir();
    let p = d.join("chat.db");
    let s = std::sync::Arc::new(open(&p));
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let p2 = p.clone();
    let writer = std::thread::spawn(move || -> Result<(), String> {
        let w = rusqlite::Connection::open(&p2).map_err(|e| format!("writer open: {e}"))?;
        w.execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| format!("writer begin: {e}"))?;
        held_tx
            .send(())
            .map_err(|_| "the writer lost the main thread".to_owned())?;
        std::thread::sleep(std::time::Duration::from_secs(6));
        w.execute_batch("COMMIT")
            .map_err(|e| format!("writer commit: {e}"))?;
        Ok(())
    });
    held_rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the second connection took the write lock");
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        if done_rx
            .recv_timeout(std::time::Duration::from_secs(60))
            .is_err()
        {
            eprintln!("a read or a claim on the shared handle did not return within sixty seconds");
            std::process::abort();
        }
    });
    // The waiting claim, on the same handle the pages read from, as the
    // workshop's threads press it there.
    let claiming = {
        let s = std::sync::Arc::clone(&s);
        std::thread::spawn(move || s.claim("alpha", 7, who("ann"), "chat-paged", 1_000_000, false))
    };
    // A moment for the claim to reach the lock the writer holds, so the
    // reads below ask their question while it is really waiting.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let started = std::time::Instant::now();
    let peek = s.claim("alpha", 7, who("ann"), "chat-paged", 1_000_000, true);
    let peeked = started.elapsed();
    let started = std::time::Instant::now();
    let seq = s.last_seq("alpha");
    let read = started.elapsed();
    let _ = done_tx.send(());
    watchdog.join().unwrap();
    writer
        .join()
        .unwrap()
        .expect("the writer held the lock and committed");
    let got = claiming
        .join()
        .unwrap_or_else(|_| panic!("the waiting claim thread ended in a panic"));
    peek.expect("the peek answered while a claim waited");
    seq.expect("the page read answered while a claim waited");
    assert!(
        peeked < std::time::Duration::from_secs(3),
        "the peek answered after {peeked:?}, stalled behind the waiting claim"
    );
    assert!(
        read < std::time::Duration::from_secs(3),
        "the page read answered after {read:?}, stalled behind the waiting claim"
    );
    match got {
        Ok(CommentKey::Claimed) => {}
        Ok(other) => panic!("the claim of a fresh key answered {other:?}, not Claimed"),
        Err(e) => panic!("the waiting claim failed: {e}"),
    }
}

/// A message's key is its person's in one factory's chat, holds over a
/// restart, and goes with its age or when many newer ones came.
#[test]
fn a_said_key_is_kept_for_its_time() {
    let d = dir();
    let path = d.join("chat.db");
    let t = 1_000_000;
    let line = Line {
        kind: Kind::Admin,
        text: "hello".into(),
        links: Vec::new(),
        at: t,
        from: Some("ann".into()),
    };
    let store = open(&path);
    let say = |s: &Store, f: &str, login: &str, key: &str, at: i64| {
        s.append_once(f, &line, who(login), key, at)
            .unwrap()
            .is_some()
    };
    assert!(say(&store, "alpha", "ann", "k", t));
    drop(store);
    let store = open(&path);
    assert!(!say(&store, "alpha", "Ann", "k", t + SAID_KEPT - 1));
    assert!(store.was_said("alpha", who("ANN"), "k").unwrap());
    assert!(!store.was_said("beta", who("ann"), "k").unwrap());
    assert!(say(&store, "alpha", "ben", "k", t));
    assert!(say(&store, "beta", "ann", "k", t));
    assert_eq!(store.since("alpha", 0, 10).unwrap().len(), 2);
    // One that came in time takes the old ones with it.
    assert!(say(&store, "alpha", "ann", "new", t + SAID_KEPT));
    assert!(say(&store, "alpha", "ann", "k", t + SAID_KEPT));

    let at = t + SAID_KEPT;
    for n in 0..SAID_KEYS_MAX - 1 {
        assert!(say(&store, "alpha", "ann", &format!("n{n}"), at));
    }
    assert!(!store.was_said("alpha", who("ann"), "new").unwrap());
    assert!(store.was_said("alpha", who("ann"), "k").unwrap());
    assert!(say(&store, "alpha", "ann", "last", at));
    assert!(!store.was_said("alpha", who("ann"), "k").unwrap());
    assert!(store.was_said("alpha", who("ann"), "n0").unwrap());
}

/// A sender's key is its own in one factory's chat, for its time and over a
/// restart, and holds for one text.
#[test]
fn a_sent_key_is_kept_for_its_time() {
    let d = dir();
    let path = d.join("chat.db");
    let t = 1_000_000;
    // The line may differ from the text that was sent.
    let line = line(Kind::Sender, "masked", t);
    let send = |s: &Store, f: &str, who: &str, text: &str, at: i64| {
        s.append_sent(f, &line, (who, "k", text), at, || true)
            .unwrap()
    };
    let store = open(&path);
    let Sent::Taken(first) = send(&store, "alpha", "one", "hello", t) else {
        panic!("the first was not taken");
    };
    drop(store);
    let store = open(&path);
    let late = t + SENT_KEPT - 1;
    let again = send(&store, "alpha", "one", "hello", late);
    assert_eq!(again, Sent::Repeated(first));
    let other = send(&store, "alpha", "one", "hello!", late);
    assert_eq!(other, Sent::OtherText);
    for (factory, sender) in [("alpha", "two"), ("beta", "one")] {
        let sent = send(&store, factory, sender, "hello", late);
        assert!(matches!(sent, Sent::Taken(n) if n > first), "{sent:?}");
    }
    assert_eq!(store.since("alpha", 0, 10).unwrap().len(), 2);
    // A post again does not lengthen the time.
    let new = send(&store, "alpha", "one", "hello!", t + SENT_KEPT);
    assert!(matches!(new, Sent::Taken(n) if n > first), "{new:?}");
}

/// A caller is asked about a new message alone, and one it does not allow
/// leaves nothing.
#[test]
fn a_sent_message_that_is_not_allowed_leaves_nothing() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    let line = line(Kind::Sender, "hello", 1);
    let send = |allowed: bool| {
        let message = ("one", "k", "hello");
        store.append_sent("alpha", &line, message, 1, || allowed)
    };
    assert_eq!(send(false), Ok(Sent::NotAllowed));
    assert!(store.since("alpha", 0, 10).unwrap().is_empty());
    let Ok(Sent::Taken(n)) = send(true) else {
        panic!("the message was not taken");
    };
    assert_eq!(send(false), Ok(Sent::Repeated(n)));
}

/// A release that knows no senders' keys goes on with the same file, and the
/// keys are there when this one is back.
#[test]
fn sent_keys_are_there_after_a_release_that_knows_none() {
    let d = dir();
    let path = d.join("chat.db");
    let a_line = line(Kind::Sender, "hello", 1);
    let send = |s: &Store, key: &str| {
        s.append_sent("alpha", &a_line, ("one", key, "hello"), 1, || true)
            .unwrap()
    };
    // A file of that release has no such table.
    drop(open(&path));
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("DROP TABLE sent_keys").unwrap();
    let store = open(&path);
    let first = send(&store, "k");
    drop(store);
    // It writes its own lines beside the table.
    let json = serde_json::to_string(&line(Kind::Sender, "without", 2)).unwrap();
    db.execute(
        "INSERT INTO lines (factory, line) VALUES ('alpha', ?1)",
        [json],
    )
    .unwrap();
    let store = open(&path);
    let Sent::Taken(n) = first else {
        panic!("the first was not taken: {first:?}");
    };
    assert_eq!(send(&store, "k"), Sent::Repeated(n));
    assert_eq!(send(&store, "new"), Sent::Taken(n + 2));
}

/// Of the same message sent by several at the same moment, each with the file
/// open on its own, one is taken, and the others get its number.
#[test]
fn a_message_sent_by_several_at_once_is_one() {
    let d = dir();
    let path = d.join("chat.db");
    let stores: Vec<Store> = (0..8).map(|_| open(&path)).collect();
    let line = line(Kind::Sender, "hello", 1);
    for round in 0..20 {
        let key = format!("k-{round}");
        let start = std::sync::Barrier::new(stores.len());
        let sent: Vec<Sent> = std::thread::scope(|s| {
            let each = stores.iter().map(|store| {
                s.spawn(|| {
                    start.wait();
                    let message = ("one", key.as_str(), "hello");
                    store.append_sent("alpha", &line, message, 1, || true)
                })
            });
            let each: Vec<_> = each.collect();
            each.into_iter()
                .map(|t| t.join().unwrap().unwrap())
                .collect()
        });
        let n = stores[0].last_seq("alpha").unwrap();
        let taken = sent.iter().filter(|s| **s == Sent::Taken(n)).count();
        let again = sent.iter().filter(|s| **s == Sent::Repeated(n)).count();
        assert_eq!((taken, again), (1, 7), "{sent:?}");
        assert_eq!(n, round + 1);
    }
}

/// A ticket shows its newest 500 presses, oldest first: of one more, the
/// first is the one that is missing.
#[test]
fn of_501_presses_the_first_is_missing() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    for n in 1..=501 {
        let text = format!("press {n}");
        store
            .chat_add("alpha", 7, who("ann"), n, ChatKind::Press, &text)
            .unwrap();
    }
    let shown = store.presses("alpha", 7).unwrap();
    let shown: Vec<i64> = shown.iter().map(|r| r.at).collect();
    assert_eq!(shown, (2..=501).collect::<Vec<i64>>());
}

/// A stored line that does not read keeps no other message from its mark.
#[test]
fn a_line_that_is_no_json_stops_no_mark() {
    let d = dir();
    let store = open(&d.join("chat.db"));
    let ask = |text: &str| testing::Keeper::ask(&Rules(open(&d.join("chat.db"))), "alpha", text, 5);
    let before = ask("before");
    rusqlite::Connection::open(d.join("chat.db"))
        .unwrap()
        .execute(
            "INSERT INTO lines (factory, line) VALUES ('alpha', '{\"kind\":\"sender\"')",
            [],
        )
        .unwrap();
    let after = ask("after");
    store.leave_unanswered("alpha", 9, &|_| None).unwrap();
    let marked = store.not_answered("alpha", before, after).unwrap();
    assert_eq!(
        marked.into_iter().collect::<Vec<_>>(),
        [(before, 9), (after, 9)]
    );
}
