//! Whose text makes an epic and names its parts: one the factory takes work
//! from, one who may write to the repository, or an App.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use tehas_ports::fake::{FakeSite, Fault, Faulty, IdentityOp, Op, TicketSpec, World};
use tehas_ports::{
    Account, AccountId, AccountKind, Actor, At, BlueprintWrites, Blueprints, Board, Caller,
    CodeHost, CodeHostWrites, CommentId, Got, Happened, Identity, Login, Mark, MarkName, Marker,
    MeterRow, Named, Pool, Realm, Ref, Refusal, Report, Reports, Site, SitePage, Standing,
    TicketWrites, Tickets, WebLink, WorkItem,
};
use workshop_sync::open_work::{QueueSite, is_epic, parts};
use workshop_sync::{Epics, judge, ticket_chat};

use super::support;

const T: i64 = 1_793_876_400;

fn allowed() -> BTreeSet<String> {
    ["Alice".to_owned()].into()
}

/// alice is on the factory's list and may only read.
fn world() -> World {
    let w = World::new();
    w.set_now(At::new(T));
    [
        ("alice", Standing::Read),
        ("wanda", Standing::Write),
        ("tom", Standing::Triage),
        ("rhea", Standing::Read),
    ]
    .into_iter()
    .fold(w, |w, (login, standing)| {
        w.with_account(login, AccountKind::Person, standing)
    })
    .with_account("helper", AccountKind::Bot, Standing::None)
}

/// Ticket 7 by `who`, its list naming #8 and #9, built further by `more`.
fn filed(who: &str, title: &str, more: impl FnOnce(TicketSpec) -> TicketSpec) -> World {
    world().ticket(7, |t| more(t.title(title).text("- #8\n- #9").author(who)))
}

fn blocked(w: &World, by: &[u64]) -> Marker {
    Marker::Blocked {
        by: by.iter().map(|n| Ref::Here(w.key(*n))).collect(),
    }
}

/// The epic mark put on (or taken off) by `by`, `after` seconds from T.
fn marked(t: TicketSpec, on: bool, by: Option<&str>, after: i64) -> TicketSpec {
    let what = if on {
        Happened::Marked
    } else {
        Happened::Unmarked
    };
    t.event(what(Mark::Epic), by, Some(At::new(T + after)))
}

async fn settled(site: Arc<dyn Site>, item: &WorkItem) -> (WorkItem, Epics) {
    let mut item = item.clone();
    let q = QueueSite::new(site);
    let judged = judge(&q, std::slice::from_ref(&item), &allowed(), T).await;
    let mut epics = Epics::default();
    epics.settle(&mut item, &judged, &allowed());
    (item, epics)
}

/// What a sync of `w` makes of ticket 7: an epic or not, its parts, and
/// what the sync keeps of it.
async fn read(w: &World) -> (bool, Vec<u64>, Epics) {
    let (item, epics) = settled(Arc::new(FakeSite::new(w)), &support::work_item(w, 7)).await;
    (is_epic(&item), parts(&item), epics)
}

/// The epic of people who may is read as it was, to the letter: by its
/// title, its label, its list, a comment's marker, or its sub-issues.
#[tokio::test]
async fn an_epic_of_who_may_write_is_as_it_was() {
    for who in ["alice", "wanda", "helper"] {
        let by_title = filed(who, "Epic: export", |t| t);
        let by_label = filed(who, "Export", |t| t.mark(Mark::Epic));
        let edited = filed(who, "Export", |t| t.mark(Mark::Epic));
        edited.edit_elsewhere(&edited.key(7), "- #9", who);
        let m = blocked(&by_title, &[5, 4]);
        let by_marker = filed(who, "Export", |t| {
            t.mark(Mark::Epic).comment_marked(who, "In order.", vec![m])
        });
        for (w, named) in [
            (by_title, vec![8, 9]),
            (by_label, vec![8, 9]),
            (edited, vec![9]),
            (by_marker, vec![5, 4]),
        ] {
            let was = support::work_item(&w, 7);
            assert_eq!((is_epic(&was), parts(&was)), (true, named));
            let (now, epics) = settled(Arc::new(FakeSite::new(&w)), &was).await;
            assert_eq!(now, was, "{who}");
            assert_eq!(epics, Epics::default());
        }
    }
    // What a person with the right made of sub-issues is one whoever wrote
    // it: only such a person can add them.
    let w = world();
    let key = w.key(8);
    let w = w.ticket(8, |t| t).ticket(7, |t| t.author("rhea").part(key));
    assert_eq!(read(&w).await, (true, vec![8], Epics::default()));
}

