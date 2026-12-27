//! The ports' laws of the board, the joined reads, run against a component
//! in its two shapes: the probe that serves the world's `board` resource
//! from the ports' fakes, and the probe whose `board.open` answers
//! `refused(unsupported)`, which leaves the board to the host: the shim
//! then answers with the ports' `Join` over the adapter's tickets,
//! blueprints and code host handles for the same actor and caller, and the
//! host's links (10.2). Each law is the one `console/ports/tests/laws.rs`
//! runs on the fake, unchanged, with its fixtures, on both shapes; where
//! the ports' laws say the answers must agree, the two shapes answer alike,
//! and as the fake's own board answers.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use crate::probe::board::{List, Over};
use crate::probe::{self, Lie};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter.board");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn b(n: u32) -> Bound {
    Bound::new(n).unwrap()
}

fn n32(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn n(x: u64) -> NonZeroU64 {
    NonZeroU64::new(x).unwrap()
}

fn cn(x: u64) -> ChangeNo {
    ChangeNo::new(x).unwrap()
}

/// What the board's `open` answers where the probe leaves the board to
/// the host.
const LEFT: Outcome = Outcome::Refused(Refusal::Unsupported);

/// Each law that reads an item runs in both setups.
fn both() -> [World; 2] {
    [World::same_item(), World::split()]
}

/// The blueprint and change numbers of the world's first item.
fn firsts(w: &World) -> (u64, u64) {
    match w.key(1) {
        TicketKey::Number(_) => (1, 50),
        TicketKey::Key(_) => (101, 501),
    }
}

type Adapter = tehas_adapter_api::Adapter<probe::Host>;

/// The two shapes of the component: the one that serves the board, and the
/// one whose `board.open` leaves it to the host's `Join`.
fn shapes() -> [(&'static str, Lie); 2] {
    [
        ("served", Lie::None),
        ("left to the host", Lie::Board(LEFT)),
    ]
}

/// An adapter through the probe over the fake of `w`, the host's links the
/// world's, as the store records them.
fn adapter(w: &World, lie: Lie) -> Adapter {
    probe::linked(FakeSite::new(w), lie, Arc::new(w.clone()))
}

/// A board through the probe over the fake of `w`, as `by`.
fn board(w: &World, by: &Actor, lie: Lie) -> (Adapter, Box<dyn Board + Send>) {
    let a = adapter(w, lie);
    let h = a.board(by, C).unwrap();
    (a, h)
}

#[test]
fn board_as_blockers_name_each_number() {
    let at = At::new(5);
    let w = World::same_item()
        .ticket(1, |t| t.title("open"))
        .ticket(2, |t| t.title("closed").closed(CloseReason::Done))
        .change(50, "a", |c| c.title("open change"))
        .change(51, "b", |c| {
            c.title("merged").state(ChangeState::Merged {
                at,
                by: None,
                commit: None,
            })
        })
        .change(52, "c", |c| {
            c.title("closed change").state(ChangeState::Closed { at })
        });
    let ticket = |x: u64, s| {
        Ok(Blocker::new(
            Ref::Here(Item::Ticket(TicketKey::Number(n(x)))),
            s,
        ))
    };
    let change = |x: u64, s| Ok(Blocker::new(Ref::Here(Item::Change(cn(x))), s));
    let want = [
        (n(2), ticket(2, BlockerState::Closed)),
        (n(50), change(50, BlockerState::Open)),
        (n(1), ticket(1, BlockerState::Open)),
        (n(51), change(51, BlockerState::Merged)),
        (n(999), Err(Outcome::NotFound)),
        (n(52), change(52, BlockerState::Closed)),
        (n(1), ticket(1, BlockerState::Open)),
    ];
    for (shape, lie) in shapes() {
        let (_a, mut h) = board(&w, &full(), lie);
        if let Err(e) = laws::board::as_blockers_name_each_number(h.as_mut(), &want) {
            panic!("{shape}: {}: {}", e.law, e.what);
        }
        let wrong = laws::board::as_blockers_name_each_number(
            h.as_mut(),
            &[(n(1), ticket(1, BlockerState::Closed))],
        );
        assert!(wrong.is_err(), "{shape}: a wrong state passed");
    }
}

/// Where numbers name no ticket (a split setup), each is
/// `Refused(Unsupported)`, served or left to the host alike.
#[test]
fn board_as_blockers_is_unsupported_where_numbers_name_no_ticket() {
    let w = World::split().ticket(1, |t| t.title("open"));
    for (shape, lie) in shapes() {
        let (_a, mut h) = board(&w, &full(), lie);
        assert_eq!(h.as_blockers(&[n(1)]), vec![(n(1), Err(LEFT))], "{shape}");
    }
}

#[test]
fn board_one_item_fails_alone() {
    for w in both() {
        let at = w.now();
        let w = w
            .ticket(1, |t| t.title("small"))
            .ticket(2, |t| t.title("big").events(5, at))
            .ticket(3, |t| t.title("small too").events(2, at));
        let ask = {
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.history = Some(Window::Whole(b(3)));
            ask
        };
        for (shape, lie) in shapes() {
            let (_a, mut h) = board(&w, &full(), lie);
            if let Err(e) = laws::board::one_item_fails_alone(h.as_mut(), &ask, b(50), &w.key(2)) {
                panic!("{shape}: {}: {}", e.law, e.what);
            }
        }
    }
}

#[test]
fn board_a_window_per_kind_cuts_no_other() {
    for w in both() {
        let at = w.now();
        let w = w.ticket(1, |t| {
            t.title("busy")
                .events(8, at)
                .event(
                    Happened::Retitled {
                        from: "a".into(),
                        to: "b".into(),
                    },
                    Some("alice"),
                    Some(At::new(at.secs() + 3)),
                )
                .act(Act::Approve, "alice")
        });
        let ask = {
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.history = Some(Window::Last(n32(2)));
            ask.history_by_kind = vec![
                (HappenedKind::Marked, Window::Whole(b(50))),
                (HappenedKind::Unmarked, Window::Last(n32(1))),
                (HappenedKind::Retitled, Window::Whole(b(50))),
                (HappenedKind::Marked, Window::Last(n32(1))),
            ];
            ask
        };
        for (shape, lie) in shapes() {
            let a = adapter(&w, lie);
            let mut h = a.board(&full(), C).unwrap();
            let mut t = a.tickets(&full(), C).unwrap();
            if let Err(e) = laws::board::a_window_per_kind_cuts_no_other(
                h.as_mut(),
                t.as_mut(),
                &w.key(1),
                &ask,
            ) {
                panic!("{shape}: {}: {}", e.law, e.what);
            }
            let item = h.work_item(&w.key(1), &ask).unwrap();
            let marked = item
                .ticket
                .history
                .items
                .iter()
                .filter(|e| e.what.kind() == HappenedKind::Marked)
                .count();
            // Four of the turns and the approval: none cut by the busy kind.
            assert_eq!(marked, 5, "{shape}");
            assert!(item.ticket.history.more, "{shape}");
        }
    }
}

/// A world of every part a joined read gives: an open ticket linked to a
/// blueprint with notes and comments, an open and a merged change closing
/// it, a closed ticket, and a target holding both tickets.
fn joined(w: World) -> World {
    let (bp, ch) = firsts(&w);
    let at = w.now();
    let w = w
        .target("t1", "the first target", None)
        .ticket(1, |t| t.title("open").target("t1").events(3, at))
        .ticket(2, |t| {
            t.title("closed").target("t1").closed(CloseReason::Done)
        })
        .ticket(3, |t| t.title("another"))
        .blueprint(bp, |b| b.title("plan").body("Do it."))
        .change(ch, "work", |c| c.title("open change").closes(bp))
        .change(ch + 1, "done", |c| {
            c.title("merged change")
                .closes(bp)
                .state(ChangeState::Merged {
                    at,
                    by: None,
                    commit: None,
                })
        });
    let w = match w.key(1) {
        TicketKey::Number(_) => w,
        TicketKey::Key(_) => w.link(1, bp),
    };
    w.advance(10);
    w
}

fn every_ask() -> BoardAsk {
    let mut ask = BoardAsk::new(Depth::All);
    ask.changes = Some((ChangeStates::All, Window::Whole(b(50))));
    ask
}

fn change_ask() -> ChangeAsk {
    ChangeAsk {
        filter: ChangeFilter::default(),
        files: Some(b(50)),
        closing: true,
        siblings: Some(b(50)),
        activity: Some(Window::Whole(b(50))),
    }
}

/// What a board answers to each joined read of the `joined` world.
type Answers = (
    Got<OpenWork>,
    Got<WorkItem>,
    Got<Whole<(TicketKey, Got<WorkItem>)>>,
    Got<Whole<(TicketKey, Got<WorkItem>)>>,
    Got<Whole<ChangeItem>>,
    Vec<(NonZeroU64, Got<Blocker>)>,
);

fn answers(h: &mut dyn Board, w: &World) -> Answers {
    let ask = every_ask();
    (
        h.open_work(&ask, b(50)),
        h.work_item(&w.key(1), &ask),
        h.closed_work(&ask, At::new(0), b(50)),
        h.target_work(&ask, &TargetId::new("t1"), b(50)),
        h.open_changes(&change_ask(), b(50)),
        h.as_blockers(&[n(1), n(2), n(999)]),
    )
}

/// The served board and the one left to the host answer each joined read
/// as the fake's own board does, each ticket's author standing and all:
/// nothing is lost through the component, and the host's `Join` reads the
/// same items over the other handles.
#[test]
fn the_board_left_to_the_host_answers_as_the_served_one() {
    for w in both() {
        let w = joined(w);
        let site = FakeSite::new(&w);
        let mut direct = site.board(&full(), C).unwrap();
        let want = answers(direct.as_mut(), &w);
        let work = want.0.as_ref().unwrap();
        assert_eq!(work.items.items().len(), 2, "the open tickets");
        let item = want.1.as_ref().unwrap();
        assert_eq!(item.blueprints.len(), 1, "the linked blueprint");
        assert_eq!(item.changes.items.len(), 2, "the changes that close it");
        assert_eq!(
            want.2.as_ref().unwrap().items().len(),
            1,
            "the closed ticket"
        );
        assert_eq!(want.3.as_ref().unwrap().items().len(), 2, "the target's");
        assert_eq!(want.4.as_ref().unwrap().items().len(), 1, "the open change");
        if let Ok(o) = &want.0 {
            filled(&o.items, "the open tickets");
        }
        assert!(
            want.1
                .as_ref()
                .map_or(true, |i| i.ticket.digest.author_relation.is_some()),
            "the joined item has no standing"
        );
        for (l, what) in [
            (&want.2, "the closed tickets"),
            (&want.3, "the target's tickets"),
        ] {
            if let Ok(l) = l {
                filled(l, what);
            }
        }
        for (shape, lie) in shapes() {
            let (_a, mut h) = board(&w, &full(), lie);
            assert!(answers(h.as_mut(), &w) == want, "{shape}");
        }
    }
}

/// Left to the host, the board is the `Join` over the tickets, blueprints
/// and code host handles the adapter opens for the same actor and caller:
/// each read is sent as that actor and metered under that caller.
#[test]
fn the_board_left_to_the_host_joins_handles_of_the_same_actor_and_caller() {
    const JOINED: Caller = Caller::new("test.adapter.joined");
    let by = Actor::Ours(Scope::Cycle);
    for w in both() {
        let w = joined(w);
        let site = FakeSite::new(&w);
        let a = probe::linked(site.clone(), Lie::Board(LEFT), Arc::new(w.clone()));
        let mut h = a.board(&by, JOINED).unwrap();
        let sent = w.sent();
        let item = h.work_item(&w.key(1), &every_ask()).unwrap();
        assert_eq!(item.changes.items.len(), 2);
        assert!(w.sent() > sent, "the join read the site");
        assert_eq!(w.sent_by(&by), w.sent() - sent, "every read as the cycle");
        let rows = site.meter();
        assert!(!rows.is_empty(), "the reads are metered");
        for r in &rows {
            assert_eq!(r.caller, JOINED, "{r:?}");
        }
        let ports: Vec<PortName> = rows.iter().map(|r| r.port).collect();
        for port in [PortName::Tickets, PortName::Blueprints, PortName::CodeHost] {
            assert!(ports.contains(&port), "{port:?} in {ports:?}");
        }
        assert!(
            !ports.contains(&PortName::Board),
            "the site's own board was asked: {ports:?}"
        );
    }
}

/// Any other answer of the board's `open` is passed on, never joined: the
/// host's `Join` answers only where the adapter leaves the board to it.
#[test]
fn a_board_open_that_answers_otherwise_is_passed_on() {
    let w = joined(World::same_item());
    for o in [
        Outcome::Forbidden,
        Outcome::SignedOut,
        Outcome::NotFound,
        Outcome::Refused(Refusal::Invalid),
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        },
    ] {
        let a = adapter(&w, Lie::Board(o.clone()));
        assert_eq!(a.board(&full(), C).map(drop).unwrap_err(), o);
    }
    let a = adapter(&w, Lie::TrapOpen);
    assert_eq!(
        a.board(&full(), C).map(drop).unwrap_err(),
        tehas_adapter_api::shim::TRAPPED
    );
}

/// Each board read that traps is the port's failure, each number of
/// `as_blockers` alone, and the traps are counted under the board port.
#[test]
fn a_trap_through_the_board_is_the_ports_failure() {
    let trapped = tehas_adapter_api::shim::TRAPPED;
    let w = joined(World::same_item());
    let (_a, mut h) = board(&w, &full(), Lie::Trap);
    let t = Err(trapped.clone());
    let ask = every_ask();
    assert_eq!(h.open_work(&ask, b(50)).map(drop), t);
    assert_eq!(h.work_item(&w.key(1), &ask).map(drop), t);
    assert_eq!(h.closed_work(&ask, At::new(0), b(50)).map(drop), t);
    assert_eq!(
        h.target_work(&ask, &TargetId::new("t1"), b(50)).map(drop),
        t
    );
    assert_eq!(h.open_changes(&change_ask(), b(50)).map(drop), t);
    assert_eq!(
        h.as_blockers(&[n(1), n(2)]),
        vec![(n(1), Err(trapped.clone())), (n(2), Err(trapped.clone()))]
    );
    let mut own = Report::new(PortName::Board, trapped);
    own.calls = 6;
    assert_eq!(h.take_reports().unwrap(), vec![own]);
    assert_eq!(h.take_reports().unwrap(), vec![], "a report is taken once");
}

/// The served board's reports are the site's board's, each kind once with
/// its count, and taken once.
#[test]
fn the_boards_reports_are_the_sites() {
    let w = joined(World::same_item());
    let site = FakeSite::new(&w);
    let mut direct = site.board(&full(), C).unwrap();
    direct
        .work_item(&TicketKey::Number(n(999)), &every_ask())
        .ok();
    let want = direct.take_reports().unwrap();
    assert!(!want.is_empty(), "the fake reports the read it refused");
    for (shape, lie) in shapes() {
        let (_a, mut h) = board(&w, &full(), lie);
        h.work_item(&TicketKey::Number(n(999)), &every_ask()).ok();
        assert_eq!(h.take_reports().unwrap(), want, "{shape}");
        assert_eq!(h.take_reports().unwrap(), vec![], "{shape}: taken once");
    }
}

/// A list answer past the bound asked is `Unread(Cut)`: the component that
/// answers each item twice is held to the bound, for each joined list.
#[test]
fn a_board_list_past_its_bound_is_cut() {
    let cut = Err(Outcome::Unread(Unread::Cut));
    let w = joined(World::same_item());
    let ask = every_ask();
    let (_a, mut h) = board(&w, &full(), Lie::Twice);
    assert_eq!(h.open_work(&ask, b(2)).map(drop), cut);
    assert_eq!(h.closed_work(&ask, At::new(0), b(1)).map(drop), cut);
    assert_eq!(
        h.target_work(&ask, &TargetId::new("t1"), b(2)).map(drop),
        cut
    );
    assert_eq!(h.open_changes(&change_ask(), b(1)).map(drop), cut);
    // Asked for twice as many, each answer holds each item twice.
    let (_a, mut h) = board(&w, &full(), Lie::Twice);
    assert_eq!(
        h.open_work(&ask, b(4)).map(|o| o.items.items().len()),
        Ok(4)
    );
    assert_eq!(
        h.closed_work(&ask, At::new(0), b(2))
            .map(|l| l.items().len()),
        Ok(2)
    );
    assert_eq!(
        h.open_changes(&change_ask(), b(2)).map(|l| l.items().len()),
        Ok(2)
    );
}

/// The factory's account at read scope reads and writes nothing, through
/// the component: its board read handle is made, served or left to the
/// host, and every write handle is `Forbidden`. A board whose `open` the
/// component refuses otherwise breaks the law.
#[test]
fn scopes_read_scope_fetches_and_writes_nothing() {
    for w in both() {
        let at = w.head("main").unwrap();
        let w = w.tag("v2.0.0", &at).release("v2.0.0", &[]);
        for (shape, lie) in shapes() {
            let a = adapter(&w, lie);
            let wrote = w.wrote().len();
            if let Err(e) = laws::scopes::read_scope_fetches_and_writes_nothing(&a, C) {
                panic!("{shape}: {}: {}", e.law, e.what);
            }
            assert_eq!(w.wrote().len(), wrote, "{shape}");
        }
        let a = adapter(&w, Lie::Board(Outcome::Forbidden));
        let e = laws::scopes::read_scope_fetches_and_writes_nothing(&a, C).unwrap_err();
        assert_eq!(e.law, "scopes::read_scope_fetches_and_writes_nothing");
    }
}

/// A world whose second ticket holds a list of every kind a work item
/// gives, notes, comments, history of more than one kind and changes,
/// beside two small open tickets that hold a little of each, a closed
/// ticket with notes, and changes whose files, siblings and activity a
/// change item gives.
fn windows(w: World) -> World {
    let (bp, ch) = firsts(&w);
    let at = w.now();
    let retitled = Happened::Retitled {
        from: "a".into(),
        to: "b".into(),
    };
    let w = w
        .target("t1", "the first target", None)
        .ticket(1, |t| {
            t.title("small")
                .target("t1")
                .comment("alice", "one")
                .events(2, at)
        })
        .ticket(2, |t| {
            t.title("busy")
                .target("t1")
                .comment("alice", "one")
                .comment("bob", "two")
                .events(4, at)
                .event(retitled, Some("alice"), Some(At::new(at.secs() + 5)))
        })
        .ticket(3, |t| {
            t.title("small too")
                .target("t1")
                .comment("bob", "three")
                .events(2, at)
        })
        .ticket(4, |t| {
            t.title("closed")
                .comment("alice", "one")
                .comment("bob", "two")
                .events(2, at)
                .closed(CloseReason::Done)
        })
        .blueprint(bp, |b| b.title("first"))
        .blueprint(bp + 1, |b| b.title("plan").comment("carol", "a comment"))
        .blueprint(bp + 2, |b| b.title("third"))
        .change(ch, "work", |c| {
            c.title("open")
                .closes(bp + 1)
                .file("a.rs", 1, 0)
                .file("b.rs", 2, 1)
                .event("alice", ChangeHappened::Pushed)
                .event("bob", ChangeHappened::Commented)
        })
        .change(ch + 1, "more", |c| c.title("open too").closes(bp + 1))
        .change(ch + 2, "done", |c| {
            c.title("merged").closes(bp + 1).state(ChangeState::Merged {
                at,
                by: None,
                commit: None,
            })
        })
        .change(ch + 3, "small", |c| {
            c.title("small").closes(bp + 2).file("c.rs", 1, 0)
        });
    let w = match w.key(1) {
        TicketKey::Number(_) => w,
        TicketKey::Key(_) => w.link(1, bp).link(2, bp + 1).link(3, bp + 2),
    };
    w.advance(10);
    w
}

/// What a board answers to each per item read of the `windows` world.
type PerItem = [Got<Whole<(TicketKey, Got<WorkItem>)>>; 4];

fn per_item(h: &mut dyn Board, w: &World, ask: &BoardAsk) -> PerItem {
    let one = |i: Got<WorkItem>, n: u64| Ok(Whole::new(vec![(w.key(n), i)]));
    [
        h.open_work(ask, b(50)).map(|o| o.items),
        h.closed_work(ask, At::new(0), b(50)),
        h.target_work(ask, &TargetId::new("t1"), b(50)),
        one(h.work_item(&w.key(2), ask), 2).and_then(|two| {
            let mut all = two.into_items();
            all.extend(one(h.work_item(&w.key(4), ask), 4)?.into_items());
            Ok(Whole::new(all))
        }),
    ]
}

/// Each answer of the fake's own board must carry its ticket's author
/// standing: the world gives every ticket an author, so the fill is
/// there to cross. The whole comparisons beside these assertions then
/// hold each shape to the fake's own answer entire, standing and all.
fn filled(list: &Whole<(TicketKey, Got<WorkItem>)>, what: &str) {
    for (k, i) in list.items() {
        assert!(
            i.as_ref()
                .map_or(true, |i| i.ticket.digest.author_relation.is_some()),
            "{what}: {k:?} the fake left the standing out"
        );
    }
}

/// Each per item read of the world answers with every standing filled.
fn filled_per(want: &PerItem, what: &str) {
    for l in want.iter().flatten() {
        filled(l, what);
    }
}

/// A list of a work item, as long as it is.
fn list_len(i: &WorkItem, list: List) -> usize {
    match list {
        List::Notes => i.notes.items.len(),
        List::Comments => i.blueprints.iter().map(|b| b.comments.items.len()).sum(),
        List::History => i.ticket.history.items.len(),
        List::Changes => i.changes.items.len(),
        List::Files | List::Siblings | List::Activity | List::Closing => 0,
    }
}

/// The item of `want` that `key` names, in the first read that holds it.
fn item_of<'a>(want: &'a PerItem, key: &TicketKey) -> &'a WorkItem {
    want.iter()
        .filter_map(|l| l.as_ref().ok())
        .flat_map(|l| l.items())
        .find(|(k, _)| k == key)
        .and_then(|(_, i)| i.as_ref().ok())
        .unwrap_or_else(|| panic!("{key:?} is read whole"))
}

