//! The ports' laws of tickets, run against a component: the probe answers
//! the world's `tickets` resource from the ports' fakes, and the shim reads
//! it back as `tehas_ports::Tickets`. Each law is the one
//! `console/ports/tests/laws.rs` runs on the fake, unchanged, with its
//! fixtures. Beside them, what the shim holds a tickets answer to.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use crate::probe::{self, Lie};
use tehas_adapter_api::shim::NO_LINK;
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketsOp, World, FACTORY};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn b(n: u32) -> Bound {
    Bound::new(n).unwrap()
}

fn n32(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

/// Each law that reads an item runs in both setups.
fn both() -> [World; 2] {
    [World::same_item(), World::split()]
}

fn first_blueprint(w: &World) -> u64 {
    match w.key(1) {
        TicketKey::Number(_) => 1,
        TicketKey::Key(_) => 101,
    }
}

fn first_change(w: &World) -> u64 {
    match w.key(1) {
        TicketKey::Number(_) => 50,
        TicketKey::Key(_) => 501,
    }
}

/// A tickets handle through the probe, over the fake of `w`.
fn through(w: &World, lie: Lie) -> (Adapter, Box<dyn Tickets + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), lie);
    let h = adapter.tickets(&full(), C).unwrap();
    (adapter, h)
}

type Adapter = tehas_adapter_api::Adapter<probe::Host>;

#[test]
fn tickets_recent_is_newest_updated_first() {
    for w in both() {
        let w = w.ticket(1, |t| t.title("oldest").mark(Mark::Epic));
        w.advance(10);
        let w = w.ticket(2, |t| t.title("second").closed(CloseReason::Done));
        w.advance(10);
        let w = w
            .ticket(3, |t| t.title("third").mark(Mark::Epic))
            .ticket(4, |t| {
                t.title("same second").closed(CloseReason::NotPlanned)
            });
        w.advance(10);
        let w = w.ticket(5, |t| t.title("newest").closed(CloseReason::Done));
        w.advance(10);
        let w = w.ticket(1, |t| t.title("oldest, edited"));
        let (_a, mut h) = through(&w, Lie::None);
        let epic = Filter {
            carrying: vec![Mark::Epic],
            ..Filter::default()
        };
        for (filter, first) in [(Filter::default(), 2), (epic, 1)] {
            ok(laws::tickets::recent_is_newest_updated_first(
                h.as_mut(),
                &filter,
                n32(first),
                b(50),
            ));
        }
    }
}

#[test]
fn tickets_count_is_the_lists_length() {
    for w in both() {
        let w = w
            .ticket(1, |t| t.title("a").mark(Mark::Epic))
            .ticket(2, |t| t.title("b").closed(CloseReason::Done))
            .ticket(3, |t| t.title("c"));
        let (_a, mut h) = through(&w, Lie::None);
        let filters = [
            Filter::default(),
            Filter {
                open: Some(true),
                ..Filter::default()
            },
            Filter {
                carrying: vec![Mark::Epic],
                ..Filter::default()
            },
        ];
        ok(laws::tickets::count_is_the_lists_length(
            h.as_mut(),
            &filters,
            b(50),
        ));
        assert_eq!(h.count(&Filter::default()), Ok(3));
    }
}

#[test]
fn tickets_a_count_it_cannot_express_is_refused() {
    for w in both() {
        let w = w
            .ticket(1, |t| t.title("a").mark(Mark::Epic))
            .count_without_carrying_any();
        let (_a, mut h) = through(&w, Lie::None);
        let any = Filter {
            carrying_any: vec![Mark::Epic],
            ..Filter::default()
        };
        ok(laws::tickets::a_count_it_cannot_express_is_refused(
            h.as_mut(),
            &any,
        ));
    }
}

#[test]
fn tickets_a_ticket_names_its_target_as_targets_does() {
    for w in both() {
        let due = At::new(1_900_000_000);
        let w = w
            .target("t1", "spring", Some(due))
            .ticket(1, |t| t.title("aimed").target("t1"));
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::tickets::a_ticket_names_its_target_as_targets_does(
            h.as_mut(),
            &w.key(1),
            b(50),
        ));
    }
}

