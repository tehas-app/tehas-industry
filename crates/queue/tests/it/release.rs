use std::collections::{BTreeMap, BTreeSet};

use queue::milestone::Standing;
use queue::milestone::to_make;
use queue::release::{
    self, Board, CAP, Due, Facts, Moved, Plan, Slot, Slots, Stage, Ticket, Unit, Write, auto,
    basis, chosen_in, due, extra, in_review, moved_tickets, order_after, order_after_auto, place,
    refill, refill_size, roll, slots, strays, strays_except, underway, wants_refill, writes,
};
use queue::ticket::{Hold, Ticket as Now};
use queue::{Order, Pin, State};

use super::support::{v, view};

fn t(issue: u64) -> Ticket {
    Ticket {
        issue,
        stage: Stage::Open,
        urgent: false,
    }
}

fn busy(issue: u64) -> Ticket {
    Ticket {
        stage: Stage::Underway,
        ..t(issue)
    }
}

fn done(issue: u64) -> Ticket {
    Ticket {
        stage: Stage::Finished,
        ..t(issue)
    }
}

fn review(issue: u64) -> Ticket {
    Ticket {
        stage: Stage::Review,
        ..t(issue)
    }
}

fn hot(issue: u64) -> Ticket {
    Ticket {
        urgent: true,
        ..t(issue)
    }
}

/// A loose ticket as a unit.
fn u(ticket: Ticket) -> Unit {
    Unit {
        pin: Pin::Issue(ticket.issue),
        tickets: vec![ticket],
        pinned: false,
    }
}

fn epic(e: u64, tickets: &[Ticket]) -> Unit {
    Unit {
        pin: Pin::Epic(e),
        tickets: tickets.to_vec(),
        pinned: false,
    }
}

fn loose(ns: impl IntoIterator<Item = u64>) -> Vec<Unit> {
    ns.into_iter().map(|n| u(t(n))).collect()
}

fn board(current: Vec<Unit>, next: Vec<Unit>, backlog: Vec<Unit>) -> Board {
    Board {
        current,
        next,
        backlog,
    }
}

/// The pins of a slot, in order.
fn pins(b: &Board, s: Slot) -> Vec<Pin> {
    b.get(s).iter().map(|u| u.pin.clone()).collect()
}

fn issues(b: &Board, s: Slot) -> Vec<u64> {
    b.get(s)
        .iter()
        .flat_map(|u| u.tickets.iter().map(|t| t.issue))
        .collect()
}

// Auto release.

#[test]
fn an_empty_board_plans_nothing() {
    let b = Board::default();
    let p = auto(&b, CAP);
    assert_eq!(p.board, b);
    assert!(p.moves.is_empty());
    assert_eq!(p.counts(), (0, 0));
}

#[test]
fn a_board_in_place_moves_nothing() {
    let b = board(
        vec![u(busy(1)), u(busy(2)), u(t(5))],
        vec![u(busy(3)), u(t(6))],
        vec![u(busy(7))],
    );
    let p = auto(&b, CAP);
    assert_eq!(p.counts(), (0, 0));
    assert_eq!(p.board, b);
}

#[test]
fn next_takes_at_most_ten_and_current_none() {
    let b = board(vec![], vec![], loose(1..=30));
    let p = auto(&b, CAP);
    assert!(
        p.board.current.is_empty(),
        "Auto release never fills current"
    );
    assert_eq!(p.board.load(Slot::Next), 10);
    assert_eq!(issues(&p.board, Slot::Next), (1..=10).collect::<Vec<_>>());
    assert_eq!(
        issues(&p.board, Slot::Backlog),
        (11..=30).collect::<Vec<_>>()
    );
    assert!(p.moves.iter().all(|m| m.to == Slot::Next));
}

#[test]
fn what_a_person_put_in_current_stays_there() {
    // Over the cap, open and urgent alike: current is a person's.
    let b = board(loose(1..=14), vec![], vec![u(hot(20))]);
    let p = auto(&b, CAP);
    assert_eq!(
        issues(&p.board, Slot::Current),
        (1..=14).collect::<Vec<_>>()
    );
    assert_eq!(issues(&p.board, Slot::Next), vec![20]);
}

#[test]
fn only_next_is_capped() {
    assert!(Slot::Next.capped());
    assert!(!Slot::Current.capped());
    assert!(!Slot::Backlog.capped());
}

#[test]
fn a_pinned_unit_takes_no_room_under_the_cap() {
    let mut pinned = epic(40, &[t(41), t(42), t(43)]);
    pinned.pinned = true;
    let mut backlog = vec![pinned];
    backlog.extend(loose(1..=30));
    let p = auto(&board(vec![], vec![], backlog), CAP);
    // The pin ranks first, and ten others still fit beside it.
    assert_eq!(pins(&p.board, Slot::Next)[0], Pin::Epic(40));
    assert_eq!(p.board.load(Slot::Next), 10);
    assert_eq!(issues(&p.board, Slot::Next).len(), 13);
}

#[test]
fn the_rest_keep_their_order_with_no_waves() {
    let b = board(vec![], vec![], loose(1..=6));
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Next), vec![1, 2, 3, 4, 5, 6]);
    assert!(p.board.current.is_empty());
    assert!(p.board.backlog.is_empty());
}

#[test]
fn urgent_units_go_first() {
    let b = board(
        vec![u(busy(10))],
        vec![],
        vec![u(t(1)), u(t(2)), u(t(3)), u(hot(4))],
    );
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Current), vec![10]);
    assert_eq!(issues(&p.board, Slot::Next), vec![4, 1, 2, 3]);
}

#[test]
fn urgent_with_no_room_goes_to_the_front_of_the_backlog() {
    let next: Vec<Unit> = (11..=20).map(|n| u(busy(n))).collect();
    let b = board(
        vec![],
        next,
        vec![u(busy(40)), u(t(21)), u(t(22)), u(hot(39))],
    );
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Backlog), vec![40, 39, 21, 22]);
    assert!(p.moves.is_empty(), "nothing changed release");
}

#[test]
fn an_epic_moves_whole() {
    let b = board(vec![], vec![], vec![epic(1, &[t(2), t(3), t(4)])]);
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Next), vec![2, 3, 4]);
    assert_eq!(p.moves.len(), 1);
    assert_eq!(p.counts(), (3, 0));
}

#[test]
fn an_epic_with_a_part_under_way_stays_whole() {
    let b = board(vec![], vec![], vec![epic(1, &[t(2), busy(3), t(4)])]);
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Backlog), vec![2, 3, 4]);
    assert!(p.moves.is_empty());
}

#[test]
fn an_epic_with_a_finished_part_stays_whole() {
    let b = board(vec![], vec![], vec![epic(1, &[done(2), t(3)])]);
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Backlog), vec![2, 3]);
}