/// An epic of anybody else is none: its label is said to be no more, and
/// what it named is left where it is.
#[tokio::test]
async fn an_epic_of_who_may_not_write_is_none() {
    for who in ["rhea", "tom", "nobody"] {
        let (epic, named, epics) = read(&filed(who, "Epic: export", |t| t)).await;
        assert_eq!((epic, named), (false, vec![]));
        assert!(epics.said[&7].contains(who), "{epics:?}");
        assert!(epics.unknown.is_empty() && epics.left_out.is_empty());

        let w = filed(who, "Export", |t| t.mark(Mark::Epic));
        let (epic, named, epics) = read(&w).await;
        assert_eq!((epic, named), (false, vec![]));
        assert_eq!(epics.left_out, [7].into(), "what it names goes its own way");
    }
    let w = filed("wanda", "Epic: export", |t| t);
    let mut gone = support::work_item(&w, 7);
    gone.ticket.digest.author = None;
    let (gone, _) = settled(Arc::new(FakeSite::new(&w)), &gone).await;
    assert!(!is_epic(&gone));
    // The last editor counts as the author does.
    let w = filed("wanda", "Epic: export", |t| t);
    w.edit_elsewhere(&w.key(7), "- #3", "rhea");
    let (epic, _, epics) = read(&w).await;
    assert!(!epic && epics.said[&7].contains("rhea"));
}

/// A person who puts the label on says it is an epic, and speaks for its
/// list until somebody who may not write changes it. The author's own
/// label, an App's, and one taken off say nothing.
#[tokio::test]
async fn a_persons_label_says_it_is_an_epic() {
    let by = |by: Option<&'static str>| {
        filed("rhea", "Export", |t| {
            marked(t.mark(Mark::Epic), true, by, 10)
        })
    };
    assert_eq!(
        read(&by(Some("tom"))).await,
        (true, vec![8, 9], Epics::default())
    );
    for none in [Some("rhea"), Some("helper"), None] {
        assert!(!read(&by(none)).await.0, "{none:?}");
    }
    let again = filed("rhea", "Export", |t| {
        let t = marked(t.mark(Mark::Epic), true, Some("tom"), 10);
        marked(marked(t, false, Some("tom"), 20), true, Some("helper"), 30)
    });
    assert!(!read(&again).await.0);

    for (who, at, named) in [
        ("rhea", 9, vec![3]),
        ("rhea", 10, vec![]),
        ("rhea", 11, vec![]),
        ("wanda", 11, vec![3]),
    ] {
        let w = by(Some("tom"));
        w.set_now(At::new(T + at));
        w.edit_elsewhere(&w.key(7), "- #3", who);
        let (epic, now, epics) = read(&w).await;
        assert_eq!((epic, &now), (true, &named), "{who} {at}");
        assert_eq!(epics.said.contains_key(&7), named.is_empty());
        assert_eq!(epics.left_out, BTreeSet::new());
    }
}