/// Through the component, both shapes, each per item read asked `ask`
/// passes whole as the fake's own board answers it; the served board that
/// answers ticket `n` as `over` says has that item `Unread(Cut)` in each
/// read that holds it, if `cut`, and every other item whole, as the fake
/// answers it, each ticket's author standing and all; the fake's own
/// fill is asserted before the comparison.
/// Not `cut`, the lie passes: ticket `n` is answered as told.
fn held(w: &World, ask: &BoardAsk, n: u64, over: Over, cut: bool, what: &str) {
    let key = w.key(n);
    let site = FakeSite::new(w);
    let mut direct = site.board(&full(), C).unwrap();
    let want = per_item(direct.as_mut(), w, ask);
    filled_per(&want, what);
    for (shape, lie) in shapes() {
        let (_a, mut h) = board(w, &full(), lie);
        assert!(
            per_item(h.as_mut(), w, ask) == want,
            "{what}: {shape}: within its window"
        );
    }
    if let Over::Twice(list) | Over::More(list) = over {
        assert!(
            list_len(item_of(&want, &key), list) > 0,
            "{what}: the world gives {list:?} nothing"
        );
    }
    let (_a, mut h) = board(w, &full(), Lie::Item(Item::Ticket(key.clone()), over));
    let got = per_item(h.as_mut(), w, ask);
    let mut seen = 0;
    for (read, (got, want)) in got.iter().zip(&want).enumerate() {
        let got = got
            .as_ref()
            .unwrap_or_else(|o| panic!("{what}: read {read}: {o:?}"));
        let want = want.as_ref().unwrap();
        assert_eq!(got.items().len(), want.items().len(), "{what}: read {read}");
        for ((k, item), (_, whole)) in got.items().iter().zip(want.items()) {
            if *k != key {
                assert!(item == whole, "{what}: read {read}: {k:?} is not whole");
                continue;
            }
            seen += 1;
            match cut {
                true => assert_eq!(
                    item.as_ref().map(drop),
                    Err(&Outcome::Unread(Unread::Cut)),
                    "{what}: read {read}"
                ),
                false => assert!(item.is_ok(), "{what}: read {read}: {item:?}"),
            }
        }
    }
    assert!(seen >= 2, "{what}: {key:?} read {seen} times");
}