#[test]
fn a_loose_ticket_under_way_stays() {
    let b = board(vec![], vec![], vec![u(busy(5)), u(t(6))]);
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Backlog), vec![5]);
    assert_eq!(issues(&p.board, Slot::Next), vec![6]);
}

#[test]
fn finished_tickets_do_not_count_toward_the_cap() {
    let mut parts: Vec<Ticket> = (1..=8).map(done).collect();
    parts.extend([t(9), busy(10)]);
    let b = board(vec![], vec![epic(100, &parts)], loose(11..=30));
    assert_eq!(b.load(Slot::Next), 2);
    let p = auto(&b, CAP);
    assert_eq!(p.board.load(Slot::Next), 10);
    assert_eq!(p.board.next.len(), 9, "the epic and eight loose tickets");
}

#[test]
fn an_epic_bigger_than_the_room_goes_only_to_an_empty_next() {
    let big: Vec<Ticket> = (1..=12).map(t).collect();
    let b = board(vec![], vec![], vec![epic(100, &big), u(t(20))]);
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Next), vec![Pin::Epic(100)]);
    assert_eq!(issues(&p.board, Slot::Backlog), vec![20]);

    let b = board(vec![], vec![u(busy(31))], vec![epic(100, &big)]);
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Backlog), vec![Pin::Epic(100)]);
}

#[test]
fn a_unit_that_does_not_fit_is_passed_over() {
    let next: Vec<Unit> = (1..=8).map(|n| u(busy(n))).collect();
    let b = board(
        vec![],
        next,
        vec![epic(100, &[t(20), t(21), t(22)]), u(t(30))],
    );
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Backlog), vec![Pin::Epic(100)]);
    assert_eq!(issues(&p.board, Slot::Next).last(), Some(&30));
    assert_eq!(p.board.load(Slot::Next), 9);
}

#[test]
fn units_in_next_can_move_back_to_the_backlog() {
    let b = board(vec![], loose(1..=14), vec![]);
    let p = auto(&b, CAP);
    assert_eq!(p.board.load(Slot::Next), 10);
    assert_eq!(issues(&p.board, Slot::Backlog), vec![11, 12, 13, 14]);
    assert!(p.moves.iter().all(|m| m.to == Slot::Backlog));
}

#[test]
fn the_plan_is_the_same_for_the_same_board() {
    let b = board(loose(1..=4), loose(5..=6), loose(7..=20));
    assert_eq!(auto(&b, CAP), auto(&b, CAP));
    assert_eq!(auto(&b, CAP).basis, basis(&b));
}

#[test]
fn basis_changes_when_a_stage_changes() {
    let a = board(loose(1..=3), vec![], vec![]);
    let mut b = a.clone();
    b.current[1].tickets[0].stage = Stage::Underway;
    assert_ne!(basis(&a), basis(&b));
    let mut c = a.clone();
    c.current[1].tickets[0].urgent = true;
    assert_ne!(basis(&a), basis(&c));
    let c = board(vec![], loose(1..=3), vec![]);
    assert_ne!(basis(&a), basis(&c));
    assert_eq!(basis(&a), basis(&a.clone()));
}

#[test]
fn counts_tickets_not_units() {
    let b = board(
        vec![],
        vec![],
        vec![epic(1, &[t(2), hot(3), t(4)]), u(t(5))],
    );
    let p = auto(&b, CAP);
    assert_eq!(p.counts(), (4, 1));
    assert_eq!(
        p.moves[0],
        Moved {
            pin: Pin::Epic(1),
            from: Slot::Backlog,
            to: Slot::Next,
            tickets: 3,
            urgent: true,
        }
    );
}

/// A small, stable generator, so the rules are held on many boards and
/// fail the same way on every machine.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

/// Every unit of `b`, by its pin, in slot order.
fn all_pins(b: &Board) -> Vec<Pin> {
    Slot::ALL.iter().flat_map(|s| pins(b, *s)).collect()
}

#[test]
fn auto_holds_its_rules_on_many_boards() {
    let stages = [
        Stage::Open,
        Stage::Open,
        Stage::Open,
        Stage::Underway,
        Stage::Review,
        Stage::Finished,
    ];
    let mut rng = Lcg(7);
    for round in 0..500 {
        let mut b = Board::default();
        let mut issue = 1;
        for _ in 0..rng.next(30) {
            let size = if rng.next(3) == 0 {
                1 + rng.next(12)
            } else {
                1
            };
            let tickets: Vec<Ticket> = (0..size)
                .map(|_| {
                    issue += 1;
                    Ticket {
                        issue,
                        stage: stages[rng.next(stages.len() as u64) as usize],
                        urgent: rng.next(6) == 0,
                    }
                })
                .collect();
            let unit = if size == 1 && rng.next(2) == 0 {
                u(tickets[0])
            } else {
                issue += 1;
                epic(1000 + issue, &tickets)
            };
            b.get_mut(Slot::ALL[rng.next(3) as usize]).push(unit);
        }
        let cap = [CAP, 3, 1][round % 3];
        let p = auto(&b, cap);
        assert_eq!(
            p.board.current, b.current,
            "round {round}: current is a person's"
        );
        let mut before = all_pins(&b);
        let mut after = all_pins(&p.board);
        before.sort_by_key(|p| format!("{p:?}"));
        after.sort_by_key(|p| format!("{p:?}"));
        assert_eq!(before, after, "round {round}: nothing lost or made");
        for s in [Slot::Next, Slot::Backlog] {
            for unit in b.get(s).iter().filter(|u| u.fixed()) {
                assert!(
                    p.board.get(s).contains(unit),
                    "round {round}: a fixed unit stays"
                );
            }
        }
        let placed: Vec<&Unit> = p.board.next.iter().filter(|u| !u.fixed()).collect();
        let fixed_load: usize = p
            .board
            .next
            .iter()
            .filter(|u| u.fixed())
            .map(Unit::weight)
            .sum();
        let load: usize = fixed_load + placed.iter().map(|u| u.weight()).sum::<usize>();
        // What stayed may be over the cap; what Auto release placed is not,
        // but for one unit alone in an empty next.
        assert!(
            placed.is_empty() || load <= cap || (fixed_load == 0 && placed.len() == 1),
            "round {round}: next holds {load} over {cap}"
        );
        assert!(
            p.moves
                .iter()
                .all(|m| m.from != Slot::Current && m.to != Slot::Current)
        );
    }
}

// The refill of the next release.