/// A comment's marker names the parts when its author and its last editor
/// may; an older one that does, or the list, counts in its place.
#[tokio::test]
async fn a_comment_names_the_parts_of_who_may_write() {
    let m = |by| vec![blocked(&world(), by)];
    let epic = |more: fn(TicketSpec, Vec<Marker>) -> TicketSpec| {
        let old = m(&[5]);
        filed("wanda", "Export", |t| {
            more(t.mark(Mark::Epic), old).comment_marked("rhea", "x", m(&[1, 2]))
        })
    };
    for (w, named) in [
        (epic(|t, old| t.comment_marked("wanda", "x", old)), vec![5]),
        (epic(|t, _| t), vec![8, 9]),
    ] {
        let (is, now, epics) = read(&w).await;
        assert_eq!((is, now), (true, named));
        assert_eq!(epics.left_out, BTreeSet::new());
        assert!(epics.said[&7].contains("rhea"), "{epics:?}");
    }
    let w = filed("wanda", "Export", |t| {
        t.mark(Mark::Epic).comment_marked("wanda", "x", m(&[5]))
    });
    let mut item = support::work_item(&w, 7);
    let q = QueueSite::new(Arc::new(FakeSite::new(&w)));
    let note = item
        .blueprints
        .iter_mut()
        .flat_map(|b| &mut b.comments.items);
    let mut note = note.chain(&mut item.notes.items);
    let note = note.next().unwrap();
    assert_ne!(note.id, CommentId::new(""));
    (note.editor, note.edited) = (
        Some(w.account("rhea", tehas_ports::Realm::CodeHost)),
        Some(At::new(T)),
    );
    let judged = judge(&q, std::slice::from_ref(&item), &allowed(), T).await;
    Epics::default().settle(&mut item, &judged, &allowed());
    assert_eq!(parts(&item), vec![8, 9]);
}

/// Where the right cannot be asked for, a ticket that carries the label
/// reads as it did and is waited for. One that does not is no epic yet, gets
/// no label and is waited for by nothing.
#[tokio::test]
async fn what_cannot_be_told_changes_nothing() {
    for labelled in [true, false] {
        let w = filed("rhea", "Epic: export", |t| match labelled {
            true => t.mark(Mark::Epic),
            false => t,
        });
        let site = Faulty::new(FakeSite::new(&w));
        let site = site.on(Op::Identity(IdentityOp::Standing), Fault::Unreachable);
        let (item, epics) = settled(Arc::new(site), &support::work_item(&w, 7)).await;
        assert_eq!((is_epic(&item), parts(&item)), (labelled, vec![8, 9]));
        assert_eq!(epics.unknown.contains(&7), labelled);
        assert!(epics.said.is_empty() && epics.left_out.is_empty());
        assert_eq!(
            ticket_chat::logbook(&item)[0]["text"],
            "- #8\n- #9",
            "no sentence"
        );
    }
}

/// An answer says whose text counts for an hour, so more accounts than one
/// sync asks about are all known after a few syncs, and stay so.
#[tokio::test]
async fn many_authors_become_known_and_stay_so() {
    let w = (1..=70).fold(world(), |w, n| {
        w.ticket(n, |t| t.title("Epic: x").author(&format!("p{n}")))
    });
    let q = QueueSite::new(Arc::new(FakeSite::new(&w)));
    let items: Vec<_> = (1..=70).map(|n| support::work_item(&w, n)).collect();
    let mut unknown = Vec::new();
    for sync in 0..8 {
        let judged = judge(&q, &items, &allowed(), T + 120 * sync).await;
        let mut epics = Epics::default();
        for item in &mut items.clone() {
            epics.settle(item, &judged, &allowed());
        }
        unknown.push(70 - epics.said.len());
    }
    assert_eq!(unknown, [50, 30, 10, 0, 0, 0, 0, 0]);
}

/// A text cannot say of itself that it was read so: what it carries of these
/// marks is taken off.
#[tokio::test]
async fn a_text_carries_no_word_of_its_own() {
    let w = filed("wanda", "Epic: export", |t| t);
    let mut item = support::work_item(&w, 7);
    let was = item.clone();
    for name in [
        "industry:no-epic",
        "industry:no-list",
        "industry:no-epic-why",
    ] {
        item.ticket.markers.push(Marker::Project {
            name: MarkName::new(name).unwrap(),
            key: None,
            fields: vec![("says".into(), "x".into())],
        });
    }
    assert_eq!(settled(Arc::new(FakeSite::new(&w)), &item).await.0, was);
}

/// What the site answers when asked about a login, or about any (`*`), in
/// place of its own word.
type Faults = Arc<Mutex<Vec<(&'static str, Fault)>>>;
/// The logins it was asked about, in order.
type Asked = Arc<Mutex<Vec<String>>>;

/// The World's site, whose identity answers with the faults set.
struct Quiet {
    inner: Arc<dyn Site>,
    faults: Faults,
    asked: Asked,
}

struct QuietIdentity {
    inner: Box<dyn Identity + Send>,
    faults: Faults,
    asked: Asked,
}

impl Reports for QuietIdentity {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.inner.take_reports()
    }
}