#[test]
fn tickets_blocker_takes_the_tickets_it_blocks() {
    for w in both() {
        let k7 = w.key(7);
        let w = w
            .ticket(2, |t| {
                t.title("waiting one").blocker(Item::Ticket(k7.clone()))
            })
            .ticket(3, |t| {
                t.title("waiting two").blocker(Item::Ticket(k7.clone()))
            })
            .ticket(4, |t| t.title("free"))
            .ticket(7, |t| t.title("the blocker"));
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::tickets::blocker_takes_the_tickets_it_blocks(
            h.as_mut(),
            &k7,
            b(50),
        ));
    }
}

#[test]
fn tickets_part_takes_the_parts_of_it() {
    for w in both() {
        let (k1, k2, k3) = (w.key(1), w.key(2), w.key(3));
        let w = w
            .ticket(2, |t| t.title("a part"))
            .ticket(3, |t| t.title("another part"))
            .ticket(4, |t| t.title("alone"))
            .ticket(1, |t| {
                t.title("the whole").part(k2.clone()).part(k3.clone())
            });
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::tickets::part_takes_the_parts_of_it(
            h.as_mut(),
            &k1,
            b(50),
        ));
    }
}

#[test]
fn tickets_mention_takes_the_tickets_that_mention_it() {
    for w in both() {
        let (k2, k3, k7) = (w.key(2), w.key(3), w.key(7));
        let w = w
            .ticket(2, |t| t.title("names seven").mention(k7.clone()))
            .ticket(3, |t| t.title("names seven too").mention(k7.clone()))
            .ticket(4, |t| t.title("plain"))
            .ticket(7, |t| t.title("the named"));
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::tickets::mention_takes_the_tickets_that_mention_it(
            h.as_mut(),
            &k7,
            &[k2, k3],
            b(50),
        ));
    }
}

#[test]
fn tickets_a_parent_holds_its_parts_and_every_digest_answers_parent() {
    for w in both() {
        let w = w
            .target("t1", "the target", None)
            .ticket(2, |t| t.title("a part").target("t1"))
            .ticket(3, |t| t.title("another part").closed(CloseReason::Done))
            .ticket(4, |t| t.title("alone"));
        let (k2, k3, k4) = (w.key(2), w.key(3), w.key(4));
        let w = w.ticket(1, |t| {
            t.title("the whole")
                .part(k2.clone())
                .part(k3.clone())
                .blocker(Item::Ticket(k4.clone()))
        });
        let (_a, mut h) = through(&w, Lie::None);
        let keys = [w.key(1), k2, k3, k4];
        ok(laws::tickets::a_parent_holds_its_parts(h.as_mut(), &keys));
        ok(laws::tickets::every_digest_answers_parent_or_refuses(
            h.as_mut(),
            &keys,
            At::new(0),
            b(100),
        ));
    }
}

#[test]
fn tickets_every_label_is_in_labels_in_order() {
    for w in both() {
        let bug = Mark::Project(MarkName::new("bug").unwrap());
        let w = w
            .ticket(1, |t| {
                t.title("marked")
                    .mark(Mark::Epic)
                    .mark(bug.clone())
                    .mark(Mark::State(State::Running))
            })
            .ticket(2, |t| t.title("plain"))
            .ticket(3, |t| {
                t.title("closed")
                    .mark(Mark::Act(Act::Approve))
                    .closed(CloseReason::Done)
            });
        w.label(&w.key(2), "won't fix");
        let (_a, mut h) = through(&w, Lie::None);
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let held = [
            (w.key(1), names(&["mark:epic", "bug", "state:running"])),
            (w.key(2), names(&["won't fix"])),
            (w.key(3), names(&["act:approve"])),
        ];
        ok(laws::tickets::every_label_is_in_labels_in_order(
            h.as_mut(),
            &held,
            b(50),
        ));
    }
}