#[test]
fn refills_an_empty_next_from_the_backlog_up_to_size() {
    let b = board(loose(1..=3), vec![], loose(10..=20));
    let p = refill(&b, 0, 4, &BTreeSet::new()).unwrap();
    assert_eq!(issues(&p.board, Slot::Next), vec![10, 11, 12, 13]);
    assert_eq!(
        issues(&p.board, Slot::Backlog),
        (14..=20).collect::<Vec<_>>()
    );
    assert_eq!(p.board.current, b.current);
    assert_eq!(p.counts(), (4, 0));
}

#[test]
fn refill_takes_urgent_first_then_order() {
    let b = board(vec![], vec![], vec![u(t(1)), u(t(2)), u(hot(3)), u(t(4))]);
    let p = refill(&b, 0, 3, &BTreeSet::new()).unwrap();
    assert_eq!(issues(&p.board, Slot::Next), vec![3, 1, 2]);
    assert_eq!(issues(&p.board, Slot::Backlog), vec![4]);
}

#[test]
fn refill_keeps_epics_whole_and_passes_over_what_does_not_fit() {
    let b = board(
        vec![],
        vec![],
        vec![u(t(1)), epic(100, &[t(2), t(3), t(4)]), u(busy(5)), u(t(6))],
    );
    let p = refill(&b, 0, 3, &BTreeSet::new()).unwrap();
    assert_eq!(issues(&p.board, Slot::Next), vec![1, 6]);
    assert_eq!(
        pins(&p.board, Slot::Backlog),
        vec![Pin::Epic(100), Pin::Issue(5)]
    );
}

#[test]
fn refill_puts_a_big_epic_alone() {
    let big: Vec<Ticket> = (1..=12).map(t).collect();
    let b = board(vec![], vec![], vec![epic(100, &big), u(t(20))]);
    let p = refill(&b, 0, 10, &BTreeSet::new()).unwrap();
    assert_eq!(pins(&p.board, Slot::Next), vec![Pin::Epic(100)]);
    assert_eq!(p.board.load(Slot::Next), 12);
}

#[test]
fn no_refill_when_next_holds_a_ticket() {
    let b = board(vec![], loose([1]), loose([2]));
    assert!(!wants_refill(&b, 0));
    assert_eq!(refill(&b, 0, 5, &BTreeSet::new()), None);
    let b = board(vec![], vec![epic(9, &[done(1)])], loose([2]));
    assert_eq!(refill(&b, 0, 5, &BTreeSet::new()), None);
}

#[test]
fn no_refill_when_a_person_chose_for_next() {
    let b = board(vec![], vec![], loose([2]));
    assert!(wants_refill(&b, 0));
    assert!(!wants_refill(&b, 1));
    assert_eq!(refill(&b, 1, 5, &BTreeSet::new()), None);
}

#[test]
fn no_refill_when_the_backlog_has_nothing_movable() {
    let b = board(vec![], vec![], vec![u(busy(1)), epic(9, &[done(2), t(3)])]);
    assert_eq!(refill(&b, 0, 5, &BTreeSet::new()), None);
    assert_eq!(refill(&Board::default(), 0, 5, &BTreeSet::new()), None);
}

#[test]
fn refill_never_takes_a_skipped_issue() {
    let b = board(vec![], vec![], vec![u(t(1)), u(t(2)), u(t(3)), u(hot(4))]);
    let skip: BTreeSet<u64> = [2, 4].into_iter().collect();
    let p = refill(&b, 0, 4, &skip).unwrap();
    assert_eq!(issues(&p.board, Slot::Next), vec![1, 3]);
    assert_eq!(
        pins(&p.board, Slot::Backlog),
        vec![Pin::Issue(2), Pin::Issue(4)]
    );
}

#[test]
fn refill_leaves_an_epic_whose_own_issue_is_skipped() {
    let b = board(
        vec![],
        vec![],
        vec![u(t(1)), epic(100, &[t(2), t(3)]), u(t(4))],
    );
    let skip: BTreeSet<u64> = [100].into_iter().collect();
    let p = refill(&b, 0, 3, &skip).unwrap();
    assert_eq!(issues(&p.board, Slot::Next), vec![1, 4]);
    assert_eq!(pins(&p.board, Slot::Backlog), vec![Pin::Epic(100)]);
}

#[test]
fn refill_leaves_an_epic_with_a_skipped_part() {
    let b = board(
        vec![],
        vec![],
        vec![u(t(1)), epic(100, &[t(2), t(3)]), u(t(4))],
    );
    let skip: BTreeSet<u64> = [3].into_iter().collect();
    let p = refill(&b, 0, 3, &skip).unwrap();
    assert_eq!(issues(&p.board, Slot::Next), vec![1, 4]);
    assert_eq!(pins(&p.board, Slot::Backlog), vec![Pin::Epic(100)]);
    // The heart of it: the writes touch no issue of the held epic, not
    // even its parts, so none of them loses its milestone to the refill.
    let to = v("0.11.0");
    assert_eq!(
        writes(&p, &three()),
        vec![Write { issue: 1, to }, Write { issue: 4, to }]
    );
}

#[test]
fn no_refill_when_the_backlog_holds_only_skipped_issues() {
    let b = board(vec![], vec![], vec![u(t(1)), u(hot(2))]);
    let skip: BTreeSet<u64> = [1, 2].into_iter().collect();
    assert_eq!(refill(&b, 0, 5, &skip), None);
}

#[test]
fn size_is_clamped_to_one_through_ten() {
    let b = board(vec![], vec![], loose(1..=20));
    assert_eq!(
        refill(&b, 0, 0, &BTreeSet::new())
            .unwrap()
            .board
            .load(Slot::Next),
        1
    );
    assert_eq!(
        refill(&b, 0, 50, &BTreeSet::new())
            .unwrap()
            .board
            .load(Slot::Next),
        10
    );
    assert_eq!(refill_size(0), 1);
    assert_eq!(refill_size(4), 4);
    assert_eq!(refill_size(25), CAP);
}

#[test]
fn chosen_counts_only_the_milestone_a_person_last_chose() {
    let chosen: BTreeMap<u64, u64> = [(1, 7), (2, 8), (3, 7)].into_iter().collect();
    assert_eq!(chosen_in(&[1, 2, 3, 4], &chosen, 7), 2);
    assert_eq!(chosen_in(&[1, 2, 3, 4], &chosen, 9), 0);
}

// Slots, the roll and what to make.

#[test]
fn slots_are_current_next_and_the_backlog() {
    let open = [v("0.9.0"), v("0.10.0"), v("0.11.0")];
    let s = slots(&open, v("0.9.1")).unwrap();
    assert_eq!(
        s,
        Slots {
            current: Some(v("0.9.0")),
            next: v("0.10.0"),
            backlog: v("0.11.0"),
        }
    );
    assert_eq!(s.slot_of(v("0.9.0")), Some(Slot::Current));
    assert_eq!(
        s.slot_of(v("0.9.3")),
        Some(Slot::Current),
        "a patch's minor"
    );
    assert_eq!(s.slot_of(v("0.10.0")), Some(Slot::Next));
    assert_eq!(s.slot_of(v("0.8.0")), None);
    assert_eq!(s.version(Slot::Backlog), Some(v("0.11.0")));
    assert!(extra(&open, v("0.9.1")).is_empty());
}

