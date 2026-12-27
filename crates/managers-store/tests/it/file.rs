//! The file itself.

use managers::{Action, Did, MatterNo, RecordNo};
use managers_store::{Error, Store};
use rusqlite::Connection;
use tehas_ports::Sha256;

use crate::support::{File, at, lets, on_order, on_ticket, press, proposed, web, wish};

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
fn everything_reads_back_after_a_restart() {
    let file = File::new();
    let mut s = file.open();
    let c = lets(&[("order-factory", "decide")]);
    let moved = s.decide(wish(Action::OrderFactory, on_order()), &c, at(5));
    let (m, q) = proposed(&mut s, 1);
    let yes = press(&mut s, q, 1, 1).unwrap();
    let sum = Sha256::new("a".repeat(64)).unwrap();
    assert_eq!(s.last_pass(&web()).unwrap(), None);
    s.passed(&web(), &sum, at(6)).unwrap();
    s.passed(&web(), &sum, at(7)).unwrap();
    let all = |s: &Store| {
        let moved = s.record(*moved.as_ref().unwrap()).unwrap();
        let read = (moved, s.records().unwrap(), s.matter(m).unwrap());
        (read, s.questions().unwrap(), s.last_pass(&web()).unwrap())
    };
    let before = all(&s);
    drop(s);
    let s = file.open();
    assert_eq!(all(&s), before);
    let r = s.record(yes).unwrap().unwrap();
    assert_eq!(r.did, Did::Action(Action::AcceptRequest));
    assert_eq!(r.on, on_ticket(1, "Words."));
    assert_eq!(s.record(no(1)).unwrap().unwrap().on, on_order());
    assert_eq!(s.last_pass(&web()).unwrap().unwrap().at, at(7));
    assert_eq!(s.record(no(99)).unwrap(), None);
    assert_eq!(s.matter(MatterNo::new(99).unwrap()).unwrap(), None);
}

fn no(n: u64) -> RecordNo {
    RecordNo::new(n).unwrap()
}

/// From another program too, which knows none of the rules.
#[test]
fn a_record_is_never_changed_or_deleted() {
    let file = File::new();
    let mut s = file.open();
    let (_, q) = proposed(&mut s, 1);
    press(&mut s, q, 1, 0).unwrap();
    let before = s.records().unwrap();
    let db = Connection::open(file.path()).unwrap();
    for line in [
        "UPDATE manager_records SET at = 1",
        "DELETE FROM manager_records",
    ] {
        assert!(db.execute(line, []).is_err(), "{line}");
    }
    assert_eq!(s.records().unwrap(), before);
}