#[test]
fn tickets_several_carries_each_closer_and_lists_merged_as_closed_since() {
    for w in both() {
        let bp = first_blueprint(&w) + 1;
        let n = first_change(&w);
        let commit = Closer::Commit(CommitId::new("abc1234").unwrap());
        let w = w
            .ticket(1, |t| t.title("open"))
            .ticket(2, |t| {
                t.title("closed").closed_by(CloseReason::Done, commit)
            })
            .ticket(3, |t| t.title("closed too").closed(CloseReason::Done))
            .change(n, "work", |c| {
                c.title("merged").closes(bp).state(ChangeState::Merged {
                    at: At::new(5),
                    by: None,
                    commit: None,
                })
            });
        let (_a, mut h) = through(&w, Lie::None);
        let keys = [w.key(1), w.key(2), w.key(3)];
        ok(laws::tickets::several_carries_each_closer(
            h.as_mut(),
            &keys,
        ));
        ok(laws::tickets::several_lists_merged_as_closed_since(
            h.as_mut(),
            &keys,
            b(10),
        ));
    }
}

#[test]
fn tickets_kinds_hold_no_unknown() {
    for w in both() {
        let w = w
            .kind(Kind::Unknown)
            .kind(Kind::Other(MarkName::new("Chore").unwrap()));
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::tickets::kinds_hold_no_unknown(h.as_mut()));
    }
}

#[test]
fn history_oldest_first() {
    for w in both() {
        let at = w.now();
        let w = w.ticket(4, |t| t.events(6, at).act(Act::Approve, "alice"));
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::history::oldest_first(h.as_mut(), &w.key(4)));
    }
}

#[test]
fn lists_past_the_bound_is_unread_and_last_n_is_never_cut() {
    for w in both() {
        let at = w.now();
        let w = w
            .ticket(1, |t| t.title("one").events(5, at))
            .ticket(2, |t| t.title("two"))
            .ticket(3, |t| t.title("three"));
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::lists::past_the_bound_is_unread(
            |bound| h.list(&Filter::default(), bound),
            3,
        ));
        let key = w.key(1);
        ok(laws::lists::last_n_is_never_cut(
            |win| h.history(&key, win, None),
            5,
        ));
        ok(laws::lists::more_is_exact(
            |win| h.history(&key, win, None),
            5,
        ));
    }
}

#[test]
fn deltas_page_oldest_first_past_the_bound() {
    for w in both() {
        let w = w
            .ticket(1, |t| t.title("one").comment("alice", "a note"))
            .ticket(2, |t| t.title("two"))
            .ticket(3, |t| t.title("three"));
        let (_a, mut h) = through(&w, Lie::None);
        for page in [1, 2] {
            ok(laws::delta::tickets_page_on(h.as_mut(), None, b(page)));
        }
        let first = h.delta(None, b(1)).unwrap();
        assert!(first.more);
        ok(laws::delta::tickets_page_on(
            h.as_mut(),
            Some(&first.next),
            b(1),
        ));
    }
}

#[test]
fn search_laws() {
    for w in both() {
        let w = w
            .ticket(1, |t| t.title("Alpha one"))
            .ticket(2, |t| t.title("beta").text("alpha in the text alone"))
            .ticket(3, |t| t.title("alpha two"))
            .ticket(4, |t| t.title("ALPHA three"))
            .ticket(5, |t| {
                t.title("about kind:bug and alpha project:other mark:epic is:open")
            });
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::search::first_n_by_relevance(
            |n| h.search("alpha", Within::Titles, None, n),
            4,
        ));
        ok(laws::search::titles_only_matches_titles(
            |within| h.search("alpha", within, None, n32(50)),
            |d: &TicketDigest| d.title.as_str(),
            "alpha",
        ));
    }
}