#[test]
fn no_slots_before_next_and_the_backlog_are_open() {
    assert_eq!(slots(&[v("0.9.0"), v("0.10.0")], v("0.9.0")), None);
    assert_eq!(slots(&[], v("0.9.0")), None);
}

#[test]
fn current_is_none_while_its_milestone_is_not_open() {
    let s = slots(&[v("0.10.0"), v("0.11.0")], v("0.9.0")).unwrap();
    assert_eq!(s.current, None);
    assert_eq!(s.version(Slot::Current), None);
    assert_eq!(s.slot_of(v("0.9.0")), None);
}

#[test]
fn a_milestone_between_next_and_backlog_is_no_slot() {
    // Obeya's four from before 1.0: live, current, next and the backlog.
    let open = [v("0.9.0"), v("0.10.0"), v("0.11.0"), v("0.12.0")];
    let s = slots(&open, v("0.9.0")).unwrap();
    assert_eq!(s.current, Some(v("0.9.0")));
    assert_eq!(s.next, v("0.10.0"));
    assert_eq!(s.backlog, v("0.12.0"));
    assert_eq!(s.slot_of(v("0.11.0")), None);
    assert_eq!(extra(&open, v("0.9.0")), vec![v("0.11.0")]);
    // Later milestones a person planned without Obeya: all but the last.
    let open = [
        v("0.9.0"),
        v("0.10.0"),
        v("0.11.0"),
        v("0.12.0"),
        v("0.13.0"),
    ];
    assert_eq!(extra(&open, v("0.9.0")), vec![v("0.11.0"), v("0.12.0")]);
    // Nothing is made or rolled for them.
    assert!(to_make(&open, Standing::Released(v("0.9.0"))).is_empty());
    assert_eq!(roll(&open, v("0.9.0")), None);
}

#[test]
fn a_major_a_person_made_is_no_slot() {
    let open = [v("0.9.0"), v("0.10.0"), v("0.11.0"), v("1.0.0")];
    let s = slots(&open, v("0.9.0")).unwrap();
    assert_eq!(s.backlog, v("0.11.0"));
    assert_eq!(s.slot_of(v("1.0.0")), None);
    assert!(extra(&open, v("0.9.0")).is_empty());
}

#[test]
fn a_minor_release_rolls_the_backlog_and_makes_next_at_its_version() {
    // Current 0.9, next 0.10, backlog 0.11; 0.10.0 is out. 0.10 is current
    // now, and only the backlog is open after it.
    let open = [v("0.9.0"), v("0.10.0"), v("0.11.0")];
    assert_eq!(due(Some(v("0.9.0")), v("0.10.0")), Due::Released);
    let r = roll(&open, v("0.10.0")).unwrap();
    assert_eq!(r.backlog, Some((v("0.11.0"), v("0.12.0"))));
    assert_eq!(r.next, v("0.11.0"));
    // After the roll the three are whole again, and nothing more is made.
    let after = [v("0.10.0"), v("0.11.0"), v("0.12.0")];
    let s = slots(&after, v("0.10.0")).unwrap();
    assert_eq!(
        (s.current, s.next, s.backlog),
        (Some(v("0.10.0")), v("0.11.0"), v("0.12.0"))
    );
    assert!(to_make(&after, Standing::Released(v("0.10.0"))).is_empty());
}

#[test]
fn a_roll_that_stopped_after_the_retitle_only_makes_the_next() {
    // The pass retitled the backlog 0.11 to 0.12, then failed to make 0.11.
    // The next pass must not move the backlog again.
    let open = [v("0.10.0"), v("0.12.0")];
    let r = roll(&open, v("0.10.0")).unwrap();
    assert_eq!(r.backlog, None);
    assert_eq!(r.next, v("0.11.0"));
}

#[test]
fn a_patch_rolls_nothing() {
    let open = [v("0.9.0"), v("0.10.0"), v("0.11.0")];
    assert_eq!(due(Some(v("0.9.0")), v("0.9.1")), Due::Nothing);
    assert_eq!(roll(&open, v("0.9.1")), None);
    assert!(to_make(&open, Standing::Released(v("0.9.1"))).is_empty());
}

#[test]
fn with_an_extra_open_the_extra_is_the_new_next() {
    let open = [v("0.10.0"), v("0.11.0"), v("0.12.0")];
    assert_eq!(roll(&open, v("0.10.0")), None);
    let s = slots(&open, v("0.10.0")).unwrap();
    assert_eq!((s.next, s.backlog), (v("0.11.0"), v("0.12.0")));
}

#[test]
fn a_prerelease_is_current_with_two_after_it() {
    let s = Standing::Pre(v("1.0.0"));
    let open = [v("1.0.0"), v("1.1.0"), v("1.2.0")];
    let slots = slots(&open, s.base()).unwrap();
    assert_eq!(slots.current, Some(v("1.0.0")));
    assert_eq!(slots.next, v("1.1.0"));
    // The final 1.0.0 after 1.0.0-beta.9 moves no milestone.
    assert_eq!(due(Some(v("1.0.0")), v("1.0.0")), Due::Nothing);
}

#[test]
fn without_a_release_tag_there_is_no_current_and_next_is_0_1() {
    let s = Standing::Untagged;
    let open = [v("0.1.0"), v("0.2.0")];
    assert!(to_make(&open, s).is_empty());
    let got = slots(&open, s.base()).unwrap();
    assert_eq!(
        (got.current, got.next, got.backlog),
        (None, v("0.1.0"), v("0.2.0"))
    );
    // The first pass takes 0.0 as handled; until 0.1.0 is out nothing rolls.
    assert_eq!(due(None, s.base()), Due::Start);
    assert_eq!(due(Some(s.base()), s.base()), Due::Nothing);
    // Once 0.1.0 is out: 0.1 is current, the backlog moves to 0.3, and 0.2
    // is the new next.
    assert_eq!(due(Some(s.base()), v("0.1.0")), Due::Released);
    let r = roll(&open, v("0.1.0")).unwrap();
    assert_eq!(r.backlog, Some((v("0.2.0"), v("0.3.0"))));
    assert_eq!(r.next, v("0.2.0"));
}