fn cut_alone(w: &World, ask: &BoardAsk, n: u64, over: Over, what: &str) {
    held(w, ask, n, over, true, what);
}

fn passes(w: &World, ask: &BoardAsk, n: u64, over: Over, what: &str) {
    held(w, ask, n, over, false, what);
}

/// The ticket's own list of `list` read with `Depth::All`, how long.
fn all_of(w: &World, n: u64, list: List) -> u32 {
    let site = FakeSite::new(w);
    let mut ask = BoardAsk::new(Depth::All);
    ask.changes = Some((ChangeStates::All, Window::Whole(b(50))));
    let item = site
        .board(&full(), C)
        .unwrap()
        .work_item(&w.key(n), &ask)
        .unwrap();
    u32::try_from(list_len(&item, list)).unwrap()
}

/// A work item's notes, and its blueprints' comments, held to the depth:
/// one past it, or one read whole that says more wait, is that item cut
/// alone; within it, the item passes whole.
#[test]
fn board_notes_past_the_depth_cut_the_item_alone() {
    for w in both() {
        let w = windows(w);
        let split = matches!(w.key(1), TicketKey::Key(_));
        let mut tried = 0;
        for n in [2, 4] {
            for list in [List::Notes, List::Comments] {
                let k = all_of(&w, n, list);
                if k == 0 {
                    continue;
                }
                tried += 1;
                let what = format!("{list:?} of {n}, split {split}");
                let depth = |notes| {
                    let mut ask = BoardAsk::new(Depth::Last { notes: n32(notes) });
                    ask.history = Some(Window::Whole(b(50)));
                    ask.changes = Some((ChangeStates::All, Window::Whole(b(50))));
                    ask
                };
                cut_alone(&w, &depth(k), n, Over::Twice(list), &what);
                passes(&w, &depth(2 * k), n, Over::Twice(list), &what);
                passes(&w, &depth(k), n, Over::More(list), &what);
                let mut all = BoardAsk::new(Depth::All);
                all.changes = Some((ChangeStates::All, Window::Whole(b(50))));
                cut_alone(&w, &all, n, Over::More(list), &what);
            }
        }
        // The comments of the second ticket in both setups, its notes and
        // the closed ticket's where they are notes apart.
        assert_eq!(tried, if split { 3 } else { 2 }, "split {split}");
    }
}