/// A world with something behind every read of the tickets port.
fn rich(w: World) -> World {
    let at = w.now();
    let n = first_change(&w);
    let bug = Mark::Project(MarkName::new("bug").unwrap());
    let w = w
        .with_account("alice", AccountKind::Person, Standing::Write)
        .target("t1", "spring", Some(At::new(1_900_000_000)))
        .kind(Kind::Other(MarkName::new("Chore").unwrap()))
        .ticket(2, |t| t.title("a part").target("t1").mark(bug.clone()))
        .ticket(3, |t| {
            t.title("closed")
                .closed(CloseReason::Duplicate(TicketKey::Number(
                    NonZeroU64::new(2).unwrap(),
                )))
                .comment("alice", "a note")
        })
        .change(n, "work", |c| c.title("work"));
    let (k2, k3) = (w.key(2), w.key(3));
    let w = w.ticket(1, |t| {
        t.title("the whole")
            .text("its text")
            .events(4, at)
            .act(Act::Approve, "alice")
            .mark(Mark::Epic)
            .mark(Mark::State(State::Running))
            .part(k2.clone())
            .part(k3.clone())
            .blocker(Item::Ticket(k3.clone()))
            .comment("alice", "first")
            .comment("bob", "second")
    });
    w.label(&w.key(1), "won't fix");
    w
}

/// Every ticket the fake answers must carry its author's standing: the
/// world gives every ticket an author, so the fill is there to cross. The
/// whole comparisons beside this assertion then hold the crossed answer
/// to the fake's own entire, standing and all.
fn filled(t: &Got<Ticket>, key: &TicketKey) {
    assert!(
        t.as_ref()
            .map_or(true, |t| t.digest.author_relation.is_some()),
        "{key:?}: the fake answered a ticket with no standing"
    );
}

