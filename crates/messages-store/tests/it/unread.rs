//! A row that does not read is there all the same. Whoever asks whether there
//! is none of something hears that it cannot be told, and nothing changes.

use messages::{Id, Refusal, Verdict};
use messages_store::{Errand, Error, Store};
use rusqlite::Connection;

use crate::support::{
    File, START, between, filed, go, keyed, landed, lock, note, placed, press, project, request,
    sides, try_put, us, writing,
};

/// What a later release may write: a word that this one does not know.
fn plant(file: &File, table: &str, column: &str, of: Id) {
    let db = Connection::open(file.path()).unwrap();
    let id = if table == "message_puts" {
        "id"
    } else {
        "message"
    };
    let line = format!("UPDATE {table} SET {column} = '\"new-word\"' WHERE {id} = ?1");
    assert_eq!(
        db.execute(&line, [of.0.cast_signed()]).unwrap(),
        1,
        "{line}"
    );
}

fn unread<T: std::fmt::Debug>(got: Result<T, Error>) {
    assert!(matches!(got, Err(Error::Unreadable(_))), "{got:?}");
}

fn all(file: &File) -> Vec<String> {
    let db = Connection::open(file.path()).unwrap();
    let mut rows = Vec::new();
    for table in ["message_puts", "message_requests", "message_writes"] {
        let mut of = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = of.column_count();
        let each = of.query_map([], |r| {
            let one = (0..columns).map(|c| format!("{:?}", r.get_ref(c).unwrap()));
            Ok(one.collect::<Vec<_>>().join("|"))
        });
        rows.extend(each.unwrap().map(Result::unwrap));
    }
    rows
}

/// The issue may be begun, or made. Its ticket does not ask anew.
#[test]
fn an_issues_write_that_does_not_read_is_not_taken_as_none() {
    for begun in [false, true] {
        let file = File::new();
        let mut s = file.open();
        let id = placed(&mut s, &request(1), 1);
        if begun {
            let w = writing(&s, id, &Errand::Issue);
            s.begin(&lock(&s), &w, START, &us(), &project("acme/port"))
                .unwrap();
        }
        plant(&file, "message_writes", "state", id);
        let before = all(&file);
        unread(s.dropped(id, 9));
        unread(s.decided(id, &Verdict::Refuse(Refusal::NotTaken), 9));
        assert_eq!(all(&file), before);
        let again = try_put(&mut s, &request(1), &sides(), 2).unwrap();
        let open = messages_store::Placed::Refused {
            why: Refusal::StillOpen(id),
            tell: true,
        };
        assert_eq!(again, open);
        // It hides no other message.
        let two = placed(&mut s, &request(2), 3);
        assert!(s.dropped(two, 9).unwrap());
    }
}

/// Nor is a message over whose issue was begun: it may be made.
#[test]
fn a_message_whose_issue_may_be_made_is_not_refused() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let w = writing(&s, id, &Errand::Issue);
    s.begin(&lock(&s), &w, START, &us(), &project("acme/port"))
        .unwrap();
    let before = all(&file);
    let got = s.decided(id, &Verdict::Refuse(Refusal::NotTaken), 9);
    assert!(matches!(got, Err(Error::Changed)));
    assert_eq!(all(&file), before);
}

#[test]
fn a_hold_that_does_not_read_is_not_taken_as_none() {
    let file = File::new();
    let mut s = file.open();
    let one = filed(&mut s, 1, 5);
    assert!(s.hold(one.id).unwrap());
    for column in ["state", "errand"] {
        let db = Connection::open(file.path()).unwrap();
        if column == "errand" {
            // It never changes once it is there, so it is put in as it is.
            db.execute_batch("DROP TRIGGER message_writes_stay")
                .unwrap();
        }
        db.execute(
            &format!("UPDATE message_writes SET {column} = '\"new-word\"' WHERE purpose = 'hold'"),
            [],
        )
        .unwrap();
        let before = all(&file);
        unread(s.hold(one.id));
        // The request would end, and the hold with it.
        let read = landed(&one, 100);
        let step = messages::step(&one, &read).unwrap();
        unread(s.moved(&one, &step, &read));
        assert_eq!(all(&file), before);
    }
    // Another request goes on.
    let two = filed(&mut s, 2, 6);
    assert!(s.hold(two.id).unwrap());
    go(&mut s, &two, &landed(&two, 100));
}

/// Which ticket it is of cannot be told, so it may be of any of its factory.
#[test]
fn a_message_that_does_not_read_is_not_taken_as_none() {
    for column in ["fate", "about", "receiver", "kind", "put_in"] {
        let file = File::new();
        let mut s = file.open();
        let id = placed(&mut s, &keyed(request(1), "k"), 1);
        let db = Connection::open(file.path()).unwrap();
        db.execute_batch("DROP TRIGGER message_puts_stay").unwrap();
        plant(&file, "message_puts", column, id);
        let before = all(&file);
        for put in [request(1), request(2), keyed(note("x"), "k")] {
            unread(try_put(&mut s, &put, &between(&put), 2));
        }
        assert_eq!(all(&file), before, "{column}");
        // Nor is it known whether it is one more note that waits there.
        let other = try_put(&mut s, &note("x"), &between(&note("x")), 3);
        match column {
            "kind" => unread(other),
            _ => assert!(other.is_ok()),
        }
    }
}

#[test]
fn a_request_that_does_not_read_is_not_taken_as_none() {
    let file = File::new();
    let mut s = file.open();
    let one = filed(&mut s, 1, 5);
    plant(&file, "message_requests", "request", one.id);
    unread(s.hold(one.id));
    unread(try_put(&mut s, &request(1), &sides(), 70));
    unread(try_put(&mut s, &request(2), &sides(), 70));
    let requests = s.requests().unwrap();
    assert_eq!((requests.read, requests.unread), (vec![], vec![1]));
}

#[test]
fn a_press_or_a_notice_that_does_not_read_is_not_taken_as_none() {
    let file = File::new();
    let mut s: Store = file.open();
    let id = placed(&mut s, &request(1), 1);
    s.press(id, &press("one"), &us()).unwrap();
    s.press(id, &press("two"), &us()).unwrap();
    let db = Connection::open(file.path()).unwrap();
    db.execute_batch(
        "DROP TRIGGER message_presses_stay;
         UPDATE message_presses SET rights = '[]' WHERE no = 2;
         INSERT INTO message_notices (message, what, at) VALUES (1, '\"new-word\"', 5);",
    )
    .unwrap();
    unread(s.pressed(id));
    let notices = s.notices().unwrap();
    assert_eq!((notices.read, notices.unread), (vec![], vec![1]));
}

/// Only another program can have put it there.
#[test]
fn a_row_with_a_name_that_is_none_does_not_read() {
    for (column, value) in [
        ("sender", r#"{"millwright":"We b"}"#),
        ("receiver", r#"{"factory":"We b"}"#),
        ("through", r#"["web","We b"]"#),
    ] {
        let file = File::new();
        let mut s = file.open();
        let id = placed(&mut s, &request(1), 1);
        let db = Connection::open(file.path()).unwrap();
        db.execute_batch("DROP TRIGGER message_puts_stay").unwrap();
        let line = |value: &str| {
            let line = format!("UPDATE message_puts SET {column} = ?1 WHERE id = 1");
            db.execute(&line, [value]).unwrap();
        };
        line(&value.replace("We b", "kit"));
        assert!(s.message(id).unwrap().is_some(), "{column}");
        line(value);
        unread(s.message(id));
    }
}