#[test]
fn nothing_is_written_to_current_before_it_is_open() {
    let s = Slots {
        current: None,
        next: v("0.1.0"),
        backlog: v("0.2.0"),
    };
    let before = board(vec![], vec![], loose([5]));
    let after = place(&before, &Pin::Issue(5), Slot::Current, 0).unwrap();
    let plan = Plan {
        basis: basis(&before),
        moves: vec![Moved {
            pin: Pin::Issue(5),
            from: Slot::Backlog,
            to: Slot::Current,
            tickets: 1,
            urgent: false,
        }],
        board: after,
    };
    assert!(writes(&plan, &s).is_empty());
}

// The board from the queue's view, and the strays.

fn three() -> Slots {
    Slots {
        current: Some(v("0.10.0")),
        next: v("0.11.0"),
        backlog: v("0.12.0"),
    }
}

#[test]
fn a_ticket_in_no_release_goes_to_the_backlog() {
    let mut vw = view(vec![], vec![(7, State::CanStart), (8, State::CanStart)]);
    vw.releases.insert(8, v("0.12.0"));
    assert_eq!(
        strays(&vw, &three()),
        vec![Write {
            issue: 7,
            to: v("0.12.0"),
        }]
    );
    let order = Order {
        priority: vec![],
        epics: vec![],
        loose: vec![7, 8],
    };
    let b = release::board(&order, &vw, &three(), &Facts::default());
    assert_eq!(pins(&b, Slot::Backlog), vec![Pin::Issue(8), Pin::Issue(7)]);
}

#[test]
fn a_priority_pin_marks_its_unit_or_its_epic() {
    let mut vw = view(
        vec![(1, vec![(2, State::CanStart), (3, State::CanStart)])],
        vec![(7, State::CanStart), (8, State::CanStart)],
    );
    for n in [1, 2, 3, 7, 8] {
        vw.releases.insert(n, v("0.10.0"));
    }
    let order = Order {
        priority: vec![Pin::Issue(8), Pin::Issue(3)],
        epics: vec![1],
        loose: vec![7, 8],
    };
    let b = release::board(&order, &vw, &three(), &Facts::default());
    let marked: Vec<(Pin, bool)> = b
        .current
        .iter()
        .map(|u| (u.pin.clone(), u.pinned))
        .collect();
    assert_eq!(
        marked,
        [
            (Pin::Issue(8), true),
            (Pin::Epic(1), true),
            (Pin::Issue(7), false)
        ]
    );
    assert_eq!(b.load(Slot::Current), 1);
    // In JSON a unit says it is pinned only when it is.
    let json = serde_json::to_value(&b.current).unwrap();
    assert_eq!(json[0]["pinned"], true);
    assert!(json[2].get("pinned").is_none());
}

#[test]
fn a_part_joins_its_epics_release() {
    let mut vw = view(
        vec![(1, vec![(2, State::CanStart), (3, State::CanStart)])],
        vec![],
    );
    vw.releases.insert(1, v("0.11.0"));
    vw.releases.insert(2, v("0.11.0"));
    assert_eq!(
        strays(&vw, &three()),
        vec![Write {
            issue: 3,
            to: v("0.11.0"),
        }]
    );
}

#[test]
fn parts_spread_over_releases_join_the_epic() {
    let mut vw = view(
        vec![(1, vec![(2, State::CanStart), (3, State::CanStart)])],
        vec![],
    );
    vw.releases.insert(2, v("0.12.0"));
    vw.releases.insert(3, v("0.10.0"));
    let to = v("0.10.0");
    assert_eq!(
        strays(&vw, &three()),
        vec![Write { issue: 1, to }, Write { issue: 2, to }]
    );
}

#[test]
fn an_epic_and_parts_in_none_go_to_the_backlog_together() {
    let vw = view(vec![(1, vec![(2, State::CanStart)])], vec![]);
    let to = v("0.12.0");
    assert_eq!(
        strays(&vw, &three()),
        vec![Write { issue: 1, to }, Write { issue: 2, to }]
    );
}

#[test]
fn issues_in_a_milestone_that_is_no_slot_are_left_alone() {
    let mut vw = view(
        vec![(1, vec![(2, State::CanStart), (3, State::CanStart)])],
        vec![(7, State::CanStart)],
    );
    vw.releases.insert(2, v("0.9.0"));
    vw.releases.insert(7, v("0.9.0"));
    assert!(strays(&vw, &three()).is_empty());
    let order = Order {
        priority: vec![],
        epics: vec![1],
        loose: vec![7],
    };
    assert_eq!(
        release::board(&order, &vw, &three(), &Facts::default()),
        Board::default()
    );
}

#[test]
fn the_board_reads_stages_order_and_finished_parts() {
    let mut vw = view(
        vec![
            (1, vec![(2, State::Running), (3, State::CanStart)]),
            (4, vec![(5, State::NeedsApproval)]),
        ],
        vec![
            (7, State::InReview),
            (8, State::CanStart),
            (9, State::Stuck(90)),
        ],
    );
    for n in [1, 4, 7, 8, 9] {
        vw.releases.insert(n, v("0.10.0"));
    }
    let order = Order {
        priority: vec![Pin::Issue(8), Pin::Issue(5)],
        epics: vec![1, 4],
        loose: vec![7, 8, 9],
    };
    let facts = Facts {
        finished: [(1, vec![6])].into_iter().collect(),
        urgent: [3, 9].into_iter().collect(),
    };
    let b = release::board(&order, &vw, &three(), &facts);
    assert_eq!(
        pins(&b, Slot::Current),
        vec![
            Pin::Issue(8),
            Pin::Epic(4),
            Pin::Epic(1),
            Pin::Issue(7),
            Pin::Issue(9)
        ]
    );
    let e1 = &b.current[2];
    assert_eq!(e1.tickets, vec![done(6), busy(2), hot(3)]);
    assert_eq!(b.current[3].tickets, vec![review(7)]);
    // A stopped pull request waits on a person: it is not frozen, and it
    // is urgent, as the prototype's stopped stage.
    assert_eq!(b.current[4].tickets, vec![hot(9)]);
    assert!(!underway(&vw, 7));
    assert!(in_review(&vw, 7));
    assert!(!underway(&vw, 8));
    assert!(!in_review(&vw, 8));
    assert!(!underway(&vw, 9));
    assert!(!in_review(&vw, 9));
}

#[test]
fn a_refresh_of_a_ticket_in_review_is_work_under_way() {
    let mut vw = view(vec![], vec![(7, State::InReview)]);
    vw.working.insert(7);
    assert!(underway(&vw, 7));
    assert!(!in_review(&vw, 7));
}

#[test]
fn a_cycle_on_its_pull_request_is_work_under_way() {
    let mut vw = view(vec![], vec![(7, State::CanStart), (8, State::CanStart)]);
    vw.working.insert(7);
    vw.refreshing.insert(8, 80);
    assert!(underway(&vw, 7));
    assert!(underway(&vw, 8));
}