/// A ticket's history held to the history window, or the depth's: one
/// past it, or one read whole that says more wait, is that item cut alone.
#[test]
fn board_history_past_its_window_cuts_the_item_alone() {
    for w in both() {
        let w = windows(w);
        let k = all_of(&w, 2, List::History);
        let over = Over::Twice(List::History);
        let more = Over::More(List::History);
        let window = |win| {
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.history = Some(win);
            ask
        };
        cut_alone(&w, &window(Window::Whole(b(k))), 2, over, "whole");
        cut_alone(&w, &window(Window::Whole(b(k))), 2, more, "whole, more");
        passes(
            &w,
            &window(Window::Whole(b(2 * k))),
            2,
            over,
            "whole, twice",
        );
        cut_alone(&w, &window(Window::Last(n32(k))), 2, over, "last");
        passes(&w, &window(Window::Last(n32(k))), 2, more, "last, more");
        let depth = BoardAsk::new(Depth::Last { notes: n32(k) });
        cut_alone(&w, &depth, 2, over, "the depth's");
        cut_alone(
            &w,
            &BoardAsk::new(Depth::All),
            2,
            more,
            "the depth's, whole",
        );
    }
}

/// Each kind's window holds the history: a kind past its own window, an
/// event of a kind the ask names no window for, or more said where every
/// window was read whole, is that item cut alone.
#[test]
fn board_a_kinds_window_past_it_cuts_the_item_alone() {
    for w in both() {
        let w = windows(w);
        let by_kind = |kinds: Vec<(HappenedKind, Window)>| {
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.history_by_kind = kinds;
            ask
        };
        let over = Over::Twice(List::History);
        let more = Over::More(List::History);
        let marked = |win| (HappenedKind::Marked, win);
        let retitled = |win| (HappenedKind::Retitled, win);
        let ask = by_kind(vec![
            marked(Window::Whole(b(2))),
            retitled(Window::Last(n32(1))),
        ]);
        cut_alone(&w, &ask, 2, over, "marks");
        passes(&w, &ask, 2, more, "a window of the last");
        let ask = by_kind(vec![
            marked(Window::Whole(b(4))),
            retitled(Window::Last(n32(1))),
        ]);
        cut_alone(&w, &ask, 2, over, "retitles");
        let ask = by_kind(vec![
            marked(Window::Whole(b(4))),
            retitled(Window::Whole(b(2))),
            marked(Window::Last(n32(1))),
        ]);
        passes(&w, &ask, 2, over, "each kind twice, a kind named again");
        cut_alone(&w, &ask, 2, more, "every window whole");
        let ask = by_kind(vec![marked(Window::Whole(b(50)))]);
        cut_alone(&w, &ask, 2, Over::Stray, "a kind not named");
    }
}