#[test]
fn every_answer_of_the_fake_crosses_as_itself() {
    for w in both() {
        let w = rich(w);
        let site = FakeSite::new(&w);
        let (_a, mut through) = through(&w, Lie::None);
        let mut direct = site.tickets(&full(), C).unwrap();
        // The world gives each read something to cross.
        let whole = direct.ticket(&w.key(1), Depth::All, None).unwrap();
        assert!(!whole.history.items.is_empty() && whole.parts.len() == 2);
        // Where ticket and blueprint are one item, its notes are the
        // blueprint's comments.
        let notes = direct.notes(&w.key(1), Window::Whole(b(50))).unwrap();
        assert_eq!(
            notes.items.is_empty(),
            matches!(w.key(1), TicketKey::Number(_))
        );
        assert_eq!(
            direct
                .list(&Filter::default(), b(50))
                .unwrap()
                .items()
                .len(),
            3
        );
        assert!(!direct.delta(None, b(50)).unwrap().tickets.is_empty());
        let keys = [w.key(1), w.key(2), w.key(3), w.key(99)];
        for key in &keys {
            for depth in [
                Depth::Cut { notes: 1 },
                Depth::Last { notes: n32(1) },
                Depth::All,
            ] {
                let own = direct.ticket(key, depth, None);
                filled(&own, key);
                assert_eq!(through.ticket(key, depth, None), own, "{key:?} {depth:?}");
            }
            let own_windowed = direct.ticket(key, Depth::All, Some(Window::Last(n32(2))));
            filled(&own_windowed, key);
            assert_eq!(
                through.ticket(key, Depth::All, Some(Window::Last(n32(2)))),
                own_windowed
            );
            for window in [Window::Whole(b(50)), Window::Last(n32(2))] {
                assert_eq!(
                    through.history(key, window, None),
                    direct.history(key, window, None)
                );
                assert_eq!(through.notes(key, window), direct.notes(key, window));
            }
            let only = [HappenedKind::Marked, HappenedKind::Closed];
            assert_eq!(
                through.history(key, Window::Whole(b(50)), Some(&only)),
                direct.history(key, Window::Whole(b(50)), Some(&only))
            );
            assert_eq!(through.blockers(key), direct.blockers(key));
            assert_eq!(through.parts(key), direct.parts(key));
        }
        assert_eq!(through.several(&keys), direct.several(&keys));
        assert_eq!(
            through.several_with_closers(&keys),
            direct.several_with_closers(&keys)
        );
        let numbers = [
            NonZeroU64::new(1).unwrap(),
            NonZeroU64::new(50).unwrap(),
            NonZeroU64::new(501).unwrap(),
        ];
        for n in numbers {
            assert_eq!(through.what_is(n), direct.what_is(n));
        }
        assert_eq!(through.what_are(&numbers), direct.what_are(&numbers));
        let filters = [
            Filter::default(),
            Filter {
                open: Some(false),
                ..Filter::default()
            },
            Filter {
                carrying: vec![Mark::Epic],
                target: Some(TargetId::new("t1")),
                ..Filter::default()
            },
        ];
        for f in &filters {
            assert_eq!(through.list(f, b(50)), direct.list(f, b(50)));
            assert_eq!(through.recent(f, n32(2)), direct.recent(f, n32(2)));
            assert_eq!(through.count(f), direct.count(f));
        }
        let closed = Filter::default();
        assert_eq!(
            through.closed_since(&closed, At::new(0), b(50)),
            direct.closed_since(&closed, At::new(0), b(50))
        );
        assert_eq!(
            through.search("whole", Within::Everything, Some(true), n32(5)),
            direct.search("whole", Within::Everything, Some(true), n32(5))
        );
        let alice = w.account("alice", Realm::Tickets).id.unwrap();
        assert_eq!(
            through.filed_by(&alice, At::new(0), b(50)),
            direct.filed_by(&alice, At::new(0), b(50))
        );
        assert_eq!(through.kinds(), direct.kinds());
        assert_eq!(through.marks(b(50)), direct.marks(b(50)));
        assert_eq!(through.targets(b(50)), direct.targets(b(50)));
        let notes = direct.notes(&w.key(3), Window::Whole(b(50))).unwrap();
        for note in &notes.items {
            assert_eq!(
                through.note_edits(&note.id, b(50)),
                direct.note_edits(&note.id, b(50))
            );
        }
        assert_eq!(through.delta(None, b(50)), direct.delta(None, b(50)));
        let cursor = direct.delta(None, b(1)).unwrap().next;
        assert_eq!(
            through.delta(Some(&cursor), b(50)),
            direct.delta(Some(&cursor), b(50))
        );
        let marker = Marker::HoldCleared;
        assert_eq!(
            through.find_marked(
                &Mark::Epic,
                &marker.kind(),
                &MarkerKey::new("k1").unwrap(),
                None
            ),
            direct.find_marked(
                &Mark::Epic,
                &marker.kind(),
                &MarkerKey::new("k1").unwrap(),
                None
            )
        );
        for cite in [
            Cite::Ticket(Ref::Here(w.key(1))),
            Cite::Account(Login::new("carol")),
            Cite::Mark(Mark::Epic),
            Cite::Change(Ref::Elsewhere {
                project: ProjectName::new("other/project"),
                item: ItemName::new("other/project 3"),
            }),
            Cite::Marker(Marker::HoldCleared),
        ] {
            assert_eq!(through.cite(&cite), direct.cite(&cite), "{cite:?}");
            assert_eq!(through.link(&cite), direct.link(&cite), "{cite:?}");
        }
        assert_eq!(
            through.new_ticket_link("A b", "c&d"),
            direct.new_ticket_link("A b", "c&d")
        );
        assert_eq!(
            through.take_reports().unwrap(),
            direct.take_reports().unwrap()
        );
    }
}

#[test]
fn a_count_that_does_not_read_is_unread_never_a_number() {
    let w = World::new().ticket(1, |t| t.title("a"));
    for text in ["", "007", "-1", "1e3", "18446744073709551616", "three"] {
        let (_a, mut h) = through(&w, Lie::Count(text.to_string()));
        assert_eq!(
            h.count(&Filter::default()),
            Err(Outcome::Unread(Unread::Malformed)),
            "{text:?}"
        );
    }
    for (text, n) in [("0", 0), ("18446744073709551615", u64::MAX)] {
        let (_a, mut h) = through(&w, Lie::Count(text.to_string()));
        assert_eq!(h.count(&Filter::default()), Ok(n));
    }
}

