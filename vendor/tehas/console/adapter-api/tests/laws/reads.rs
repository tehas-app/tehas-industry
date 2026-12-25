//! The reads the world's minor 3.1.0 added to resources 3.0.0 had, under
//! the host: `parts-since`, `label-names`, `work-items` and `untold`. The
//! ports' laws hold of them through a component of 3.1.0, a long list goes
//! ten keys to a call, and a component of 3.0.0 is sent nothing of them.

use std::sync::Arc;

use crate::probe::{self, Entered, HostGives, Kind, Lie, MEMORY};
use tehas_adapter_api::shim::Adapter;
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter.reads");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn person() -> Actor {
    Actor::Person(PersonKey::new("p"))
}

#[track_caller]
fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

/// The adapter of `kind` over `site`, and the entries it is asked by.
fn over(site: impl Site + 'static, kind: Kind) -> (Adapter<probe::Host>, Entered) {
    lying(site, Lie::None, kind)
}

/// As [`over`], with `lie` in the component's answers.
fn lying(site: impl Site + 'static, lie: Lie, kind: Kind) -> (Adapter<probe::Host>, Entered) {
    let entered = Entered::default();
    let gives = HostGives {
        entered: entered.clone(),
        ..HostGives::new(Arc::new(SameItem))
    };
    let made = probe::made_linked(site, lie, Arc::default(), MEMORY, kind, gives);
    let adapter = made.expect("the component instantiates under this host");
    (adapter, entered)
}

/// The port methods entered since the last look.
fn asked(entered: &Entered) -> Vec<String> {
    let rows = std::mem::take(&mut *entered.lock().unwrap());
    rows.into_iter().filter_map(|(m, _)| m).collect()
}

/// Parent 1, its parts 2 to 24, the last two of them linked by an account
/// at a later time, and one epic with a history; ticket 3 closed.
fn world() -> World {
    let mut w = World::same_item()
        .ticket(1, |t| t.title("the parent").mark(Mark::Epic))
        .with_account("alice", AccountKind::Person, Standing::Write)
        .person("p", "alice");
    for n in 2..=24 {
        w = w.ticket(n, |t| t.title("a part"));
        w.advance(1);
        w.link_part(&w.key(1), &w.key(n), "alice");
    }
    let mut h = FakeSite::new(&w).ticket_writes(&full(), C).unwrap();
    h.close(&w.key(3), &CloseReason::Done).unwrap();
    w.project_label("two\nlines").project_label("won't fix")
}

fn keys(w: &World, ns: impl IntoIterator<Item = u64>) -> Vec<TicketKey> {
    ns.into_iter().map(|n| w.key(n)).collect()
}

fn ask() -> BoardAsk {
    BoardAsk::new(Depth::All)
}

#[test]
fn parts_since_goes_ten_keys_to_a_call_and_answers_as_the_site_does() {
    let w = world();
    let (adapter, entered) = over(FakeSite::new(&w), Kind::Forward);
    let mut h = adapter.tickets(&full(), C).unwrap();
    let mut all = keys(&w, 1..=24);
    all.push(w.key(77));
    let have = h.parts_since(&all);
    assert_eq!(asked(&entered), ["tickets.parts_since"; 3]);
    let mut direct = FakeSite::new(&w).tickets(&full(), C).unwrap();
    assert_eq!(have, direct.parts_since(&all));
    let since = have[23].1.as_ref().expect("the last part reads");
    assert_eq!(since.parent, Some(Ref::Here(w.key(1))));
    assert_eq!(since.since, Some(w.now()));
    assert!(since.by.is_some());
    ok(laws::parts::one_answer_for_each_key(
        h.as_mut(),
        &all[..3],
        &w.key(77),
    ));
}

#[test]
fn label_names_hold_every_label_and_are_held_to_the_bound() {
    let w = world();
    let (adapter, entered) = over(FakeSite::new(&w), Kind::Forward);
    let mut h = adapter.tickets(&full(), C).unwrap();
    let names = h.label_names(ALL_MAX).expect("the labels read");
    assert_eq!(asked(&entered), ["tickets.label_names"]);
    let have: Vec<&str> = names.names.iter().map(LabelName::as_str).collect();
    let epic = adapter.mark_name(&Mark::Epic);
    assert_eq!(have, [epic.as_str(), "won't fix"]);
    assert_eq!(names.left_out, [LabelLeftOut::new(LabelUnfit::Control, 1)]);
    ok(laws::labels::past_the_bound_is_cut(h.as_mut(), 3));
}