/// A work item's changes held to the changes window: past it, or read
/// whole and saying more wait, is that item cut alone. The open changes
/// past a `Window::Last` cut the item, as the fake's own board answers.
#[test]
fn board_changes_past_their_window_cut_the_item_alone() {
    for w in both() {
        let w = windows(w);
        let k = all_of(&w, 2, List::Changes);
        assert_eq!(k, 3, "two open changes and a merged one");
        let changes = |win| {
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.changes = Some((ChangeStates::All, win));
            ask
        };
        let over = Over::Twice(List::Changes);
        let more = Over::More(List::Changes);
        cut_alone(&w, &changes(Window::Whole(b(k))), 2, over, "whole");
        cut_alone(&w, &changes(Window::Whole(b(k))), 2, more, "whole, more");
        passes(
            &w,
            &changes(Window::Whole(b(2 * k))),
            2,
            over,
            "whole, twice",
        );
        cut_alone(&w, &changes(Window::Last(n32(k))), 2, over, "last");
        passes(&w, &changes(Window::Last(n32(k))), 2, more, "last, more");
        // One open change past the window: the item is cut by its site,
        // the others whole, through the component as the fake answers.
        let ask = changes(Window::Last(n32(1)));
        let site = FakeSite::new(&w);
        let want = per_item(site.board(&full(), C).unwrap().as_mut(), &w, &ask);
        filled_per(&want, "the whole item");
        assert_eq!(
            want[0].as_ref().unwrap().items()[1].1.as_ref().map(drop),
            Err(&Outcome::Unread(Unread::Cut))
        );
        assert!(want[0].as_ref().unwrap().items()[2].1.is_ok());
        for (shape, lie) in shapes() {
            let (_a, mut h) = board(&w, &full(), lie);
            assert!(per_item(h.as_mut(), &w, &ask) == want, "{shape}");
        }
    }
}