#[test]
fn several_answers_each_key_asked_and_no_other() {
    let w = World::new()
        .ticket(1, |t| t.title("a"))
        .ticket(2, |t| t.title("b"));
    let (_a, mut h) = through(&w, Lie::Several);
    let answers = h.several(&[w.key(1), w.key(2)]);
    assert_eq!(answers.len(), 2);
    assert_eq!(
        answers[0],
        (w.key(1), Err(Outcome::Unread(Unread::Malformed)))
    );
    assert_eq!(answers[1].0, w.key(2));
    assert_eq!(answers[1].1.as_ref().map(|d| d.title.as_str()), Ok("b"));
}

#[test]
fn a_new_ticket_link_that_does_not_read_opens_nothing() {
    let w = World::new();
    for text in ["http://example.test/new", "not a link"] {
        let (_a, h) = through(&w, Lie::NewTicketLink(text.to_string()));
        assert_eq!(h.new_ticket_link("a", "b").as_str(), NO_LINK, "{text}");
    }
    let (_a, h) = through(&w, Lie::Trap);
    assert_eq!(h.new_ticket_link("a", "b").as_str(), NO_LINK);
    assert!(WebLink::new(NO_LINK).is_ok());
}

#[test]
fn a_trap_is_the_ports_failure_and_its_report() {
    let w = World::new().ticket(1, |t| t.title("a"));
    let (_a, mut h) = through(&w, Lie::Trap);
    let trapped = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    assert_eq!(h.count(&Filter::default()), Err(trapped.clone()));
    assert_eq!(
        h.ticket(&w.key(1), Depth::All, None).map(|_| ()),
        Err(trapped.clone())
    );
    assert_eq!(
        h.several(&[w.key(1)]),
        vec![(w.key(1), Err(trapped.clone()))]
    );
    // A method of `&self` counts its trap too, as a counted read does.
    assert_eq!(h.cite(&Cite::Ticket(Ref::Here(w.key(1)))), "");
    assert_eq!(h.link(&Cite::Ticket(Ref::Here(w.key(1)))), None);
    let mut want = Report::new(PortName::Tickets, trapped);
    want.calls = 5;
    assert_eq!(h.take_reports().unwrap(), vec![want]);
}

#[test]
fn a_tickets_handle_the_site_could_not_open_is_its_outcome() {
    let w = World::new();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::TrapOpen);
    assert_eq!(
        adapter.tickets(&full(), C).map(|_| ()),
        Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        })
    );
    let w = World::new().person("p1", "carol");
    w.sign_out(&PersonKey::new("p1"));
    let by = Actor::Person(PersonKey::new("p1"));
    let direct = FakeSite::new(&w).tickets(&by, C).map(|_| ());
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    assert!(direct.is_err());
    assert_eq!(adapter.tickets(&by, C).map(|_| ()), direct);
}