// What is urgent.

#[test]
fn urgent_is_a_problem_a_pause_a_wait_on_a_person_or_the_label() {
    let none = BTreeSet::new();
    let ok = State::CanStart;
    let hold = Hold {
        by: "someone".into(),
        reason: "waits on a decision".into(),
        waited_on: vec![],
    };
    assert!(release::urgent(
        &Now::Queued,
        &ok,
        &["bug"].into_iter().collect(),
        None
    ));
    assert!(release::urgent(&Now::Queued, &ok, &none, Some("Bug")));
    assert!(release::urgent(
        &Now::Queued,
        &ok,
        &["urgent"].into_iter().collect(),
        None
    ));
    assert!(release::urgent(&Now::NeedsPerson, &ok, &none, None));
    assert!(release::urgent(&Now::Question, &ok, &none, None));
    assert!(release::urgent(&Now::Held(hold), &ok, &none, None));
    assert!(release::urgent(
        &Now::InReview,
        &State::Stuck(5),
        &none,
        None
    ));
}

#[test]
fn waiting_for_approval_alone_is_not_urgent() {
    let none = BTreeSet::new();
    assert!(!release::urgent(
        &Now::NotReady,
        &State::NeedsApproval,
        &none,
        None
    ));
    assert!(!release::urgent(
        &Now::Queued,
        &State::CanStart,
        &none,
        Some("Feature")
    ));
    assert!(!release::urgent(
        &Now::Running,
        &State::Running,
        &none,
        None
    ));
    let bug = ["bug"].into_iter().collect();
    assert!(!release::urgent(&Now::Done, &State::CanStart, &bug, None));
}

// A person's move.

#[test]
fn a_part_moves_its_epic() {
    let b = board(vec![], vec![u(t(9))], vec![epic(1, &[t(2), t(3)])]);
    let after = place(&b, &Pin::Issue(3), Slot::Next, 0).unwrap();
    assert_eq!(pins(&after, Slot::Next), vec![Pin::Epic(1), Pin::Issue(9)]);
    assert!(after.backlog.is_empty());
}

#[test]
fn a_unit_under_way_may_be_moved_by_a_person() {
    let b = board(
        vec![],
        vec![u(t(9))],
        vec![epic(1, &[t(2), busy(3)]), u(busy(5))],
    );
    // A running ticket goes to another release.
    let after = place(&b, &Pin::Issue(5), Slot::Next, 0).unwrap();
    assert_eq!(pins(&after, Slot::Next), vec![Pin::Issue(5), Pin::Issue(9)]);
    assert_eq!(pins(&after, Slot::Backlog), vec![Pin::Epic(1)]);
    // An epic with a running part goes whole, named by any of its tickets
    // or by itself.
    for pin in [Pin::Issue(2), Pin::Issue(3), Pin::Epic(1)] {
        let after = place(&b, &pin, Slot::Next, 0).unwrap();
        assert_eq!(
            pins(&after, Slot::Next),
            vec![Pin::Epic(1), Pin::Issue(9)],
            "{pin:?}"
        );
        assert_eq!(pins(&after, Slot::Backlog), vec![Pin::Issue(5)], "{pin:?}");
    }
    // Within its own release, too.
    let after = place(&b, &Pin::Issue(5), Slot::Backlog, 0).unwrap();
    assert_eq!(
        pins(&after, Slot::Backlog),
        vec![Pin::Issue(5), Pin::Epic(1)]
    );
    assert!(place(&b, &Pin::Issue(42), Slot::Current, 0).is_err());
}

#[test]
fn an_epic_never_joins_the_current_release() {
    let b = board(
        vec![epic(7, &[t(8)])],
        vec![epic(1, &[t(2)])],
        vec![u(t(5))],
    );
    for pin in [Pin::Epic(1), Pin::Issue(2)] {
        let why = place(&b, &pin, Slot::Current, 0).unwrap_err();
        assert!(why.contains("bugs and chores"), "{why}");
    }
    // A loose ticket, a bug or a chore, may.
    let after = place(&b, &Pin::Issue(5), Slot::Current, 0).unwrap();
    assert_eq!(
        pins(&after, Slot::Current),
        vec![Pin::Issue(5), Pin::Epic(7)]
    );
    // One already in current moves within it, and out.
    assert!(place(&b, &Pin::Epic(7), Slot::Current, 5).is_ok());
    assert!(place(&b, &Pin::Epic(7), Slot::Next, 0).is_ok());
}

#[test]
fn auto_leaves_a_unit_under_way_where_it_is() {
    // Next is empty and has room for all, yet the busy units stay in the
    // backlog, and current keeps its own.
    let b = board(
        vec![u(busy(20))],
        vec![],
        vec![epic(1, &[t(2), busy(3)]), u(busy(5)), u(t(6))],
    );
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Current), vec![Pin::Issue(20)]);
    assert_eq!(pins(&p.board, Slot::Next), vec![Pin::Issue(6)]);
    assert_eq!(
        pins(&p.board, Slot::Backlog),
        vec![Pin::Epic(1), Pin::Issue(5)]
    );
    assert_eq!(moved_tickets(&p), vec![6]);
}

#[test]
fn a_unit_in_review_or_finished_may_be_moved_by_a_person() {
    let b = board(
        vec![epic(1, &[done(2), review(3), t(4)])],
        vec![],
        vec![u(review(5))],
    );
    let after = place(&b, &Pin::Issue(4), Slot::Next, 0).unwrap();
    assert_eq!(pins(&after, Slot::Next), vec![Pin::Epic(1)]);
    let after = place(&b, &Pin::Issue(5), Slot::Current, 0).unwrap();
    assert_eq!(
        pins(&after, Slot::Current),
        vec![Pin::Issue(5), Pin::Epic(1)]
    );
}

#[test]
fn an_epic_named_by_its_issue_moves_whole() {
    let b = board(vec![], vec![], vec![epic(1, &[t(2), t(3)])]);
    let after = place(&b, &Pin::Issue(1), Slot::Next, 0).unwrap();
    assert_eq!(pins(&after, Slot::Next), vec![Pin::Epic(1)]);
}

#[test]
fn an_epic_with_a_part_in_review_stays_in_auto_release() {
    let b = board(vec![], vec![], vec![epic(1, &[review(2), t(3)]), u(t(4))]);
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Backlog), vec![Pin::Epic(1)]);
    assert_eq!(pins(&p.board, Slot::Next), vec![Pin::Issue(4)]);
}