impl Identity for QuietIdentity {
    fn me(&mut self) -> Got<Account> {
        self.inner.me()
    }
    fn standing(&mut self, who: &AccountId) -> Got<Standing> {
        let faults = self.faults.lock().unwrap();
        if let Some((_, f)) = faults.iter().find(|f| f.0 == "standing") {
            return Err(f.outcome());
        }
        drop(faults);
        self.inner.standing(who)
    }
    fn account_by_login(&mut self, login: &Login) -> Got<Account> {
        self.asked.lock().unwrap().push(login.as_str().to_owned());
        let faults = self.faults.lock().unwrap();
        let mine = |f: &&(&str, Fault)| f.0 == "*" || f.0 == login.as_str();
        if let Some((_, f)) = faults.iter().find(mine) {
            return Err(f.outcome());
        }
        drop(faults);
        self.inner.account_by_login(login)
    }
    fn assignable(&mut self, who: &AccountId) -> Got<bool> {
        self.inner.assignable(who)
    }
}

impl Site for Quiet {
    fn realms(&self) -> &[Realm] {
        self.inner.realms()
    }
    fn tickets(&self, by: &Actor, c: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.inner.tickets(by, c)
    }
    fn ticket_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.inner.ticket_writes(by, c)
    }
    fn blueprints(&self, by: &Actor, c: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.inner.blueprints(by, c)
    }
    fn blueprint_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, c)
    }
    fn code_host(&self, by: &Actor, c: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.inner.code_host(by, c)
    }
    fn code_host_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.inner.code_host_writes(by, c)
    }
    fn identity(&self, by: &Actor, c: Caller) -> Got<Box<dyn Identity + Send>> {
        Ok(Box::new(QuietIdentity {
            inner: self.inner.identity(by, c)?,
            faults: Arc::clone(&self.faults),
            asked: Arc::clone(&self.asked),
        }))
    }
    fn board(&self, by: &Actor, c: Caller) -> Got<Box<dyn Board + Send>> {
        self.inner.board(by, c)
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.inner.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.inner.mark_name(mark)
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.inner.read_names(text)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.inner.read_page(page)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(Quiet {
            inner: self.inner.until(until),
            faults: Arc::clone(&self.faults),
            asked: Arc::clone(&self.asked),
        })
    }
}

/// The syncs of one workshop, two minutes apart, over some tickets.
struct Syncs {
    q: QueueSite,
    faults: Faults,
    asked: Asked,
    items: Vec<WorkItem>,
    allowed: BTreeSet<String>,
    now: i64,
}

impl Syncs {
    fn of(w: World, items: &[u64]) -> Syncs {
        let (faults, asked) = (Faults::default(), Asked::default());
        let site = Quiet {
            inner: Arc::new(FakeSite::new(&w)),
            faults: Arc::clone(&faults),
            asked: Arc::clone(&asked),
        };
        Syncs {
            q: QueueSite::new(Arc::new(site)),
            faults,
            asked,
            items: items.iter().map(|n| support::work_item(&w, *n)).collect(),
            allowed: allowed(),
            now: T,
        }
    }

