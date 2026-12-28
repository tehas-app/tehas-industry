//! The file itself, and that no program takes a row out of it.

use messages::{Sender, State, Verdict, Why};
use messages_store::{Errand, Error, Fate, Notice, Store};
use rusqlite::Connection;

use crate::support::{
    File, between, comment, filed, go, keyed, landed, make, note, open, placed, press, request,
    sides, try_put, us, writing,
};

#[test]
fn a_later_releases_file_is_refused_and_left() {
    let file = File::new();
    drop(file.open());
    let db = Connection::open(file.path()).unwrap();
    db.pragma_update(None, "user_version", 2).unwrap();
    drop(db);
    let before = std::fs::read(file.path()).unwrap();
    assert!(matches!(Store::open(&file.path()), Err(Error::Newer(2))));
    assert_eq!(std::fs::read(file.path()).unwrap(), before);
}

#[test]
fn another_programs_file_is_refused_and_left() {
    let file = File::new();
    let db = Connection::open(file.path()).unwrap();
    db.execute_batch("CREATE TABLE theirs (a TEXT)").unwrap();
    drop(db);
    let before = std::fs::read(file.path()).unwrap();
    assert!(matches!(Store::open(&file.path()), Err(Error::NotOurs)));
    assert_eq!(std::fs::read(file.path()).unwrap(), before);
}

/// A row in every table, two in most.
fn full(s: &mut Store) {
    let one = filed(s, 1, 5);
    let (_, done) = go(s, &one, &landed(&one, 100));
    let w = writing(s, one.id, &Errand::Came(done.state.clone()));
    make(s, &w, comment(1));
    go(s, &done, &open(&done, 200));
    let two = placed(s, &keyed(request(2), "k"), 11);
    s.press(two, &press("one"), &us()).unwrap();
    s.press(two, &press("two"), &us()).unwrap();
    s.decided(two, &Verdict::AskPerson(Why::AgentsAsk), 9)
        .unwrap();
    let three = filed(s, 3, 6);
    let mut quiet = open(&three, 100);
    quiet.at = 100 + 15 * 24 * 60 * 60;
    go(s, &three, &quiet);
    for n in 0..11 {
        let put = note(&n.to_string());
        try_put(s, &put, &between(&put), 5_000).unwrap();
    }
}

#[test]
fn everything_reads_back_after_a_restart() {
    let file = File::new();
    let mut s = file.open();
    full(&mut s);
    let all = |s: &Store| {
        let two = s.undecided().unwrap().read[0].id;
        format!(
            "{:?} {:?} {:?} {:?} {:?} {:?}",
            s.undecided().unwrap(),
            s.message(two).unwrap(),
            s.pressed(two).unwrap(),
            s.requests().unwrap(),
            s.writes().unwrap(),
            s.notices().unwrap(),
        )
    };
    let before = all(&s);
    drop(s);
    let s = file.open();
    assert_eq!(all(&s), before);
    let notices = s.notices().unwrap().read;
    let draft = Notice::Press(Why::AgentsAsk);
    assert_eq!(notices.iter().filter(|n| n.what == draft).count(), 1);
    assert_eq!(notices.len(), 2);
    let two = &s.undecided().unwrap().read[0];
    assert_eq!(two.put, keyed(request(2), "k"));
    assert_eq!(two.fate, Fate::Asks(Why::AgentsAsk));
    let pressed = s.pressed(two.id).unwrap().unwrap();
    assert_eq!((pressed.press, pressed.account), (press("two"), us()));
    assert_eq!(s.requests().unwrap().read[0].state, State::Sent);
}