/// A ticket whose open changes alone are asked for has them whole or is
/// cut: an answer that gives some and says that more wait is that item cut
/// alone, in every read of the queue and in the read of one ticket. Handed
/// on as it came, it lets a cycle start on a ticket that an open change
/// nobody saw closes. Asked for every state, `more` stands: it tells of
/// ended changes left out.
#[test]
fn board_open_changes_that_say_more_wait_cut_the_item_alone() {
    for w in both() {
        let w = windows(w);
        let more = Over::More(List::Changes);
        for window in [Window::Last(n32(20)), Window::Whole(b(20))] {
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.changes = Some((ChangeStates::Open, window));
            cut_alone(&w, &ask, 2, more, "open alone, more");
        }
        let mut every = BoardAsk::new(Depth::Cut { notes: 0 });
        every.changes = Some((ChangeStates::All, Window::Last(n32(20))));
        passes(&w, &every, 2, more, "every state, more");
    }
}

/// The open changes of the `windows` world asked `ask`, through the
/// component, the host lying as `lie` says.
fn changes_of(w: &World, ask: &ChangeAsk, lie: Lie) -> Got<Whole<ChangeItem>> {
    let (_a, mut h) = board(w, &full(), lie);
    h.open_changes(ask, b(50))
}

/// A change item's files, siblings and activity held to the change ask,
/// the change itself counted among its siblings where it is open: one
/// change past it, or its activity read whole and saying more wait, cuts
/// the read, which has no answer per item; within it, the read passes.
#[test]
fn board_change_lists_past_the_ask_cut_the_read() {
    for w in both() {
        let w = windows(w);
        let (_, ch) = firsts(&w);
        let site = FakeSite::new(&w);
        let wide = change_ask();
        let all = site.board(&full(), C).unwrap().open_changes(&wide, b(50));
        let all = all.unwrap();
        let first = all
            .items()
            .iter()
            .find(|c| c.change.no == cn(ch))
            .expect("the open change");
        let files = u32::try_from(first.files.as_ref().unwrap().items().len()).unwrap();
        let siblings = u32::try_from(first.siblings.len()).unwrap();
        let activity = u32::try_from(first.activity.as_ref().unwrap().items.len()).unwrap();
        assert_eq!((files, siblings), (2, 1), "the world's");
        assert!(activity > 0, "the world's activity");
        let ask = |files, siblings, activity| ChangeAsk {
            filter: ChangeFilter::default(),
            files: Some(b(files)),
            closing: true,
            siblings: Some(b(siblings)),
            activity: Some(activity),
        };
        let exact = ask(files, siblings + 1, Window::Whole(b(activity)));
        let want = site.board(&full(), C).unwrap().open_changes(&exact, b(50));
        assert!(want.is_ok());
        for (shape, lie) in shapes() {
            assert!(
                changes_of(&w, &exact, lie) == want,
                "{shape}: within the ask"
            );
        }
        let lie = |over| Lie::Item(Item::Change(cn(ch)), over);
        let cut = Err(Outcome::Unread(Unread::Cut));
        let roomy = ask(2 * files, 2 * siblings + 1, Window::Whole(b(2 * activity)));
        for list in [List::Files, List::Siblings, List::Activity] {
            let over = Over::Twice(list);
            assert_eq!(changes_of(&w, &exact, lie(over)), cut, "{list:?}");
            let twice = changes_of(&w, &roomy, lie(over));
            assert!(twice.is_ok(), "{list:?}, twice as many asked: {twice:?}");
        }
        let more = lie(Over::More(List::Activity));
        assert_eq!(changes_of(&w, &exact, more.clone()), cut, "activity, more");
        let last = ask(files, siblings + 1, Window::Last(n32(activity)));
        let told = changes_of(&w, &last, more).unwrap();
        let told = told.items().iter().find(|c| c.change.no == cn(ch)).unwrap();
        assert!(told.activity.as_ref().unwrap().more, "activity, last");
    }
}