#[test]
fn at_past_the_end_is_last() {
    let b = board(loose([1, 2]), vec![], loose([3]));
    let after = place(&b, &Pin::Issue(3), Slot::Current, 99).unwrap();
    assert_eq!(issues(&after, Slot::Current), vec![1, 2, 3]);
    let after = place(&b, &Pin::Issue(2), Slot::Current, 0).unwrap();
    assert_eq!(issues(&after, Slot::Current), vec![2, 1]);
}

// The writes and the order after a plan.

#[test]
fn writes_set_each_moved_unit_to_its_new_release() {
    let b = board(
        vec![],
        vec![],
        vec![epic(1, &[t(2), t(3)]), u(t(4)), u(busy(5))],
    );
    let p = auto(&b, CAP);
    let to = v("0.11.0");
    assert_eq!(
        writes(&p, &three()),
        vec![
            Write { issue: 1, to },
            Write { issue: 2, to },
            Write { issue: 3, to },
            Write { issue: 4, to },
        ]
    );
    // A person's move into current writes its milestone, the patch one.
    let after = place(&b, &Pin::Issue(4), Slot::Current, 0).unwrap();
    let plan = Plan {
        basis: basis(&b),
        moves: vec![Moved {
            pin: Pin::Issue(4),
            from: Slot::Backlog,
            to: Slot::Current,
            tickets: 1,
            urgent: false,
        }],
        board: after,
    };
    assert_eq!(
        writes(&plan, &three()),
        vec![Write {
            issue: 4,
            to: v("0.10.0")
        }]
    );
}

#[test]
fn order_after_keeps_priority_and_follows_the_plan() {
    let b = board(
        vec![],
        vec![],
        vec![u(t(9)), epic(1, &[t(2)]), u(t(8)), epic(4, &[t(5)])],
    );
    let order = Order {
        priority: vec![Pin::Issue(8)],
        epics: vec![4, 1, 30],
        loose: vec![8, 9, 31],
    };
    let p: Plan = auto(&b, 1);
    let after = order_after(&order, &p);
    assert_eq!(after.priority, vec![Pin::Issue(8)]);
    // Next takes 9; the rest stay in the backlog, in order.
    assert_eq!(after.loose, vec![9, 8, 31]);
    assert_eq!(after.epics, vec![1, 4, 30]);
    assert!(pins(&p.board, Slot::Current).is_empty());
}

#[test]
fn order_after_auto_keeps_a_busy_epic_at_its_index() {
    // Epic 4 has a part being built: Auto release leaves it in the backlog,
    // and the order keeps it second, where it was. Epic 6 moves to next
    // and so to the front; epic 1 follows the plan around the busy one.
    let b = board(
        vec![],
        vec![],
        vec![
            epic(6, &[t(7)]),
            epic(4, &[t(5), busy(3)]),
            epic(1, &[t(2)]),
        ],
    );
    let order = Order {
        priority: vec![],
        epics: vec![6, 4, 1, 30],
        loose: vec![],
    };
    let p = auto(&b, 1);
    assert_eq!(pins(&p.board, Slot::Next), vec![Pin::Epic(6)]);
    assert_eq!(
        pins(&p.board, Slot::Backlog),
        vec![Pin::Epic(4), Pin::Epic(1)]
    );
    assert_eq!(order_after_auto(&order, &p).epics, vec![6, 4, 1, 30]);

    // The same with the busy epic first: it stays first.
    let order = Order {
        priority: vec![],
        epics: vec![4, 6, 1],
        loose: vec![],
    };
    assert_eq!(order_after_auto(&order, &p).epics, vec![4, 6, 1]);
}

#[test]
fn order_after_follows_a_person_round_a_busy_epic() {
    // Epic 4 has a part whose pull request is being refreshed. The
    // person's plan puts epic 9 first, and the busy epic follows the plan
    // as every other does.
    let before = board(
        vec![],
        vec![epic(1, &[t(2)]), epic(6, &[t(7)]), epic(4, &[busy(5)])],
        vec![epic(9, &[t(10)])],
    );
    let after = place(&before, &Pin::Epic(9), Slot::Next, 0).unwrap();
    let p = Plan {
        basis: basis(&before),
        board: after,
        moves: vec![],
    };
    let order = Order {
        priority: vec![],
        epics: vec![1, 6, 4, 9],
        loose: vec![],
    };
    assert_eq!(order_after(&order, &p).epics, vec![9, 1, 6, 4]);
}

#[test]
fn order_after_puts_a_busy_epic_where_a_person_moved_it() {
    // Epic 4 has a part being built; the person moves it to the front of
    // next, and the order takes it first.
    let before = board(
        vec![],
        vec![epic(1, &[t(2)]), epic(6, &[t(7)])],
        vec![epic(4, &[busy(5)])],
    );
    let after = place(&before, &Pin::Epic(4), Slot::Next, 0).unwrap();
    let p = Plan {
        basis: basis(&before),
        board: after,
        moves: vec![],
    };
    let order = Order {
        priority: vec![],
        epics: vec![1, 6, 4],
        loose: vec![],
    };
    assert_eq!(order_after(&order, &p).epics, vec![4, 1, 6]);
}

#[test]
fn order_after_lets_a_busy_epic_the_order_lacks_follow_the_plan() {
    let b = board(vec![epic(8, &[busy(9)]), epic(1, &[t(2)])], vec![], vec![]);
    let p = auto(&b, CAP);
    let order = Order {
        priority: vec![],
        epics: vec![1],
        loose: vec![],
    };
    assert_eq!(order_after_auto(&order, &p).epics, vec![8, 1]);
}

#[test]
fn a_plan_reads_and_writes_as_json() {
    let b = board(vec![], vec![], vec![epic(1, &[t(2)])]);
    let p = auto(&b, CAP);
    let json = serde_json::to_value(&p).unwrap();
    assert_eq!(json["moves"][0]["pin"], serde_json::json!({"epic": 1}));
    assert_eq!(json["moves"][0]["to"], "next");
    assert_eq!(json["board"]["next"][0]["tickets"][0]["stage"], "open");
    let back: Plan = serde_json::from_value(json).unwrap();
    assert_eq!(back, p);
}

// What a pass does about the latest release.

#[test]
fn the_first_pass_takes_the_latest_release_as_handled() {
    assert_eq!(due(None, v("0.9.2")), Due::Start);
}

#[test]
fn a_patch_of_the_handled_release_is_nothing_to_do() {
    assert_eq!(due(Some(v("0.9.0")), v("0.9.0")), Due::Nothing);
    assert_eq!(due(Some(v("0.9.0")), v("0.9.3")), Due::Nothing);
    // A tag older than the one handled, as after a tag is deleted.
    assert_eq!(due(Some(v("0.10.0")), v("0.9.3")), Due::Nothing);
}