fn dump(db: &Connection, table: &str) -> Vec<String> {
    let mut all = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
    let columns = all.column_count();
    let rows = all.query_map([], |r| {
        let one = (0..columns).map(|c| format!("{:?}", r.get_ref(c).unwrap()));
        Ok(one.collect::<Vec<_>>().join("|"))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

/// From another program too, which knows none of the rules and sets nothing
/// on its connection. Each table by its key, by each unique column and by the
/// row's own number.
#[test]
fn no_row_is_ever_deleted_or_replaced() {
    let file = File::new();
    full(&mut file.open());
    let db = Connection::open(file.path()).unwrap();
    let puts = "sender, factory, receiver, about, kind, body, through, at, fate";
    let writes = "purpose, errand, state";
    let presses = "message, login, account, at, sum, rights";
    // The table, the columns that a copy takes over, and those it is keyed by.
    let copies = [
        ("message_puts", puts, "id", "id"),
        ("message_puts", puts, "rowid", "id"),
        ("message_puts", puts, "key", "key"),
        ("message_presses", presses, "no", "no"),
        ("message_presses", presses, "rowid", "no"),
        ("message_requests", "request, steps", "message", "message"),
        ("message_requests", "request, steps", "rowid", "message"),
        (
            "message_writes",
            "message, step, purpose, errand, state",
            "no",
            "no",
        ),
        (
            "message_writes",
            "message, step, purpose, errand, state",
            "rowid",
            "no",
        ),
        ("message_writes", writes, "message, step", "message, step"),
        (
            "message_writes",
            "message, purpose, errand, state, step + 50",
            "token",
            "token",
        ),
        ("message_limits", "hour", "sender", "sender"),
        ("message_notices", "message, what, at", "no", "no"),
        ("message_notices", "message, what, at", "rowid", "no"),
    ];
    for (table, columns, key, from) in copies {
        let into = columns.replace("step + 50", "step");
        let line =
            format!("REPLACE INTO {table} ({into}, {key}) SELECT {columns}, {from} FROM {table}");
        let before = dump(&db, table);
        assert!(!before.is_empty(), "{table}");
        assert!(db.execute(&line, []).is_err(), "{line}");
        assert_eq!(dump(&db, table), before, "{line}");
    }
    for table in [
        "message_puts",
        "message_presses",
        "message_requests",
        "message_writes",
        "message_limits",
        "message_notices",
    ] {
        let before = dump(&db, table);
        let line = format!("DELETE FROM {table}");
        assert!(db.execute(&line, []).is_err(), "{line}");
        assert_eq!(dump(&db, table), before, "{line}");
    }
}

/// Nor is a row moved over another one, or changed in what it was made with.
#[test]
fn what_a_row_was_made_with_never_changes() {
    let file = File::new();
    full(&mut file.open());
    let db = Connection::open(file.path()).unwrap();
    for (table, set) in [
        ("message_puts", "id = id + 1"),
        ("message_puts", "rowid = rowid + 1"),
        ("message_puts", "sender = 'x'"),
        ("message_puts", "factory = 'x'"),
        ("message_puts", "receiver = 'x'"),
        ("message_puts", "about = 'x'"),
        ("message_puts", "key = 'x'"),
        ("message_puts", "kind = 'x'"),
        ("message_puts", "body = 'x'"),
        ("message_puts", "through = 'x'"),
        ("message_puts", "at = 1"),
        ("message_puts", "put_in = 'x'"),
        ("message_puts", "asker = 'x'"),
        ("message_puts", "asker = NULL"),
        ("message_presses", "sum = 'x'"),
        ("message_requests", "message = message + 1"),
        ("message_requests", "rowid = rowid + 1"),
        ("message_requests", "steps = steps - 1"),
        ("message_writes", "no = no + 1"),
        ("message_writes", "rowid = rowid + 1"),
        ("message_writes", "message = 9"),
        ("message_writes", "purpose = 'x'"),
        ("message_writes", "step = 9"),
        ("message_writes", "errand = 'x'"),
        ("message_writes", "token = 9"),
        // One of them was made.
        ("message_writes", "state = 'x'"),
        ("message_writes", "made = 0"),
        ("message_limits", "hour = 9"),
        ("message_notices", "what = 'x'"),
        ("message_notices", "no = no + 1"),
    ] {
        let before = dump(&db, table);
        let line = format!("UPDATE OR REPLACE {table} SET {set}");
        assert!(db.execute(&line, []).is_err(), "{line}");
        assert_eq!(dump(&db, table), before, "{line}");
    }
}

/// A row with a word that this program does not know is kept and not acted
/// on, and hides no other.
#[test]
fn a_row_that_does_not_read_hides_no_other() {
    let file = File::new();
    let mut s = file.open();
    let (one, two) = (
        placed(&mut s, &request(1), 1),
        placed(&mut s, &request(2), 2),
    );
    let db = Connection::open(file.path()).unwrap();
    db.execute(
        "UPDATE message_puts SET fate = '\"new-word\"' WHERE id = 1",
        [],
    )
    .unwrap();
    db.execute(
        "UPDATE message_writes SET state = '{}' WHERE message = 1",
        [],
    )
    .unwrap();
    let undecided = s.undecided().unwrap();
    assert_eq!(
        undecided.read.iter().map(|m| m.id).collect::<Vec<_>>(),
        [two]
    );
    assert_eq!(undecided.unread, [1]);
    let writes = s.writes().unwrap();
    assert_eq!((writes.read.len(), writes.unread), (1, vec![1]));
    // Whether its ticket has an open request cannot be told.
    assert!(matches!(
        try_put(&mut s, &request(1), &sides(), 3),
        Err(Error::Unreadable(_))
    ));
    assert!(matches!(s.message(one), Err(Error::Unreadable(_))));
    let other = keyed(note("x"), "n");
    let by = Sender::Operator;
    placed(&mut s, &messages::Put { by, ..other }, 4);
}