#[test]
fn work_items_are_each_ones_work_item_through_the_host() {
    let w = world();
    let (adapter, entered) = over(FakeSite::new(&w), Kind::Forward);
    let mut b = adapter.board(&full(), C).unwrap();
    let few = [w.key(1), w.key(3), w.key(77), w.key(2)];
    ok(laws::items::each_is_its_work_item(b.as_mut(), &few, &ask()));
    let _ = asked(&entered);
    let many = b.work_items(&keys(&w, 1..=24), &ask());
    assert!(many.iter().all(|(_, i)| i.is_ok()));
    assert_eq!(asked(&entered), ["board.work_items"; 3]);
}

/// A component of 3.0.0 is sent nothing for the new reads: the tickets'
/// two are refused, several work items are asked one by one, and its
/// `untold` is what the host takes it for: nothing on the factory's own
/// handle, all of it on a person's. A component of 3.1.0 whose site does
/// not know the question of several is asked one by one as well.
#[test]
fn a_component_without_the_new_reads_is_sent_nothing_of_them() {
    let w = world();
    let (adapter, entered) = over(FakeSite::new(&w), Kind::Older);
    let two = keys(&w, 1..=2);
    let mut t = adapter.tickets(&full(), C).unwrap();
    let no = Outcome::Refused(Refusal::Unsupported);
    let refused: Vec<_> = two.iter().map(|k| (k.clone(), Err(no.clone()))).collect();
    let sent = w.sent();
    assert_eq!(t.parts_since(&two), refused);
    assert_eq!(t.label_names(ALL_MAX), Err(no));
    for (by, untold) in [(full(), vec![]), (person(), Untold::unsaid())] {
        let b = adapter.blueprints(&by, C).unwrap();
        let c = adapter.code_host(&by, C).unwrap();
        assert_eq!((b.untold(), c.untold()), (untold.clone(), untold), "{by:?}");
    }
    assert_eq!(w.sent(), sent, "no request reached the site");
    assert_eq!(asked(&entered), [""; 0], "nothing entered");
    let unknown = Fault::Refused(Refusal::Unsupported);
    let site = Faulty::new(FakeSite::new(&w)).on(Op::Board(BoardOp::WorkItems), unknown);
    for (made, first) in [
        ((adapter, entered), &[][..]),
        (over(site, Kind::Forward), &["board.work_items"]),
    ] {
        let mut b = made.0.board(&full(), C).unwrap();
        let few = [w.key(1), w.key(3), w.key(77)];
        ok(laws::items::each_is_its_work_item(b.as_mut(), &few, &ask()));
        let _ = asked(&made.1);
        assert!(b.work_items(&two, &ask()).iter().all(|(_, i)| i.is_ok()));
        let want = [first, &["board.work_item"; 2]].concat();
        assert_eq!(asked(&made.1), want);
    }
}

#[test]
fn a_persons_handle_names_what_its_component_does() {
    let w = world().untold(&[Untold::Closes, Untold::Unknown]);
    let (adapter, _) = over(FakeSite::new(&w), Kind::Forward);
    let sent = w.sent();
    for (by, want) in [
        (person(), vec![Untold::Closes, Untold::Unknown]),
        (full(), vec![]),
    ] {
        let b = adapter.blueprint_writes(&by, C).unwrap();
        let c = adapter.code_host_writes(&by, C).unwrap();
        assert_eq!((b.untold(), c.untold()), (want.clone(), want), "{by:?}");
    }
    assert_eq!(w.sent(), sent, "no request reached the site");
}

/// The world of an approved text that was edited afterwards: blueprint 7,
/// approved at the time given back, and change 50 that closes it.
fn edited_after(w: World) -> (World, BlueprintNo, At) {
    let w = w
        .blueprint(7, |b| b.title("plan").body("Do it."))
        .change(50, "work", |c| c.title("the work").closes(7))
        .person("p", "alice")
        .given(
            "g",
            Scope::Agent,
            Token::new(Secret::new("t"), At::new(1 << 40)),
        );
    let approved = w.now();
    w.advance(10);
    let no = BlueprintNo::new(7).unwrap();
    let mut h = FakeSite::new(&w).blueprint_writes(&full(), C).unwrap();
    let since = h.blueprint(no, Depth::Cut { notes: 0 }).unwrap().revision;
    h.edit(no, None, Some("Do more."), &MarkerEdit::default(), &since)
        .unwrap();
    (w, no, approved)
}

/// Whether an approval at `approved` stands on the text a read gave: a
/// decision on it, as a poll makes one. A read that failed decides
/// nothing.
fn stands(read: Got<Blueprint>, approved: At) -> Got<bool> {
    Ok(read?.edited.is_none_or(|at| at <= approved))
}