#[test]
fn a_new_minor_or_major_is_released() {
    assert_eq!(due(Some(v("0.9.0")), v("0.10.0")), Due::Released);
    assert_eq!(due(Some(v("0.9.2")), v("1.0.0")), Due::Released);
}

#[test]
fn strays_leave_out_what_is_skipped() {
    let vw = view(
        vec![(20, vec![(21, State::CanStart), (22, State::CanStart)])],
        vec![(1, State::CanStart), (7, State::CanStart)],
    );
    let all: Vec<u64> = strays(&vw, &three()).iter().map(|w| w.issue).collect();
    assert_eq!(all, vec![20, 21, 22, 1, 7]);
    let skip: BTreeSet<u64> = [1, 20].into_iter().collect();
    assert_eq!(
        strays_except(&vw, &three(), &skip),
        vec![Write {
            issue: 7,
            to: v("0.12.0"),
        }],
        "the skipped issue, and a skipped epic with its parts, stay as they are"
    );
    assert_eq!(
        strays_except(&vw, &three(), &BTreeSet::new()),
        strays(&vw, &three())
    );
}

#[test]
fn a_refill_tells_the_open_tickets_it_moved() {
    let b = board(
        vec![],
        vec![],
        vec![epic(100, &[t(1), t(2)]), u(t(3)), u(busy(4))],
    );
    let p = refill(&b, 0, 5, &BTreeSet::new()).unwrap();
    assert_eq!(moved_tickets(&p), vec![1, 2, 3]);
    let still = auto(&board(loose([1]), vec![], vec![]), CAP);
    assert!(moved_tickets(&still).is_empty());
}

#[test]
fn a_held_ticket_stands_as_one_in_review() {
    let vw = view(vec![], vec![(7, State::Held), (8, State::InReview)]);
    assert!(in_review(&vw, 7));
    assert!(in_review(&vw, 8));
}

// --- When a release is done (#1502) -----------------------------------------

fn closed(issue: u64) -> release::Member {
    release::Member {
        issue,
        open: false,
        completed: true,
        held: false,
        open_pull: None,
    }
}

fn opened(issue: u64) -> release::Member {
    release::Member {
        open: true,
        completed: false,
        ..closed(issue)
    }
}

fn not_planned(issue: u64) -> release::Member {
    release::Member {
        completed: false,
        ..closed(issue)
    }
}

use release::NotYet;

#[test]
fn a_minor_is_done_when_every_issue_is_closed_and_one_completed() {
    assert_eq!(
        release::minor_done(&[closed(9), not_planned(4), closed(3)]),
        Ok(vec![3, 9])
    );
}

#[test]
fn a_minor_with_an_open_issue_or_epic_is_not_done() {
    assert_eq!(
        release::minor_done(&[closed(1), opened(2), opened(3)]),
        Err(NotYet::Open(2))
    );
    assert_eq!(
        NotYet::Open(2).said("1.4"),
        "2 tickets in 1.4 are still open."
    );
    assert_eq!(
        NotYet::Open(1).said("1.4"),
        "1 ticket in 1.4 is still open."
    );
}

#[test]
fn an_empty_minor_or_one_of_not_planned_closes_never_rolls() {
    assert_eq!(release::minor_done(&[]), Err(NotYet::Unfinished));
    assert_eq!(
        release::minor_done(&[not_planned(1), not_planned(2)]),
        Err(NotYet::Unfinished)
    );
}

#[test]
fn a_held_ticket_keeps_a_minor_back() {
    let held = release::Member {
        held: true,
        ..closed(5)
    };
    assert_eq!(
        release::minor_done(&[closed(1), held]),
        Err(NotYet::Held(5))
    );
}

#[test]
fn a_ticket_closed_by_hand_while_its_pull_request_is_open_is_not_done() {
    let early = release::Member {
        open_pull: Some(77),
        ..closed(5)
    };
    let not_yet = release::minor_done(&[closed(1), early]);
    assert_eq!(not_yet, Err(NotYet::InReview { issue: 5, pull: 77 }));
    assert_eq!(
        not_yet.unwrap_err().said("1.4"),
        "#5 is closed, but pull request #77 for it is still open."
    );
}

#[test]
fn a_patch_is_done_when_current_is_closed_and_holds_something_new() {
    let released: BTreeSet<u64> = [1].into();
    assert_eq!(
        release::patch_done(&[closed(1), closed(4), not_planned(6)], &released),
        Ok(vec![4])
    );
    assert_eq!(
        release::patch_done(&[closed(1)], &released),
        Err(NotYet::NothingToPatch)
    );
    assert_eq!(
        release::patch_done(&[closed(4), opened(8)], &released),
        Err(NotYet::Open(1))
    );
}

#[test]
fn a_patch_looks_only_at_what_it_releases_for_holds_and_reviews() {
    let released: BTreeSet<u64> = [1].into();
    let old = release::Member {
        open_pull: Some(50),
        ..closed(1)
    };
    assert_eq!(
        release::patch_done(&[old, closed(4)], &released),
        Ok(vec![4])
    );
    let new = release::Member {
        open_pull: Some(51),
        ..closed(4)
    };
    assert_eq!(
        release::patch_done(&[old, new], &released),
        Err(NotYet::InReview { issue: 4, pull: 51 })
    );
}

#[test]
fn the_counts_say_when_to_read_the_issues() {
    assert_eq!(release::minor_may_be_done(0, 3), Ok(()));
    assert_eq!(release::minor_may_be_done(2, 3), Err(NotYet::Open(2)));
    assert_eq!(release::minor_may_be_done(0, 0), Err(NotYet::Unfinished));
    assert_eq!(release::patch_may_be_done(0, 1), Ok(()));
    assert_eq!(
        release::patch_may_be_done(0, 0),
        Err(NotYet::NothingToPatch)
    );
    assert_eq!(release::patch_may_be_done(1, 4), Err(NotYet::Open(1)));
}

#[test]
fn the_patch_rolls_first_and_one_bump_waits_at_a_time() {
    let done: Result<(), NotYet> = Ok(());
    let not: Result<(), NotYet> = Err(NotYet::Open(1));
    assert_eq!(
        release::ready(&done, &done, false),
        Some(release::Pick::Patch)
    );
    assert_eq!(
        release::ready(&not, &done, false),
        Some(release::Pick::Minor)
    );
    assert_eq!(
        release::ready(&done, &not, false),
        Some(release::Pick::Patch)
    );
    assert_eq!(release::ready(&not, &not, false), None);
    assert_eq!(release::ready(&done, &done, true), None);
}

#[test]
fn a_declined_release_rolls_again_once_what_it_holds_changes() {
    assert!(release::declined(&[3, 1], &[1, 3]));
    assert!(!release::declined(&[1, 3], &[1, 3, 4]));
    assert!(!release::declined(&[1, 3], &[1]));
}