#[test]
fn a_dropped_tickets_handle_is_dropped_in_the_adapter_too() {
    let w = World::new();
    let held = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let adapter = probe::counted(FakeSite::new(&w), Lie::None, held.clone());
    let h = adapter.tickets(&full(), C).unwrap();
    assert_eq!(held.load(std::sync::atomic::Ordering::SeqCst), 1);
    drop(h);
    assert_eq!(held.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn every_list_is_held_to_what_was_asked() {
    use probe::{held_to_what_was_asked as held, of_took, of_whole};
    for w in both() {
        let w = rich(w.same_item_notes());
        let site = FakeSite::new(&w);
        let (_a, mut through) = through(&w, Lie::Twice);
        let mut direct = site.tickets(&full(), C).unwrap();
        let notes = direct.notes(&w.key(3), Window::Whole(b(50))).unwrap();
        let note = notes.items[0].id.clone();
        w.edit_comment_elsewhere(&note, "edited", "alice");
        w.edit_comment_elsewhere(&note, "edited again", "alice");
        let all = Filter::default();
        let author = direct.ticket(&w.key(1), Depth::All, None).unwrap();
        let author = author.digest.author.and_then(|a| a.id).unwrap();
        let key = w.key(1);
        macro_rules! both_ways {
            ($what:expr, $of:ident, |$h:ident, $n:ident| $read:expr) => {
                held(
                    $what,
                    |$n| {
                        let $h = &mut direct;
                        $of($read)
                    },
                    |$n| {
                        let $h = &mut through;
                        $of($read)
                    },
                )
            };
        }
        both_ways!("list", of_whole, |h, n| h.list(&all, b(n)));
        both_ways!("note_edits", of_whole, |h, n| h.note_edits(&note, b(n)));
        both_ways!("closed_since", of_whole, |h, n| h.closed_since(
            &all,
            At::new(0),
            b(n)
        ));
        both_ways!("filed_by", of_whole, |h, n| h.filed_by(
            &author,
            At::new(0),
            b(n)
        ));
        both_ways!("marks", of_whole, |h, n| h.marks(b(n)));
        both_ways!("targets", of_whole, |h, n| h.targets(b(n)));
        both_ways!("recent", of_took, |h, n| h.recent(&all, n32(n)));
        both_ways!("search", of_took, |h, n| h.search(
            "whole",
            Within::Everything,
            None,
            n32(n)
        ));
        both_ways!("history, the newest n", of_took, |h, n| h.history(
            &key,
            Window::Last(n32(n)),
            None
        ));
        both_ways!("history, whole", of_took, |h, n| h.history(
            &key,
            Window::Whole(b(n)),
            None
        ));
        both_ways!("notes, the newest n", of_took, |h, n| h
            .notes(&w.key(3), Window::Last(n32(n))));
        both_ways!("notes, whole", of_took, |h, n| h
            .notes(&w.key(3), Window::Whole(b(n))));
        both_ways!("a ticket's history, the newest n", of_took, |h, n| h
            .ticket(&key, Depth::All, Some(Window::Last(n32(n))))
            .map(|t| t.history));
        both_ways!("a ticket's history at its depth", of_took, |h, n| h
            .ticket(&key, Depth::Last { notes: n32(n) }, None)
            .map(|t| t.history));
    }
}

#[test]
fn a_ticket_read_without_history_holds_none() {
    for w in both() {
        let w = rich(w);
        let (_a, mut h) = through(&w, Lie::WholeHistory);
        let key = w.key(1);
        assert_eq!(
            h.ticket(&key, Depth::Cut { notes: 1 }, None).map(|_| ()),
            Err(Outcome::Unread(Unread::Cut))
        );
        let whole = h.ticket(&key, Depth::All, None).unwrap();
        let history = h.history(&key, Window::Whole(ALL_MAX), None).unwrap();
        assert!(!history.items.is_empty());
        assert_eq!(whole.history, history);
    }
}

#[test]
fn a_whole_window_holds_every_item_so_more_is_cut() {
    for w in both() {
        let w = rich(w.same_item_notes());
        let (_a, mut h) = through(&w, Lie::More);
        let key = w.key(1);
        let cut = Err(Outcome::Unread(Unread::Cut));
        let whole = Window::Whole(b(50));
        let last = Window::Last(n32(50));
        assert_eq!(h.history(&key, whole, None).map(|_| ()), cut);
        assert_eq!(h.notes(&w.key(3), whole).map(|_| ()), cut);
        assert_eq!(h.ticket(&key, Depth::All, None).map(|_| ()), cut);
        let five = Depth::Last { notes: n32(5) };
        assert_eq!(h.ticket(&key, five, Some(whole)).map(|_| ()), cut);
        // The newest n, and a depth that takes no history, may leave more.
        assert!(h.history(&key, last, None).unwrap().more);
        assert!(h.notes(&w.key(3), last).unwrap().more);
        assert!(h.ticket(&key, five, None).unwrap().history.more);
        let cut_depth = Depth::Cut { notes: 1 };
        assert!(h.ticket(&key, cut_depth, None).unwrap().history.more);
    }
}

#[test]
fn a_deltas_page_is_held_to_its_bound() {
    for w in both() {
        let w = rich(w.same_item_notes());
        let read = |page| {
            let (_a, mut h) = through(&w, Lie::Page(page));
            h.delta(None, b(3))
                .map(|d| [d.tickets.len(), d.notes.len()])
        };
        assert_eq!(read([2, 1]), Ok([2, 1]));
        assert_eq!(read([1, 2]), Ok([1, 2]));
        for past in [[2, 2], [3, 1], [1, 3]] {
            assert_eq!(read(past), Err(Outcome::Unread(Unread::Cut)), "{past:?}");
        }
    }
}

/// A component that names one author of a batch `ours` fails the whole
/// answer, as a list read does.
#[test]
fn a_components_ours_fails_every_ticket_of_the_batch() {
    for w in both() {
        let w = w
            .ticket(1, |t| t.title("a").author(FACTORY))
            .ticket(2, |t| t.title("b").author(FACTORY));
        let keys = [w.key(1), w.key(2)];
        let (_a, mut h) = through(&w, Lie::None);
        assert!(h.several(&keys).iter().all(|(_, d)| d.is_ok()), "honest");
        let (_a, mut h) = through(&w, Lie::Ours);
        let read = h.several(&keys);
        assert_eq!(read.len(), 2);
        for (k, d) in read {
            assert_eq!(d, Err(Outcome::Unread(Unread::Malformed)), "{k:?}");
        }
    }
}

/// Twenty-three numbers of the aliased document ask the site part by
/// part, ten, ten and three (tehas-app/tehas-factory#5604): each key
/// asked answers once, in the asked order, the answers joining as they
/// were asked and not as the parts came back.
#[test]
fn tickets_what_are_asks_more_than_ten_numbers_in_parts() {
    let mut w = World::same_item();
    for n in 1..=23 {
        w = w.ticket(n, |t| t.title(&format!("t{n}")));
    }
    let site = Arc::new(Faulty::new(FakeSite::new(&w)));
    let adapter = probe::adapter(Arc::clone(&site), Lie::None);
    let mut h = adapter.tickets(&full(), C).unwrap();
    let numbers: Vec<NonZeroU64> = (1..=23).filter_map(NonZeroU64::new).collect();
    let asked = h.what_are(&numbers);
    assert_eq!(
        site.calls(Op::Tickets(TicketsOp::WhatAre)),
        3,
        "one port call per part of ten"
    );
    let keys: Vec<u64> = asked.iter().map(|(n, _)| n.get()).collect();
    assert_eq!(
        keys,
        (1..=23).collect::<Vec<u64>>(),
        "every asked key answers once, in the asked order"
    );
    assert!(asked.iter().all(|(_, i)| i.is_ok()), "every part answered");
}

/// The middle part of a batched read that meets a failure answers its
/// own keys with the word of that failure; the parts beside it answer
/// whole (tehas-app/tehas-factory#5604).
#[test]
fn tickets_what_are_answers_a_failed_part_with_its_own_word() {
    let mut w = World::same_item();
    for n in 1..=23 {
        w = w.ticket(n, |t| t.title(&format!("t{n}")));
    }
    let site = Faulty::new(FakeSite::new(&w))
        .on(Op::Tickets(TicketsOp::WhatAre), Fault::Unreachable)
        .after(1)
        .times(1);
    let adapter = probe::adapter(site, Lie::None);
    let mut h = adapter.tickets(&full(), C).unwrap();
    let numbers: Vec<NonZeroU64> = (1..=23).filter_map(NonZeroU64::new).collect();
    for (n, got) in h.what_are(&numbers) {
        if (11..=20).contains(&n.get()) {
            assert_eq!(got, Err(Fault::Unreachable.outcome()), "{n} its own word");
        } else {
            assert!(got.is_ok(), "{} answers whole", n.get());
        }
    }
}

/// Where every part of a batched read fails, the read is its first
/// failure: every asked key answers that failure, so a poll ends as it
/// does today when the supplier is down (tehas-app/tehas-factory#5604).
#[test]
fn tickets_what_are_whose_parts_all_fail_is_their_first_failure() {
    let w = World::same_item();
    let (_a, mut h) = through(&w, Lie::Trap);
    let trapped = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    let numbers: Vec<NonZeroU64> = (1..=23).filter_map(NonZeroU64::new).collect();
    for (n, got) in h.what_are(&numbers) {
        assert_eq!(got, Err(trapped.clone()), "{n} answers the first failure");
    }
}