/// A change item's closing blueprints held to the ask: the ask's `closing`
/// flag is what asked means. Not asked, the honest read answers every
/// closing empty and passes, and a served board answering a closing list
/// cuts the read. Asked, the same answer passes whole.
#[test]
fn board_a_change_items_closing_not_asked_cuts_the_read() {
    for w in both() {
        let w = windows(w);
        let (_, ch) = firsts(&w);
        let site = FakeSite::new(&w);
        let not_asked = ChangeAsk {
            closing: false,
            ..change_ask()
        };
        let asked = change_ask();
        let want = site
            .board(&full(), C)
            .unwrap()
            .open_changes(&not_asked, b(50));
        let want_asked = site.board(&full(), C).unwrap().open_changes(&asked, b(50));
        assert!(want.is_ok() && want_asked.is_ok(), "the world reads");
        let whole = want_asked.as_ref().unwrap();
        assert!(
            whole
                .items()
                .iter()
                .find(|c| c.change.no == cn(ch))
                .is_some_and(|c| !c.closing.is_empty()),
            "the asked read names a closing list"
        );
        for (shape, lie) in shapes() {
            assert!(
                changes_of(&w, &not_asked, lie.clone()) == want,
                "{shape}: within the ask"
            );
            assert!(
                changes_of(&w, &asked, lie) == want_asked,
                "{shape}: the ask asks closing"
            );
        }
        for c in want.unwrap().items() {
            assert!(c.closing.is_empty(), "the ask names none");
        }
        let over = Lie::Item(Item::Change(cn(ch)), Over::Unasked(List::Closing));
        assert_eq!(
            changes_of(&w, &not_asked, over.clone()),
            Err(Outcome::Unread(Unread::Cut)),
            "a closing list where the ask names none"
        );
        assert!(
            changes_of(&w, &asked, over) == want_asked,
            "the same answer where the ask asks it"
        );
    }
}

/// Through the component, the served board that answers ticket `n` with a
/// link that does not read, its lists as `over` says: in each read that
/// holds it that item answers `want`, and every other item stays whole as
/// the fake answers it. The honest reads pass whole in both shapes.
fn broken_item(w: &World, ask: &BoardAsk, n: u64, over: Option<Over>, want: &Outcome, what: &str) {
    let key = w.key(n);
    let site = FakeSite::new(w);
    let mut direct = site.board(&full(), C).unwrap();
    let whole = per_item(direct.as_mut(), w, ask);
    filled_per(&whole, what);
    for (shape, lie) in shapes() {
        let (_a, mut h) = board(w, &full(), lie);
        assert!(
            per_item(h.as_mut(), w, ask) == whole,
            "{what}: {shape}: honest"
        );
    }
    let (_a, mut h) = board(w, &full(), Lie::Broken(Item::Ticket(key.clone()), over));
    let got = per_item(h.as_mut(), w, ask);
    let mut seen = 0;
    for (read, (got, whole)) in got.iter().zip(&whole).enumerate() {
        let got = got
            .as_ref()
            .unwrap_or_else(|o| panic!("{what}: read {read}: {o:?}"));
        let whole = whole.as_ref().unwrap();
        assert_eq!(
            got.items().len(),
            whole.items().len(),
            "{what}: read {read}"
        );
        for ((k, item), (_, answered)) in got.items().iter().zip(whole.items()) {
            if *k != key {
                assert!(item == answered, "{what}: read {read}: {k:?} is not whole");
                continue;
            }
            seen += 1;
            assert_eq!(item.as_ref().map(drop), Err(want), "{what}: read {read}");
        }
    }
    assert!(seen >= 2, "{what}: {key:?} read {seen} times");
}

