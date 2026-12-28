//! Where the issues of the index came from: what is kept, and how a history
//! that was read without it is read once more.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;

use millwright::tickets::{Index, TICKETS, Ticket};
use millwright::{Origin, PartOf, Said, read_history};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{Act, At, Bound, Caller, CloseReason, Cursor, Kind, Mark, Site, TicketDelta};

const WEB: &str = "acme-web";
const T0: i64 = 1_790_000_000;

fn world() -> World {
    let w = World::new().named("acme/web");
    w.set_now(At::new(T0));
    w
}

/// Issue `n` of `w`, filed `n` seconds after the start.
fn filed(w: &World, n: u64) {
    w.set_now(At::new(T0 + i64::try_from(n).unwrap()));
    w.clone().ticket(n, |t| t.title(&format!("Issue {n}")));
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

fn most(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

/// The index file of a test.
struct File(testing::TestDir);

impl File {
    fn new(name: &str) -> File {
        File(testing::TestDir::new(&format!("millwright-origins-{name}")))
    }

    fn path(&self) -> PathBuf {
        self.0.join("tickets.db")
    }

    /// As a run opens it that keeps no origins.
    fn older(&self) -> Index {
        Index::open(&self.path()).unwrap()
    }

    fn keeping(&self, read_at: i64) -> Index {
        let mut i = self.older();
        i.keep_origins(At::new(read_at)).unwrap();
        i.origins_of(WEB, "acme/web").unwrap();
        i
    }

    fn sql(&self, sql: &str) {
        let db = rusqlite::Connection::open(self.path()).unwrap();
        db.execute_batch(sql).unwrap();
    }
}

fn page(s: &Arc<dyn Site>, index: &Index, max: u32) -> TicketDelta {
    let from = index.cursor(WEB, TICKETS).unwrap().map(Cursor::new);
    let caller = Caller::new("millwright.test");
    let mut t = s.tickets(&millwright::BATCH, caller).unwrap();
    t.delta(from.as_ref(), Bound::from(most(max))).unwrap()
}

/// The tickets' part of a sync, one page of it.
fn ordinary(s: &Arc<dyn Site>, index: &mut Index, max: u32) -> Result<bool, String> {
    let page = page(s, index, max);
    index.put_page(&**s, WEB, &page)?;
    Ok(page.more)
}

/// The same to the end.
fn all(s: &Arc<dyn Site>, index: &mut Index) {
    while ordinary(s, index, 500).unwrap() {}
}

async fn history(s: &Arc<dyn Site>, index: &mut Index, max: u32) -> Result<bool, String> {
    read_history(s, &Said::default(), index, WEB, most(max)).await
}

fn numbers(index: &Index) -> Vec<u64> {
    let all = index.origins(WEB).unwrap();
    all.iter().map(|o| o.number).collect()
}

fn cursor(index: &Index) -> Option<String> {
    index.cursor(WEB, TICKETS).unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn an_origin_is_what_the_site_said() {
    let w = world();
    for n in 1..=4 {
        filed(&w, n);
    }
    w.clone().ticket(2, |t| {
        t.kind(Kind::named("Spike"))
            .mark(Mark::Act(Act::Block))
            .part(w.key(3))
            .closed(CloseReason::Done)
    });
    w.clone().ticket(4, |t| t.no_stable().part(w.key(1)));
    let s = site(&w);
    let file = File::new("said");
    let mut i = file.keeping(T0 + 50);
    all(&s, &mut i);
    let got = i.origins(WEB).unwrap();
    let [one, two, three, four] = &got[..] else {
        panic!("{got:?}");
    };
    let id = |o: &Origin| o.stable_id.clone().unwrap();
    assert_eq!((one.number, two.number, three.number), (1, 2, 3));
    assert_eq!(
        *two,
        Origin {
            project: WEB.into(),
            number: 2,
            stable_id: Some(id(two)),
            url: two.url.clone(),
            kind: Some("Spike".into()),
            parent: PartOf::Nothing,
            open: false,
            labels: vec![s.mark_name(&Mark::Act(Act::Block))],
            created: At::new(T0 + 2),
            read_at: At::new(T0 + 50),
        }
    );
    assert!(two.url.as_ref().unwrap().ends_with("/2"), "{two:?}");
    assert!(one.open && id(one) != id(two));
    assert_eq!(three.parent, PartOf::Issue(id(two)));
    assert_eq!((&one.parent, &four.stable_id), (&PartOf::Unknown, &None));
}

#[tokio::test(flavor = "current_thread")]
async fn an_index_that_keeps_no_origins_is_as_before() {
    let w = world();
    filed(&w, 1);
    let s = site(&w);
    let file = File::new("off");
    let mut i = file.older();
    i.origins_of(WEB, "acme/web").unwrap();
    all(&s, &mut i);
    assert!(i.holds(WEB, 1, None).unwrap() && cursor(&i).is_some());
    assert!(!history(&s, &mut i, 2).await.unwrap());
    assert!(i.origins(WEB).unwrap().is_empty());
    let db = rusqlite::Connection::open(file.path()).unwrap();
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    let tables = "SELECT count(*) FROM sqlite_master WHERE name LIKE 'origins%'";
    assert_eq!(count(tables), 0);
    assert_eq!(count("SELECT count(*) FROM cursors"), 1);
}

/// An older program read seven issues. The history comes in pages of two,
/// beside the ordinary reads.
#[tokio::test(flavor = "current_thread")]
async fn the_history_joins_the_present() {
    let w = world();
    for n in 1..=7 {
        filed(&w, n);
    }
    let s = site(&w);
    let file = File::new("joins");
    all(&s, &mut file.older());
    let mut i = file.keeping(T0 + 50);
    let before = cursor(&i);
    let mut had = 0;
    for pass in 1.. {
        assert!(pass < 20, "the history never ended");
        assert!(!i.origins_joined(WEB).unwrap() && !i.history_was_read(WEB).unwrap());
        ordinary(&s, &mut i, 500).unwrap();
        assert_eq!(cursor(&i), before, "the ordinary cursor stays");
        let more = history(&s, &mut i, 2).await.unwrap();
        let has = numbers(&i).len();
        assert!((had..=had + 2).contains(&has), "{had} then {has}");
        had = has;
        if !more {
            break;
        }
    }
    assert_eq!(numbers(&i), [1, 2, 3, 4, 5, 6, 7]);
    assert!(i.origins_joined(WEB).unwrap() && i.history_was_read(WEB).unwrap());
    assert_eq!(cursor(&i), before, "it did not go back");
    // From here on the ordinary page keeps it joined.
    filed(&w, 8);
    ordinary(&s, &mut i, 500).unwrap();
    assert!(i.origins_joined(WEB).unwrap());
    assert_eq!(numbers(&i).last(), Some(&8));
}

/// A joined project asks the site nothing more: this site answers nothing.
#[tokio::test(flavor = "current_thread")]
async fn a_joined_project_reads_no_history() {
    use tehas_ports::fake::{Fault, Faulty, Op, TicketsOp};
    let w = world();
    filed(&w, 1);
    let file = File::new("joined");
    let mut i = file.keeping(T0 + 50);
    all(&site(&w), &mut i);
    let fault = Faulty::new(FakeSite::new(&w)).on(Op::Tickets(TicketsOp::Delta), Fault::Forbidden);
    let dead: Arc<dyn Site> = Arc::new(fault);
    let e = history(&dead, &mut i, 2).await.unwrap_err();
    assert!(e.starts_with("the tickets' history: "), "{e}");
    assert!(!history(&site(&w), &mut i, 2).await.unwrap());
    assert!(!history(&dead, &mut i, 2).await.unwrap());
}

/// Issue 1 changes after the pass's ordinary read and before the last page
/// of the history, whose cursor is past that change.
#[tokio::test(flavor = "current_thread")]
async fn a_change_between_the_two_reads_is_kept() {
    let w = world();
    for n in 1..=3 {
        filed(&w, n);
    }
    let s = site(&w);
    let file = File::new("between");
    all(&s, &mut file.older());
    let mut i = file.keeping(T0 + 50);
    ordinary(&s, &mut i, 500).unwrap();
    w.set_now(At::new(T0 + 60));
    w.clone().ticket(1, |t| t.closed(CloseReason::Done));
    w.edit_elsewhere(&w.key(1), "Another text.", "alice");
    while history(&s, &mut i, 2).await.unwrap() {}
    assert!(!i.origins(WEB).unwrap()[0].open, "the change is in");
    assert!(i.origins_joined(WEB).unwrap());
    ordinary(&s, &mut i, 500).unwrap();
    assert!(!i.origins(WEB).unwrap()[0].open);
}

#[tokio::test(flavor = "current_thread")]
async fn a_gap_is_read_again() {
    let w = world();
    filed(&w, 1);
    let s = site(&w);
    let file = File::new("gap");
    let mut i = file.keeping(T0 + 50);
    all(&s, &mut i);
    while history(&s, &mut i, 2).await.unwrap() {}
    // An older program reads on.
    filed(&w, 2);
    all(&s, &mut file.older());
    let mut i = file.keeping(T0 + 60);
    ordinary(&s, &mut i, 500).unwrap();
    assert!(!i.origins_joined(WEB).unwrap());
    assert!(i.history_was_read(WEB).unwrap(), "it was, once");
    assert_eq!(numbers(&i), [1]);
    while history(&s, &mut i, 2).await.unwrap() {}
    assert_eq!(numbers(&i), [1, 2]);
    assert!(i.origins_joined(WEB).unwrap());
    // Only the gap was read.
    let read: Vec<i64> = i
        .origins(WEB)
        .unwrap()
        .iter()
        .map(|o| o.read_at.secs())
        .collect();
    assert_eq!(read, [T0 + 50, T0 + 60]);
}

#[tokio::test(flavor = "current_thread")]
async fn another_repository_is_read_anew() {
    let w = world();
    filed(&w, 1);
    let s = site(&w);
    let file = File::new("anew");
    let mut i = file.keeping(T0 + 50);
    all(&s, &mut i);
    while history(&s, &mut i, 2).await.unwrap() {}
    let other = page(&s, &file.older(), 500);
    let first = page(&s, &Index::memory(), 500);
    assert!(other.tickets.is_empty() && !first.tickets.is_empty());
    i.put_page(&*s, "acme-shop", &first).unwrap();
    i.origins_of(WEB, " Acme/WEB").unwrap();
    assert!(i.origins_joined(WEB).unwrap(), "the same name");
    i.origins_of(WEB, "acme/other").unwrap();
    assert!(numbers(&i).is_empty());
    assert!(!i.origins_joined(WEB).unwrap() && !i.history_was_read(WEB).unwrap());
    assert_eq!(i.origins("acme-shop").unwrap().len(), 1);
    while history(&s, &mut i, 2).await.unwrap() {}
    assert_eq!(numbers(&i), [1]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_history_without_ids_moves_no_cursor() {
    let w = world();
    for n in 1..=3 {
        filed(&w, n);
        w.clone().ticket(n, |t| t.no_stable());
    }
    let s = site(&w);
    let file = File::new("no-ids");
    let mut i = file.keeping(T0 + 50);
    all(&s, &mut i);
    let before = cursor(&i);
    for _ in 0..2 {
        let e = history(&s, &mut i, 2).await.unwrap_err();
        assert!(e.contains("no id of its own for any of 2 issues"), "{e}");
        assert!(!i.origins_joined(WEB).unwrap() && !i.history_was_read(WEB).unwrap());
        assert_eq!(i.cursor(WEB, "origins").unwrap(), None);
        assert_eq!(cursor(&i), before);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_read_without_an_id_takes_none_away() {
    let w = world();
    filed(&w, 1);
    let s = site(&w);
    let file = File::new("keeps-id");
    let mut i = file.keeping(T0 + 50);
    all(&s, &mut i);
    let had = i.origins(WEB).unwrap()[0].stable_id.clone();
    assert!(had.is_some());
    w.set_now(At::new(T0 + 60));
    w.clone().ticket(1, |t| t.no_stable().kind(Kind::Bug));
    w.edit_elsewhere(&w.key(1), "Another text.", "alice");
    let mut i = file.keeping(T0 + 70);
    all(&s, &mut i);
    let now = &i.origins(WEB).unwrap()[0];
    assert_eq!((&now.stable_id, now.read_at), (&had, At::new(T0 + 70)));
    assert_eq!(now.kind.as_deref(), Some("Bug"));
}

#[test]
fn a_pull_request_has_no_origin() {
    let file = File::new("pull");
    let mut i = file.keeping(T0 + 50);
    let pull = Ticket {
        number: 5,
        pull: true,
        title: "A change".into(),
        body: String::new(),
        state: "open".into(),
        state_reason: None,
        merged: false,
        labels: Vec::new(),
        created_at: "2026-10-01T00:00:00Z".into(),
        updated_at: "2026-10-01T00:00:00Z".into(),
        closed_at: None,
    };
    i.put_tickets(WEB, &[pull]).unwrap();
    assert!(i.holds(WEB, 5, None).unwrap());
    assert!(numbers(&i).is_empty());
}

/// The file refuses the origin of issue 2.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_write_moves_no_cursor() {
    let w = world();
    for n in 1..=2 {
        filed(&w, n);
    }
    let s = site(&w);
    let file = File::new("failed");
    let mut i = file.keeping(T0 + 50);
    file.sql(
        "CREATE TRIGGER no BEFORE INSERT ON origins WHEN new.number = 2
         BEGIN SELECT raise(ABORT, 'no room'); END;",
    );
    let e = ordinary(&s, &mut i, 500).unwrap_err();
    assert!(e.contains("no room"), "{e}");
    let e = history(&s, &mut i, 500).await.unwrap_err();
    assert!(e.contains("no room"), "{e}");
    for n in [1, 2] {
        assert!(!i.holds(WEB, n, None).unwrap(), "#{n}");
    }
    assert_eq!(
        (cursor(&i), i.cursor(WEB, "origins").unwrap()),
        (None, None)
    );
    assert!(!i.history_was_read(WEB).unwrap());
    file.sql("DROP TRIGGER no");
    all(&s, &mut i);
    assert_eq!(numbers(&i), [1, 2]);
}

/// An index below the version is emptied, its origins too: a table of an
/// older shape would else stay, and old rows with it.
#[tokio::test(flavor = "current_thread")]
async fn an_index_below_the_version_loses_its_origins() {
    let w = world();
    filed(&w, 1);
    let s = site(&w);
    let file = File::new("below");
    file.sql(
        "CREATE TABLE origins (project TEXT NOT NULL, number INTEGER NOT NULL);
         INSERT INTO origins VALUES ('acme-web', 9);
         PRAGMA user_version = 1;",
    );
    let mut i = file.keeping(T0 + 50);
    all(&s, &mut i);
    assert_eq!(numbers(&i), [1]);
    let db = rusqlite::Connection::open(file.path()).unwrap();
    let rows: i64 = db
        .query_row("SELECT count(*) FROM origins", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1, "the old row is gone");
}

/// A site keeps the time of filing when it moves an issue.
#[test]
fn issues_filed_in_the_same_second_are_found_in_other_projects() {
    let w = world();
    for n in 1..=3 {
        filed(&w, n);
    }
    let s = site(&w);
    let file = File::new("same-second");
    let mut i = file.keeping(T0 + 50);
    let page = page(&s, &i, 500);
    for project in [WEB, "acme-shop", "acme-port"] {
        i.put_page(&*s, project, &page).unwrap();
    }
    let found = i.filed_with(At::new(T0 + 2), WEB).unwrap();
    let found: Vec<_> = found
        .iter()
        .map(|o| (o.project.as_str(), o.number))
        .collect();
    assert_eq!(found, [("acme-port", 2), ("acme-shop", 2)]);
    assert!(i.filed_with(At::new(T0), WEB).unwrap().is_empty());
}