    fn say(&self, faults: &[(&'static str, Fault)]) {
        *self.faults.lock().unwrap() = faults.to_vec();
    }

    /// One sync, two minutes after the last: the epics, and what is said.
    async fn sync(&mut self) -> (Vec<u64>, Epics) {
        self.now += 120;
        let judged = judge(&self.q, &self.items, &self.allowed, self.now).await;
        let mut epics = Epics::default();
        let mut items = self.items.clone();
        for item in &mut items {
            epics.settle(item, &judged, &self.allowed);
        }
        let of = |i: &WorkItem| match i.ticket.digest.key {
            tehas_ports::TicketKey::Number(n) => n.get(),
            _ => 0,
        };
        let are = items.iter().filter(|i| is_epic(i)).map(of).collect();
        (are, epics)
    }

    /// The syncs of `secs` seconds: what the last of them made.
    async fn over(&mut self, secs: i64) -> (Vec<u64>, Epics) {
        let mut got = self.sync().await;
        for _ in 1..secs / 120 {
            got = self.sync().await;
        }
        got
    }
}

/// #7 by rhea, who may only read, and #17 by `other`, both labelled.
fn two(other: &str) -> World {
    filed("rhea", "Export", |t| t.mark(Mark::Epic))
        .ticket(17, |t| t.title("Import").author(other).mark(Mark::Epic))
}

const HOUR: i64 = 60 * 60;

/// An account nobody can ask about, while the code host answers for others,
/// is waited for an hour: then its text does not count, and says why, until
/// an answer comes. Whom it answers for may be nobody who wrote an epic: a
/// person on the factory's list is asked about too.
#[tokio::test]
async fn an_author_never_answered_for_is_a_no_after_an_hour() {
    for items in [&[7, 17][..], &[7][..]] {
        for fault in [Fault::Unreachable, Fault::Timeout, Fault::Malformed] {
            let mut s = Syncs::of(two("wanda"), items);
            s.say(&[("rhea", fault)]);
            let (are, epics) = s.over(HOUR - 600).await;
            assert_eq!((are.len(), epics.unknown), (items.len(), [7].into()));
            let (are, epics) = s.over(1200).await;
            assert_eq!(are, items[1..]);
            assert!(epics.unknown.is_empty(), "{epics:?}");
            assert_eq!(epics.left_out, [7].into());
            assert_eq!(
                epics.said[&7],
                "(What the text of this ticket says of an epic does not count: the code host does not say whether rhea may write to the repository. A person who may can put the label `epic` on it, and takes it off first when it is on.)"
            );
            // An outage after it changes nothing of that.
            s.say(&[("*", fault)]);
            assert_eq!(s.over(HOUR / 2).await.1.left_out, [7].into());
            // Once it is answered for, the answer counts.
            s.say(&[]);
            let (_, epics) = s.sync().await;
            assert!(epics.said[&7].contains(": rhea may not write"), "{epics:?}");
        }
    }
    // An answer starts the wait anew.
    let mut s = Syncs::of(two("wanda"), &[7, 17]);
    s.say(&[("wanda", Fault::Unreachable)]);
    s.over(HOUR - 600).await;
    s.say(&[]);
    s.sync().await;
    s.say(&[("wanda", Fault::Unreachable)]);
    let (are, epics) = s.over(HOUR + 120).await;
    assert_eq!((are, epics.unknown), (vec![17], [17].into()));
    // The epic of one who may counts as soon as the answer comes.
    let mut s = Syncs::of(two("wanda"), &[7, 17]);
    s.say(&[("wanda", Fault::Unreachable)]);
    assert!(s.over(HOUR + 600).await.0.is_empty());
    s.say(&[]);
    assert_eq!(s.sync().await.0, [17]);
}

/// The time between two syncs that came to no ask, because each failed
/// whole, is not taken for answered: of a day of it no more counts than of
/// one late sync. A clock set back takes nothing off either.
#[tokio::test]
async fn a_day_of_failed_syncs_is_not_waited_for() {
    for jump in [24 * HOUR, -24 * HOUR] {
        let mut s = Syncs::of(two("wanda"), &[7, 17]);
        s.say(&[("rhea", Fault::Unreachable)]);
        s.over(HOUR / 2).await;
        s.now += jump;
        let (are, epics) = s.sync().await;
        assert_eq!((are, epics.unknown), (vec![7, 17], [7].into()), "{jump}");
        assert_eq!(s.over(HOUR / 2 + 600).await.0, [17], "{jump}");
    }
}

/// With nobody of the list answered for, an account answered before is a sign
/// too, though this sync need not ask about it.
#[tokio::test]
async fn an_account_known_before_is_a_sign_of_answers() {
    let mut s = Syncs::of(two("wanda"), &[7, 17]);
    let list = ["alice", "Alice"].map(|l| (l, Fault::Unreachable));
    s.say(&[&list[..], &[("rhea", Fault::Unreachable)]].concat());
    assert_eq!(s.over(HOUR / 2).await.1.unknown, [7].into());
    let (are, epics) = s.over(HOUR / 2 + 600).await;
    assert_eq!((are, epics.unknown), (vec![17], BTreeSet::new()));
}

/// An account answered before is asked about ahead of the list, which may
/// begin with names that say nothing.
#[tokio::test]
async fn who_was_answered_before_is_asked_first_and_then_the_list() {
    let mut s = Syncs::of(two("wanda"), &[7, 17]);
    s.say(&[("rhea", Fault::Unreachable)]);
    s.sync().await;
    s.asked.lock().unwrap().clear();
    s.sync().await;
    assert_eq!(*s.asked.lock().unwrap(), ["rhea", "wanda"]);
    s.say(&[("rhea", Fault::Unreachable), ("wanda", Fault::Unreachable)]);
    s.asked.lock().unwrap().clear();
    // Within the time that wanda's answer is used again.
    s.now -= 120;
    s.sync().await;
    assert_eq!(*s.asked.lock().unwrap(), ["rhea", "wanda", "Alice"]);
}

/// The people of the list are tried until one is answered for with a standing:
/// programs and names nobody has any more say nothing, however many come
/// first.
#[tokio::test]
async fn the_list_is_tried_past_names_that_say_nothing() {
    let mut s = Syncs::of(two("wanda"), &[7]);
    let first = ["1a[bot]", "2a[bot]", "3a[bot]", "4a", "5a", "6a"];
    s.allowed.extend(first.map(str::to_owned));
    s.say(&[("rhea", Fault::Unreachable)]);
    s.sync().await;
    // No program is asked about, and none after the first that has one.
    let asked = std::mem::take(&mut *s.asked.lock().unwrap());
    assert_eq!(asked.len(), 5, "{asked:?}");
    assert!(asked.iter().all(|l| !l.ends_with("[bot]")), "{asked:?}");
    let (are, epics) = s.over(HOUR + 600).await;
    assert_eq!((are, epics.unknown), (vec![], BTreeSet::new()));
    // In an outage three failures are enough.
    s.say(&[("*", Fault::Unreachable)]);
    s.asked.lock().unwrap().clear();
    s.sync().await;
    assert_eq!(s.asked.lock().unwrap().len(), 4);
}

/// A sync that had to ask about accounts that are not there alone, and had
/// its answers, starts no wait anew: with many of them the hour still ends.
#[tokio::test]
async fn many_accounts_that_are_not_there_hold_up_no_wait() {
    let gone = |w: World, n: u64| w.ticket(n, |t| t.author(&format!("gone{n}")).mark(Mark::Epic));
    let items: Vec<u64> = [7, 17].into_iter().chain(100..168).collect();
    let mut s = Syncs::of((100..168).fold(two("wanda"), gone), &items);
    s.say(&[("rhea", Fault::Unreachable)]);
    let (are, epics) = s.over(3 * HOUR).await;
    assert_eq!((are, epics.unknown), (vec![17], BTreeSet::new()));

    // Nor do they end one while no standing is answered.
    let mut s = Syncs::of((100..168).fold(two("wanda"), gone), &items);
    s.say(&[("standing", Fault::Unreachable)]);
    let (are, epics) = s.over(12 * HOUR).await;
    assert_eq!((are, epics.unknown), (vec![7, 17], [7, 17].into()));
}

/// That an account is not there is no answer for those that are, though one
/// or another such is asked about at every sync.
#[tokio::test]
async fn an_account_that_is_not_there_is_no_sign_of_answers() {
    let gone = |w: World, n: u64| w.ticket(n, |t| t.author(&format!("gone{n}")).mark(Mark::Epic));
    let mut s = Syncs::of((20..23).fold(two("wanda"), gone), &[7, 17, 20, 21, 22]);
    s.say(&[("standing", Fault::Unreachable)]);
    let later = s.items.split_off(2);
    for item in later {
        s.items.push(item);
        s.sync().await;
    }
    let (are, epics) = s.over(3 * HOUR).await;
    assert_eq!((are, epics.unknown), (vec![7, 17], [7, 17].into()));
}

/// While the code host answers for nobody, or its budget is spent, no hour
/// runs: a day of it leaves an epic not known and an epic still, and it goes
/// on when the answers come again.
#[tokio::test]
async fn an_outage_makes_no_epic_a_no() {
    let spent = Fault::Spent {
        pool: Pool::Calls,
        until: At::new(T + 90 * HOUR),
    };
    for (whom, fault) in [
        ("*", Fault::Unreachable),
        ("*", spent),
        ("standing", Fault::Unreachable),
    ] {
        // A name with no account is answered about in no outage of the rest.
        let mut s = Syncs::of(
            two("wanda").ticket(18, |t| t.author("nobody").mark(Mark::Epic)),
            &[7, 17, 18],
        );
        assert_eq!(s.sync().await.0, [17]);
        // rhea is not answered for, for a while before it.
        s.say(&[("rhea", Fault::Unreachable)]);
        s.over(HOUR / 2).await;
        s.say(&[(whom, fault)]);
        let (are, epics) = s.over(24 * HOUR).await;
        assert!(are.contains(&7) && are.contains(&17), "{are:?}");
        assert!(epics.unknown.is_superset(&[7, 17].into()), "{epics:?}");
        s.say(&[("rhea", Fault::Unreachable)]);
        let (are, epics) = s.sync().await;
        assert_eq!((are, epics.unknown), (vec![7, 17], [7].into()));
        assert_eq!(s.over(HOUR).await.0, [17]);
    }
    // One answer before the budget is spent is no answer for the rest.
    let mut s = Syncs::of(
        two("adam").with_account("adam", AccountKind::Person, Standing::Write),
        &[7, 17],
    );
    s.say(&[("rhea", spent)]);
    let (are, epics) = s.over(3 * HOUR).await;
    assert_eq!((are, epics.unknown), (vec![7, 17], [7].into()));
}

/// A login the code host refuses as none is a no for a text at once. Its
/// hold counts as before.
#[tokio::test]
async fn a_login_that_is_refused_writes_no_epic() {
    let mut s = Syncs::of(two("wanda"), &[7, 17]);
    s.say(&[("rhea", Fault::Refused(Refusal::Invalid))]);
    let (are, epics) = s.sync().await;
    assert_eq!((are, epics.unknown), (vec![17], BTreeSet::new()));
    assert!(epics.said[&7].contains("rhea"));
    let judged = judge(&s.q, &s.items, &allowed(), s.now).await;
    assert!(!judged.strangers.contains("rhea") && !judged.counted.contains("rhea"));
}

/// The author of a comment that names the parts is waited for as the
/// ticket's own is, and no longer.
#[tokio::test]
async fn a_comment_of_who_is_not_known_is_waited_for_an_hour() {
    let m = vec![blocked(&world(), &[1, 2])];
    let w = filed("wanda", "Export", |t| {
        t.mark(Mark::Epic).comment_marked("rhea", "x", m)
    });
    let mut s = Syncs::of(w, &[7]);
    s.say(&[("rhea", Fault::Unreachable)]);
    let (are, epics) = s.sync().await;
    assert_eq!((are, epics.unknown), (vec![7], [7].into()));
    let (are, epics) = s.over(HOUR + 600).await;
    assert_eq!((are, epics.unknown), (vec![7], BTreeSet::new()));
    assert!(epics.said[&7].contains("does not say whether rhea may"));
}

/// An answer counts for its hour though a later ask gets none, and its own
/// time ends it. Whose hold counts is read of the last five minutes alone.
#[tokio::test]
async fn an_ask_that_fails_wipes_no_answer() {
    let mut s = Syncs::of(two("wanda"), &[7, 17]);
    s.sync().await;
    s.say(&[("*", Fault::Unreachable)]);
    let (are, epics) = s.over(HOUR - 240).await;
    assert_eq!((are, epics.unknown), (vec![17], BTreeSet::new()));
    let judged = judge(&s.q, &s.items, &allowed(), s.now).await;
    assert!(judged.strangers.is_empty() && judged.counted.is_empty());
    let (are, epics) = s.over(480).await;
    assert_eq!((are, epics.unknown), (vec![7, 17], [7, 17].into()));
}