/// Where a handle of the factory's own account names anything its reads do
/// not tell, the host refuses every read of it as unsupported with nothing
/// sent, and the reads of a served board with it. A board the component
/// leaves to the host gives no item either: its tickets are read, and the
/// item fails at its blueprint. The site itself gives the edited text as unedited, so without
/// the host's rule the approval stands on it.
#[test]
fn no_decision_stands_on_what_our_own_handle_does_not_tell() {
    const CUT: Depth = Depth::Cut { notes: 0 };
    let no_reads = Outcome::Refused(Refusal::Unsupported);
    let bound = Bound::new(50).unwrap();
    let given = Actor::Given(PersonKey::new("g"));
    for named in [Untold::TextEdits, Untold::Closes, Untold::Unknown] {
        for by in [full(), given.clone()] {
            for left in [false, true] {
                let lie = match left {
                    true => Lie::Board(no_reads.clone()),
                    false => Lie::None,
                };
                let at = format!("{named:?} {by:?}");
                let (w, no, approved) = edited_after(World::same_item().untold_ours(&[named]));
                let site = FakeSite::new(&w);
                let bare = site.blueprints(&by, C).unwrap().blueprint(no, CUT);
                let wrong = named == Untold::TextEdits;
                assert_eq!(stands(bare, approved), Ok(wrong), "{at}: the site's own");
                let (adapter, _) = lying(site, lie, Kind::Forward);
                let sent = w.sent();
                let no_read = Err(no_reads.clone());
                let mut b = adapter.blueprints(&by, C).unwrap();
                assert_eq!(b.untold(), [named], "{at}");
                assert_eq!(stands(b.blueprint(no, CUT), approved), no_read, "{at}");
                assert_eq!(b.several(&[no], CUT), [(no, Err(no_reads.clone()))]);
                assert_eq!(b.comments(no, bound), Err(no_reads.clone()), "{at}");
                let mut b = adapter.blueprint_writes(&by, C).unwrap();
                assert_eq!(b.blueprint(no, CUT), Err(no_reads.clone()), "{at}");
                let change = ChangeNo::new(50).unwrap();
                let mut c = adapter.code_host(&by, C).unwrap();
                assert_eq!(c.change(change, bound), Err(no_reads.clone()), "{at}");
                let all = ChangeFilter::default();
                assert_eq!(c.changes(&all, bound), Err(no_reads.clone()), "{at}");
                let mut c = adapter.code_host_writes(&by, C).unwrap();
                assert_eq!(c.change(change, bound), Err(no_reads.clone()), "{at}");
                assert_eq!(w.sent(), sent, "{at}: no request reached the site");
                let mut board = adapter.board(&by, C).unwrap();
                let key = w.key(7);
                assert_eq!(board.work_item(&key, &ask()), Err(no_reads.clone()), "{at}");
                let several = board.work_items(std::slice::from_ref(&key), &ask());
                assert_eq!(several, [(key, Err(no_reads.clone()))], "{at}");
                match board.open_work(&ask(), bound) {
                    Ok(open) => {
                        let items = open.items.into_items();
                        assert!(left && !items.is_empty(), "{at}: the board was read");
                        assert!(items.iter().all(|(_, i)| i.is_err()), "{at}: {items:?}");
                    }
                    Err(o) => assert_eq!(o, no_reads, "{at}"),
                }
                assert!(left || w.sent() == sent, "{at}: a served board was read");
            }
        }
    }
    // A handle that tells all is read, and the approval falls.
    let (w, no, approved) = edited_after(World::same_item());
    let (adapter, _) = over(FakeSite::new(&w), Kind::Forward);
    for by in [full(), given] {
        let mut b = adapter.blueprints(&by, C).unwrap();
        assert_eq!(stands(b.blueprint(no, CUT), approved), Ok(false), "{by:?}");
        let mut board = adapter.board(&by, C).unwrap();
        assert!(board.work_item(&w.key(7), &ask()).is_ok(), "{by:?}");
    }
}