/// An item past a window the ask names is `unread` of `cut` whether or not
/// it reads, and one within every window that does not read is `unread` of
/// `malformed`: both sides, for each per item read.
#[test]
fn board_an_unreadable_item_past_its_window_is_cut_and_within_it_malformed() {
    for w in both() {
        let w = windows(w);
        let cut = Outcome::Unread(Unread::Cut);
        let unreadable = Outcome::Unread(Unread::Malformed);
        let depth = |notes| {
            let mut ask = BoardAsk::new(Depth::Last { notes: n32(notes) });
            ask.history = Some(Window::Whole(b(50)));
            ask.changes = Some((ChangeStates::All, Window::Whole(b(50))));
            ask
        };
        for n in [2, 4] {
            for list in [List::Notes, List::Comments] {
                let k = all_of(&w, n, list);
                if k == 0 {
                    continue;
                }
                let what = format!("{list:?} of {n}");
                broken_item(
                    &w,
                    &depth(k),
                    n,
                    Some(Over::Twice(list)),
                    &cut,
                    &format!("{what}, past"),
                );
                broken_item(
                    &w,
                    &depth(2 * k),
                    n,
                    Some(Over::Twice(list)),
                    &unreadable,
                    &format!("{what}, within"),
                );
            }
        }
        // One more event, of a kind the ask names no window for: the item
        // is cut where the kind is named none, and malformed where the
        // windows of both its kinds hold it.
        let by_kind = |kinds: Vec<(HappenedKind, Window)>| {
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.history_by_kind = kinds;
            ask
        };
        let one_kind = by_kind(vec![(HappenedKind::Marked, Window::Whole(b(50)))]);
        broken_item(
            &w,
            &one_kind,
            2,
            Some(Over::Stray),
            &cut,
            "a kind not named",
        );
        let both_kinds = by_kind(vec![
            (HappenedKind::Marked, Window::Whole(b(50))),
            (HappenedKind::Retitled, Window::Whole(b(50))),
        ]);
        broken_item(
            &w,
            &both_kinds,
            2,
            Some(Over::Stray),
            &unreadable,
            "a kind named",
        );
    }
}

/// A change past the ask is judged before it is read: past the ask the
/// read is `unread` of `cut`, within every bound and unreadable it is
/// `unread` of `malformed`, and a list holding one change that does not
/// read and one past the ask answers `cut`, whichever of the two the
/// list holds first.
#[test]
fn board_an_unreadable_change_past_the_ask_is_cut_before_malformed() {
    for w in both() {
        let w = windows(w);
        let (_, ch) = firsts(&w);
        let cut = Err(Outcome::Unread(Unread::Cut));
        let unreadable = Err(Outcome::Unread(Unread::Malformed));
        let site = FakeSite::new(&w);
        let all = site
            .board(&full(), C)
            .unwrap()
            .open_changes(&change_ask(), b(50))
            .unwrap();
        let first = all
            .items()
            .iter()
            .find(|c| c.change.no == cn(ch))
            .expect("the open change");
        let files = u32::try_from(first.files.as_ref().unwrap().items().len()).unwrap();
        let siblings = u32::try_from(first.siblings.len()).unwrap();
        let activity = u32::try_from(first.activity.as_ref().unwrap().items.len()).unwrap();
        let ask = |files, siblings, activity| ChangeAsk {
            filter: ChangeFilter::default(),
            files: Some(b(files)),
            closing: true,
            siblings: Some(b(siblings)),
            activity: Some(Window::Whole(b(activity))),
        };
        let exact = ask(files, siblings + 1, activity);
        assert!(changes_of(&w, &exact, Lie::None).is_ok(), "the honest read");
        let over = Over::Twice(List::Files);
        assert_eq!(
            changes_of(&w, &exact, Lie::Broken(Item::Change(cn(ch)), Some(over))),
            cut,
            "unreadable and past"
        );
        let roomy = ask(2 * files, 2 * siblings + 1, 2 * activity);
        assert_eq!(
            changes_of(&w, &roomy, Lie::Broken(Item::Change(cn(ch)), Some(over))),
            unreadable,
            "unreadable and within"
        );
        assert_eq!(
            changes_of(&w, &exact, Lie::Broken(Item::Change(cn(ch)), None)),
            unreadable,
            "unreadable, within the bounds"
        );
        // The world serves the changes in number order, so the list
        // holds the lower number first. The world's second change holds
        // no files, so it goes past the ask through its activity.
        let unreadable_first = Lie::Two(
            Box::new(Lie::Broken(Item::Change(cn(ch)), None)),
            Box::new(Lie::Item(
                Item::Change(cn(ch + 1)),
                Over::More(List::Activity),
            )),
        );
        assert_eq!(
            changes_of(&w, &exact, unreadable_first),
            cut,
            "unreadable first, one past the ask later"
        );
        let past_first = Lie::Two(
            Box::new(Lie::Broken(Item::Change(cn(ch + 1)), None)),
            Box::new(Lie::Item(Item::Change(cn(ch)), Over::Twice(List::Files))),
        );
        assert_eq!(
            changes_of(&w, &exact, past_first),
            cut,
            "one past the ask first, one unreadable later"
        );
    }
}