/// More rows than there are names, or one name twice, is no answer. For a
/// person's reader nothing is told, never all of it; the factory's own
/// handle reads nothing, `unread` of `malformed`, with nothing sent, and a
/// served board with it.
#[test]
fn an_untold_that_breaks_its_rule_is_never_taken_for_none() {
    use Untold::{Closes, TextEdits, Unknown};
    let broken: [&[Untold]; 2] = [&[Closes, Closes], &[TextEdits, Closes, Unknown, TextEdits]];
    let malformed = Outcome::Unread(Unread::Malformed);
    for rows in broken {
        let (w, no, _) = edited_after(World::same_item().untold(rows).untold_ours(rows));
        let (adapter, _) = over(FakeSite::new(&w), Kind::Forward);
        let sent = w.sent();
        for by in [person(), full()] {
            let b = adapter.blueprints(&by, C).unwrap();
            let c = adapter.code_host(&by, C).unwrap();
            let want = (Untold::unsaid(), Untold::unsaid());
            assert_eq!((b.untold(), c.untold()), want, "{by:?}");
        }
        let mut b = adapter.blueprints(&full(), C).unwrap();
        let cut = Depth::Cut { notes: 0 };
        // Asked again, it is refused again.
        for _ in 0..2 {
            assert_eq!(b.blueprint(no, cut), Err(malformed.clone()));
        }
        let mut board = adapter.board(&full(), C).unwrap();
        let read = board.work_item(&w.key(7), &ask());
        assert_eq!(read, Err(malformed.clone()));
        assert_eq!(w.sent(), sent, "no request reached the site");
    }
    // Each name once is an answer, all of them too.
    let all = [TextEdits, Closes, Unknown];
    let w = world().untold(&all);
    let (adapter, _) = over(FakeSite::new(&w), Kind::Forward);
    assert_eq!(adapter.blueprints(&person(), C).unwrap().untold(), all);
}

/// Of a key answered twice neither row is taken, for they may differ. The
/// other keys keep their answers, and one asked twice may be answered twice.
#[test]
fn a_key_answered_twice_is_malformed_for_that_key() {
    let w = world();
    let (adapter, _) = lying(FakeSite::new(&w), Lie::RowTwice, Kind::Forward);
    let asked = keys(&w, 2..=4);
    let malformed = Outcome::Unread(Unread::Malformed);
    let mut t = adapter.tickets(&full(), C).unwrap();
    let parts = t.parts_since(&asked);
    assert_eq!(parts[0], (w.key(2), Err(malformed.clone())), "twice");
    assert_eq!(parts[1], (w.key(3), Err(malformed.clone())), "left out");
    assert!(parts[2].1.is_ok());
    let mut b = adapter.board(&full(), C).unwrap();
    let items = b.work_items(&asked, &ask());
    assert_eq!(items[0], (w.key(2), Err(malformed.clone())), "twice");
    assert_eq!(items[1], (w.key(3), Err(malformed)), "left out");
    assert!(items[2].1.is_ok());
    let (adapter, _) = over(FakeSite::new(&w), Kind::Forward);
    let same = [w.key(2), w.key(2)];
    let mut t = adapter.tickets(&full(), C).unwrap();
    assert!(t.parts_since(&same).iter().all(|(_, p)| p.is_ok()));
}

/// An item is the work item of the ticket its row names, or it is none:
/// from `work-items`, and from the `work-item` a component of 3.0.0 is asked
/// for each key.
#[test]
fn a_row_that_holds_another_ticket_is_malformed() {
    let w = world();
    let asked = [w.key(4), w.key(3), w.key(2)];
    let malformed = Outcome::Unread(Unread::Malformed);
    for kind in [Kind::Forward, Kind::Older] {
        let (adapter, _) = lying(FakeSite::new(&w), Lie::RowOfAnother, kind.clone());
        let mut b = adapter.board(&full(), C).unwrap();
        let items = b.work_items(&asked, &ask());
        assert_eq!(items[0], (w.key(4), Err(malformed.clone())), "{kind:?}");
        for (key, item) in &items[1..] {
            let held = &item.as_ref().expect("it reads").ticket.digest.key;
            assert_eq!(held, key, "{kind:?}");
        }
    }
}

/// A component that has `untold` and serves the board, and opens no
/// blueprints or code host to ask it of, cannot say what its board does not
/// tell: the factory's own board does not open. One of 3.0.0 has no
/// `untold` and its board opens, and so does a person's.
#[test]
fn our_board_does_not_open_where_nothing_says_what_it_does_not_tell() {
    let w = world().untold_ours(&[Untold::Closes]);
    let no = Outcome::Refused(Refusal::Unsupported);
    let (adapter, _) = lying(FakeSite::new(&w), Lie::NoReads, Kind::Forward);
    let sent = w.sent();
    assert_eq!(adapter.board(&full(), C).err(), Some(no));
    assert_eq!(w.sent(), sent, "no request reached the site");
    assert!(adapter.board(&person(), C).is_ok());
    let (adapter, _) = lying(FakeSite::new(&w), Lie::NoReads, Kind::Older);
    let mut b = adapter.board(&full(), C).expect("the board opens");
    assert!(b.work_item(&w.key(1), &ask()).is_ok());
}
