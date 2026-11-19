use std::collections::{BTreeMap, BTreeSet};

use queue::milestone::{Standing, Version};
use queue::release::{
    self, Board, CAP, Due, Facts, Moved, Plan, Slot, Slots, Stage, Ticket, Unit, Write, auto,
    basis, chosen_in, due, in_review, moved_tickets, order_after, place, refill, refill_size, roll,
    slots, strays, strays_except, to_make, underway, wants_refill, writes,
};
use queue::ticket::{Hold, Ticket as Now};
use queue::{Epic, Item, Order, Pin, State, View};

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

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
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
fn current_and_next_take_at_most_ten() {
    let b = board(vec![], vec![], loose(1..=30));
    let p = auto(&b, CAP);
    assert_eq!(p.board.load(Slot::Current), 10);
    assert_eq!(p.board.load(Slot::Next), 10);
    assert_eq!(p.board.load(Slot::Backlog), 10);
    assert_eq!(
        issues(&p.board, Slot::Backlog),
        (21..=30).collect::<Vec<_>>()
    );
}

#[test]
fn a_pinned_unit_takes_no_room_under_the_cap() {
    let mut pinned = epic(40, &[t(41), t(42), t(43)]);
    pinned.pinned = true;
    let mut backlog = vec![pinned];
    backlog.extend(loose(1..=30));
    let p = auto(&board(vec![], vec![], backlog), CAP);
    // The pin ranks first, and ten others still fit beside it.
    assert_eq!(pins(&p.board, Slot::Current)[0], Pin::Epic(40));
    assert_eq!(p.board.load(Slot::Current), 10);
    assert_eq!(issues(&p.board, Slot::Current).len(), 13);
    assert_eq!(p.board.load(Slot::Next), 10);
}

#[test]
fn the_rest_keep_their_order_dealt_in_waves() {
    let b = board(vec![], vec![], loose(1..=6));
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Current), vec![1, 3, 5]);
    assert_eq!(issues(&p.board, Slot::Next), vec![2, 4, 6]);
    assert!(p.board.backlog.is_empty());
}

#[test]
fn urgent_units_go_first_to_the_earliest_with_room() {
    let b = board(
        vec![u(busy(10))],
        vec![],
        vec![u(t(1)), u(t(2)), u(t(3)), u(hot(4))],
    );
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Current), vec![10, 4, 1, 3]);
    assert_eq!(issues(&p.board, Slot::Next), vec![2]);
}

#[test]
fn urgent_goes_to_next_when_current_is_full() {
    let full: Vec<Unit> = (1..=10).map(|n| u(busy(n))).collect();
    let b = board(full, vec![u(t(20))], vec![u(hot(30))]);
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Next), vec![30, 20]);
    assert_eq!(p.board.load(Slot::Current), 10);
}

#[test]
fn urgent_with_no_room_goes_to_the_front_of_the_backlog() {
    let cur: Vec<Unit> = (1..=10).map(|n| u(busy(n))).collect();
    let next: Vec<Unit> = (11..=20).map(|n| u(busy(n))).collect();
    let b = board(cur, next, vec![u(busy(40)), u(t(21)), u(t(22)), u(hot(39))]);
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Backlog), vec![40, 39, 21, 22]);
    assert!(p.moves.is_empty(), "nothing changed release");
}

#[test]
fn an_epic_moves_whole() {
    let b = board(vec![], vec![], vec![epic(1, &[t(2), t(3), t(4)])]);
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Current), vec![2, 3, 4]);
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
    assert_eq!(issues(&p.board, Slot::Current), vec![6]);
}

#[test]
fn finished_tickets_do_not_count_toward_the_cap() {
    let mut parts: Vec<Ticket> = (1..=8).map(done).collect();
    parts.extend([t(9), busy(10)]);
    let b = board(vec![epic(100, &parts)], vec![], loose(11..=30));
    assert_eq!(b.load(Slot::Current), 2);
    let p = auto(&b, CAP);
    assert_eq!(p.board.load(Slot::Current), 10);
    assert_eq!(p.board.current.len(), 9, "the epic and eight loose tickets");
}

#[test]
fn an_epic_bigger_than_the_room_goes_only_to_an_empty_release() {
    let big: Vec<Ticket> = (1..=12).map(t).collect();
    let b = board(vec![], vec![], vec![epic(100, &big), u(t(20))]);
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Current), vec![Pin::Epic(100)]);
    assert_eq!(issues(&p.board, Slot::Next), vec![20]);

    let b = board(vec![u(busy(30))], vec![u(busy(31))], vec![epic(100, &big)]);
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Backlog), vec![Pin::Epic(100)]);
}

#[test]
fn a_unit_that_does_not_fit_is_passed_over() {
    let cur: Vec<Unit> = (1..=9).map(|n| u(busy(n))).collect();
    let b = board(
        cur,
        vec![],
        vec![epic(100, &[t(20), t(21), t(22)]), u(t(30))],
    );
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Next), vec![Pin::Epic(100)]);
    assert_eq!(issues(&p.board, Slot::Current).last(), Some(&30));
    assert_eq!(p.board.load(Slot::Current), 10);
}

#[test]
fn the_wave_starts_at_current_after_the_urgent_ones() {
    // The urgent one lands in current; the wave still starts at current.
    let b = board(vec![], vec![], vec![u(hot(1)), u(t(2)), u(t(3))]);
    let p = auto(&b, CAP);
    assert_eq!(issues(&p.board, Slot::Current), vec![1, 2]);
    assert_eq!(issues(&p.board, Slot::Next), vec![3]);
}

#[test]
fn units_in_current_can_move_back_to_the_backlog() {
    let full: Vec<Unit> = (15..=24).map(|n| u(busy(n))).collect();
    let b = board(loose(1..=14), full, vec![]);
    let p = auto(&b, CAP);
    assert_eq!(p.board.load(Slot::Current), 10);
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
            to: Slot::Current,
            tickets: 3,
            urgent: true,
        }
    );
}

// The prototype's autoPlan (tehas-obeya `prototype/index.html`), ported
// step for step over its flat lists of tickets, so the two are held to the
// same answers.

fn proto_auto_plan(
    order: &[Vec<u64>],
    state_of: &dyn Fn(u64) -> &'static str,
    urgent: &dyn Fn(u64) -> bool,
    group_of: &dyn Fn(u64) -> String,
    cap: usize,
) -> Vec<Vec<u64>> {
    let last = order.len() - 1;
    let all: Vec<u64> = order.iter().flatten().copied().collect();
    let fixed_group: BTreeSet<String> = all
        .iter()
        .filter(|n| ["plan", "build", "review", "ship"].contains(&state_of(**n)))
        .map(|n| group_of(*n))
        .collect();
    let fixed: Vec<Vec<u64>> = order
        .iter()
        .map(|l| {
            l.iter()
                .copied()
                .filter(|n| fixed_group.contains(&group_of(*n)))
                .collect()
        })
        .collect();
    let mut units: Vec<Vec<u64>> = Vec::new();
    let mut by_key: BTreeMap<String, usize> = BTreeMap::new();
    for &n in &all {
        if fixed_group.contains(&group_of(n)) {
            continue;
        }
        let i = *by_key.entry(group_of(n)).or_insert_with(|| {
            units.push(Vec::new());
            units.len() - 1
        });
        units[i].push(n);
    }
    let load: Vec<usize> = fixed
        .iter()
        .map(|l| l.iter().filter(|n| state_of(**n) != "ship").count())
        .collect();
    let mut out: Vec<Vec<u64>> = order.iter().map(|_| Vec::new()).collect();
    let used = |out: &Vec<Vec<u64>>, ri: usize| load[ri] + out[ri].len();
    let fits = |out: &Vec<Vec<u64>>, ri: usize, u: &[u64]| {
        ri < last && (used(out, ri) + u.len() <= cap || used(out, ri) == 0)
    };
    let working: Vec<usize> = [0, 1].into_iter().filter(|k| *k < last).collect();
    let (mut front, mut back): (Vec<u64>, Vec<u64>) = (Vec::new(), Vec::new());
    for u in units.iter().filter(|u| u.iter().any(|n| urgent(*n))) {
        match working.iter().copied().find(|k| fits(&out, *k, u)) {
            None => front.extend(u),
            Some(k) => out[k].extend(u),
        }
    }
    let mut wave = 0;
    for u in units.iter().filter(|u| !u.iter().any(|n| urgent(*n))) {
        let k = [wave, 1 - wave]
            .into_iter()
            .filter(|x| working.contains(x))
            .find(|x| fits(&out, *x, u));
        match k {
            None => back.extend(u),
            Some(k) => {
                out[k].extend(u);
                wave = if k == 0 { 1 } else { 0 };
            }
        }
    }
    out[last].extend(front);
    out[last].extend(back);
    (0..order.len())
        .map(|k| {
            let busy = fixed[k].iter().copied().filter(|n| state_of(*n) != "ship");
            let done = fixed[k].iter().copied().filter(|n| state_of(*n) == "ship");
            busy.chain(out[k].iter().copied()).chain(done).collect()
        })
        .collect()
}

fn stage_of(state: &str) -> Stage {
    match state {
        "ship" => Stage::Finished,
        "plan" | "build" => Stage::Underway,
        "review" => Stage::Review,
        _ => Stage::Open,
    }
}

/// A board as the prototype draws a release: open and under way tickets in
/// work order, then the finished ones.
fn drawn(b: &Board, s: Slot) -> Vec<u64> {
    let all: Vec<Ticket> = b.get(s).iter().flat_map(|u| u.tickets.clone()).collect();
    let live = all.iter().filter(|t| t.stage != Stage::Finished);
    let finished = all.iter().filter(|t| t.stage == Stage::Finished);
    live.chain(finished).map(|t| t.issue).collect()
}

/// The prototype's sample, `index.html`: its tickets and stages, its epics
/// and releases, and the tickets in no release joined to the backlog.
struct Sample {
    stages: BTreeMap<u64, &'static str>,
    urgent: BTreeSet<u64>,
    /// Per release, epics as (epic, parts) and loose tickets as (0, [n]).
    releases: [Vec<(u64, Vec<u64>)>; 3],
}

fn sample() -> Sample {
    let stages: BTreeMap<u64, &'static str> = [
        (409, "ship"),
        (410, "ship"),
        (411, "ship"),
        (416, "ship"),
        (418, "ask"),
        (419, "queue"),
        (420, "queue"),
        (422, "ship"),
        (423, "ship"),
        (424, "review"),
        (425, "approve"),
        (427, "build"),
        (428, "queue"),
        (429, "plan"),
        (431, "stop"),
        (432, "queue"),
        (435, "review"),
        (437, "queue"),
        (440, "build"),
        (443, "queue"),
        (444, "queue"),
        (445, "queue"),
        (446, "queue"),
        (450, "queue"),
        (451, "queue"),
        (452, "queue"),
        (453, "queue"),
        (455, "queue"),
        (456, "queue"),
        (457, "queue"),
    ]
    .into_iter()
    .collect();
    // isUrgent: marked (440, 435, 455), or at stop, ask or approve.
    let marked = [440, 435, 455];
    let urgent = stages
        .iter()
        .filter(|(n, s)| marked.contains(*n) || ["stop", "ask", "approve"].contains(*s))
        .map(|(n, _)| *n)
        .collect();
    let releases = [
        vec![
            (412, vec![409, 410, 411, 427, 428, 429]),
            (415, vec![416, 418, 419, 420]),
            (421, vec![422, 423, 424]),
        ],
        vec![(430, vec![431, 432]), (436, vec![437, 451])],
        vec![
            (447, vec![445, 450]),
            (448, vec![443, 444]),
            (449, vec![452]),
            (454, vec![453, 446]),
            (0, vec![425]),
            (0, vec![435]),
            (0, vec![440]),
            (0, vec![455]),
            (0, vec![456]),
            (0, vec![457]),
        ],
    ];
    Sample {
        stages,
        urgent,
        releases,
    }
}

impl Sample {
    fn board(&self) -> Board {
        let unit = |(e, ns): &(u64, Vec<u64>)| Unit {
            pin: if *e == 0 {
                Pin::Issue(ns[0])
            } else {
                Pin::Epic(*e)
            },
            tickets: ns
                .iter()
                .map(|n| Ticket {
                    issue: *n,
                    stage: stage_of(self.stages[n]),
                    urgent: self.urgent.contains(n),
                })
                .collect(),
            pinned: false,
        };
        let [c, n, b] = &self.releases;
        board(
            c.iter().map(unit).collect(),
            n.iter().map(unit).collect(),
            b.iter().map(unit).collect(),
        )
    }

    fn order(&self) -> Vec<Vec<u64>> {
        self.releases
            .iter()
            .map(|r| r.iter().flat_map(|(_, ns)| ns.clone()).collect())
            .collect()
    }

    fn group(&self) -> BTreeMap<u64, String> {
        let mut g = BTreeMap::new();
        for (e, ns) in self.releases.iter().flatten() {
            for n in ns {
                let key = if *e == 0 {
                    format!("t{n}")
                } else {
                    format!("e{e}")
                };
                g.insert(*n, key);
            }
        }
        g
    }
}

#[test]
fn auto_agrees_with_the_prototype_on_its_sample() {
    let s = sample();
    let stages = s.stages.clone();
    let urgent = s.urgent.clone();
    let group = s.group();
    let proto = proto_auto_plan(
        &s.order(),
        &|n| stages[&n],
        &|n| urgent.contains(&n),
        &|n| group[&n].clone(),
        CAP,
    );
    // What the prototype's own autoPlan gives for its sample, run in node.
    let recorded: Vec<Vec<u64>> = vec![
        vec![
            427, 428, 429, 418, 419, 420, 424, 431, 432, 425, 409, 410, 411, 416, 422, 423,
        ],
        vec![455, 437, 451, 445, 450, 443, 444, 452, 453, 446],
        vec![435, 440, 456, 457],
    ];
    assert_eq!(proto, recorded);
    let p = auto(&s.board(), CAP);
    let got: Vec<Vec<u64>> = Slot::ALL.iter().map(|sl| drawn(&p.board, *sl)).collect();
    assert_eq!(got, recorded);
    // movesIn: 11 tickets change release, 3 of them urgent.
    assert_eq!(p.counts(), (11, 3));
}

/// A small, stable generator, so the comparison covers many boards and
/// fails the same way on every machine.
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

#[test]
fn auto_agrees_with_the_prototype_on_many_boards() {
    let states = [
        "queue", "queue", "queue", "plan", "build", "review", "ship", "stop",
    ];
    let mut rng = Lcg(7);
    for round in 0..500 {
        let mut stages: BTreeMap<u64, &'static str> = BTreeMap::new();
        let mut urgent = BTreeSet::new();
        let mut group = BTreeMap::new();
        let mut releases: [Vec<(u64, Vec<u64>)>; 3] = Default::default();
        let mut next_issue = 1;
        let units = rng.next(30);
        for _ in 0..units {
            let slot = rng.next(3) as usize;
            let size = if rng.next(3) == 0 {
                1 + rng.next(12)
            } else {
                0
            };
            let epic = if size == 0 { 0 } else { 1000 + next_issue };
            let mut ns = Vec::new();
            for _ in 0..size.max(1) {
                let n = next_issue;
                next_issue += 1;
                stages.insert(n, states[rng.next(states.len() as u64) as usize]);
                if rng.next(6) == 0 {
                    urgent.insert(n);
                }
                let key = if epic == 0 {
                    format!("t{n}")
                } else {
                    format!("e{epic}")
                };
                group.insert(n, key);
                ns.push(n);
            }
            releases[slot].push((epic, ns));
        }
        let s = Sample {
            stages: stages.clone(),
            urgent: urgent.clone(),
            releases,
        };
        let cap = [CAP, 3, 1][round % 3];
        let proto = proto_auto_plan(
            &s.order(),
            &|n| stages[&n],
            &|n| urgent.contains(&n),
            &|n| group[&n].clone(),
            cap,
        );
        let p = auto(&s.board(), cap);
        let got: Vec<Vec<u64>> = Slot::ALL.iter().map(|sl| drawn(&p.board, *sl)).collect();
        assert_eq!(got, proto, "round {round}");
    }
}

// The refill of the next release.

#[test]
fn refills_an_empty_next_from_the_backlog_up_to_size() {
    let b = board(loose(1..=3), vec![], loose(10..=20));
    let p = refill(&b, 0, 4).unwrap();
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
    let p = refill(&b, 0, 3).unwrap();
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
    let p = refill(&b, 0, 3).unwrap();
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
    let p = refill(&b, 0, 10).unwrap();
    assert_eq!(pins(&p.board, Slot::Next), vec![Pin::Epic(100)]);
    assert_eq!(p.board.load(Slot::Next), 12);
}

#[test]
fn no_refill_when_next_holds_a_ticket() {
    let b = board(vec![], loose([1]), loose([2]));
    assert!(!wants_refill(&b, 0));
    assert_eq!(refill(&b, 0, 5), None);
    let b = board(vec![], vec![epic(9, &[done(1)])], loose([2]));
    assert_eq!(refill(&b, 0, 5), None);
}

#[test]
fn no_refill_when_a_person_chose_for_next() {
    let b = board(vec![], vec![], loose([2]));
    assert!(wants_refill(&b, 0));
    assert!(!wants_refill(&b, 1));
    assert_eq!(refill(&b, 1, 5), None);
}

#[test]
fn no_refill_when_the_backlog_has_nothing_movable() {
    let b = board(vec![], vec![], vec![u(busy(1)), epic(9, &[done(2), t(3)])]);
    assert_eq!(refill(&b, 0, 5), None);
    assert_eq!(refill(&Board::default(), 0, 5), None);
}

#[test]
fn size_is_clamped_to_one_through_ten() {
    let b = board(vec![], vec![], loose(1..=20));
    assert_eq!(refill(&b, 0, 0).unwrap().board.load(Slot::Next), 1);
    assert_eq!(refill(&b, 0, 50).unwrap().board.load(Slot::Next), 10);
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
fn slots_are_the_three_after_live() {
    let open = [v("0.9.0"), v("0.10.0"), v("0.11.0"), v("0.12.0")];
    let s = slots(&open, v("0.9.1")).unwrap();
    assert_eq!(
        s,
        Slots {
            live: Some(v("0.9.0")),
            current: v("0.10.0"),
            next: v("0.11.0"),
            backlog: v("0.12.0"),
        }
    );
    assert_eq!(s.slot_of(v("0.11.0")), Some(Slot::Next));
    assert_eq!(s.slot_of(v("0.9.0")), None);
    assert_eq!(s.version(Slot::Backlog), v("0.12.0"));
}

#[test]
fn no_slots_before_three_are_open() {
    assert_eq!(
        slots(&[v("0.9.0"), v("0.10.0"), v("0.11.0")], v("0.9.0")),
        None
    );
    assert_eq!(slots(&[], v("0.9.0")), None);
}

#[test]
fn a_milestone_between_next_and_backlog_is_no_slot() {
    let open = [v("0.10.0"), v("0.11.0"), v("0.12.0"), v("0.13.0")];
    let s = slots(&open, v("0.9.0")).unwrap();
    assert_eq!(s.live, None);
    assert_eq!(s.backlog, v("0.13.0"));
    assert_eq!(s.slot_of(v("0.12.0")), None);
}

#[test]
fn roll_keeps_the_backlog_name_and_makes_next_at_its_version() {
    // 0.10.0 is out: 0.11 is current now, 0.12 the backlog.
    let open = [v("0.9.0"), v("0.10.0"), v("0.11.0"), v("0.12.0")];
    let r = roll(&open, v("0.10.0")).unwrap();
    assert_eq!(r.backlog, (v("0.12.0"), v("0.13.0")));
    assert_eq!(r.next, v("0.12.0"));
}

#[test]
fn roll_after_a_major() {
    let open = [v("1.0.0"), v("1.1.0"), v("1.2.0")];
    let r = roll(&open, v("1.0.0")).unwrap();
    assert_eq!(r.backlog, (v("1.2.0"), v("1.3.0")));
    assert_eq!(r.next, v("1.2.0"));
}

#[test]
fn no_roll_when_three_are_open() {
    let open = [v("0.10.0"), v("0.11.0"), v("0.12.0"), v("0.13.0")];
    assert_eq!(roll(&open, v("0.10.0")), None);
    assert_eq!(roll(&[v("0.10.0"), v("0.11.0")], v("0.10.0")), None);
}

#[test]
fn to_make_gives_live_current_next_backlog_from_nothing() {
    assert_eq!(
        to_make(&[], Standing::Released(v("0.9.0"))),
        vec![v("0.9.0"), v("0.10.0"), v("0.11.0"), v("0.12.0")]
    );
    assert_eq!(
        to_make(&[v("0.9.0"), v("0.10.0")], Standing::Released(v("0.9.2"))),
        vec![v("0.11.0"), v("0.12.0")]
    );
    let all = [v("0.9.0"), v("0.10.0"), v("0.11.0"), v("0.12.0")];
    assert!(to_make(&all, Standing::Released(v("0.9.0"))).is_empty());
}

#[test]
fn a_prerelease_is_live_with_three_after_it() {
    let s = Standing::Pre(v("1.0.0"));
    assert_eq!(
        to_make(&[], s),
        vec![v("1.0.0"), v("1.1.0"), v("1.2.0"), v("1.3.0")]
    );
    let open = [v("1.0.0"), v("1.1.0"), v("1.2.0"), v("1.3.0")];
    let slots = slots(&open, s.base()).unwrap();
    assert_eq!(slots.live, Some(v("1.0.0")));
    assert_eq!(slots.current, v("1.1.0"));
    // The final 1.0.0 after 1.0.0-beta.9 moves no milestone.
    assert_eq!(due(Some(v("1.0.0")), v("1.0.0")), Due::Nothing);
}

#[test]
fn without_a_release_tag_there_is_no_live_and_current_is_0_1() {
    let s = Standing::Untagged;
    assert_eq!(to_make(&[], s), vec![v("0.1.0"), v("0.2.0"), v("0.3.0")]);
    let open = [v("0.1.0"), v("0.2.0"), v("0.3.0")];
    assert!(to_make(&open, s).is_empty());
    let got = slots(&open, s.base()).unwrap();
    assert_eq!(got.live, None);
    assert_eq!(
        (got.current, got.next, got.backlog),
        (v("0.1.0"), v("0.2.0"), v("0.3.0"))
    );
    // The first pass takes 0.0 as handled; until 0.1.0 is out nothing rolls.
    assert_eq!(due(None, s.base()), Due::Start);
    assert_eq!(due(Some(s.base()), s.base()), Due::Nothing);
    // Once 0.1.0 is out: the backlog moves to 0.4, and 0.3 is the new next.
    assert_eq!(due(Some(s.base()), v("0.1.0")), Due::Released);
    let r = roll(&open, v("0.1.0")).unwrap();
    assert_eq!(r.backlog, (v("0.3.0"), v("0.4.0")));
    assert_eq!(r.next, v("0.3.0"));
}

// The board from the queue's view, and the strays.

fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("issue {issue}"),
        state,
    }
}

fn view(epics: Vec<(u64, Vec<(u64, State)>)>, loose: Vec<(u64, State)>) -> View {
    View {
        epics: epics
            .into_iter()
            .map(|(epic, parts)| {
                let parts = parts.into_iter().map(|(n, s)| item(n, s)).collect();
                (
                    epic,
                    Epic {
                        epic,
                        title: format!("epic {epic}"),
                        parts,
                    },
                )
            })
            .collect(),
        loose: loose.into_iter().map(|(n, s)| (n, item(n, s))).collect(),
        ..View::default()
    }
}

fn four() -> Slots {
    Slots {
        live: Some(v("0.9.0")),
        current: v("0.10.0"),
        next: v("0.11.0"),
        backlog: v("0.12.0"),
    }
}

#[test]
fn a_ticket_in_no_release_goes_to_the_backlog() {
    let mut vw = view(vec![], vec![(7, State::CanStart), (8, State::CanStart)]);
    vw.releases.insert(8, v("0.12.0"));
    assert_eq!(
        strays(&vw, &four()),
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
    let b = release::board(&order, &vw, &four(), &Facts::default());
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
    let b = release::board(&order, &vw, &four(), &Facts::default());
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
        strays(&vw, &four()),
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
        strays(&vw, &four()),
        vec![Write { issue: 1, to }, Write { issue: 2, to }]
    );
}

#[test]
fn an_epic_and_parts_in_none_go_to_the_backlog_together() {
    let vw = view(vec![(1, vec![(2, State::CanStart)])], vec![]);
    let to = v("0.12.0");
    assert_eq!(
        strays(&vw, &four()),
        vec![Write { issue: 1, to }, Write { issue: 2, to }]
    );
}

#[test]
fn issues_in_live_are_left_alone() {
    let mut vw = view(
        vec![(1, vec![(2, State::CanStart), (3, State::CanStart)])],
        vec![(7, State::CanStart)],
    );
    vw.releases.insert(2, v("0.9.0"));
    vw.releases.insert(7, v("0.9.0"));
    assert!(strays(&vw, &four()).is_empty());
    let order = Order {
        priority: vec![],
        epics: vec![1],
        loose: vec![7],
    };
    assert_eq!(
        release::board(&order, &vw, &four(), &Facts::default()),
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
            (7, State::Reserved),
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
    let b = release::board(&order, &vw, &four(), &facts);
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
    let mut vw = view(vec![], vec![(7, State::Reserved)]);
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
fn a_unit_under_way_is_refused() {
    let b = board(vec![], vec![], vec![epic(1, &[t(2), busy(3)]), u(busy(5))]);
    assert_eq!(
        place(&b, &Pin::Issue(2), Slot::Current, 0).unwrap_err(),
        "#3 is being worked on, so its epic stays where it is."
    );
    assert_eq!(
        place(&b, &Pin::Issue(3), Slot::Current, 0).unwrap_err(),
        "#3 is being worked on, so it stays where it is."
    );
    assert_eq!(
        place(&b, &Pin::Epic(1), Slot::Current, 0).unwrap_err(),
        "#3 is being worked on, so epic #1 stays where it is."
    );
    assert_eq!(
        place(&b, &Pin::Issue(5), Slot::Current, 0).unwrap_err(),
        "#5 is being worked on, so it stays where it is."
    );
    assert!(place(&b, &Pin::Issue(42), Slot::Current, 0).is_err());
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
    let after = place(&b, &Pin::Issue(1), Slot::Current, 0).unwrap();
    assert_eq!(pins(&after, Slot::Current), vec![Pin::Epic(1)]);
}

#[test]
fn an_epic_with_a_part_in_review_stays_in_auto_release() {
    let b = board(vec![], vec![], vec![epic(1, &[review(2), t(3)]), u(t(4))]);
    let p = auto(&b, CAP);
    assert_eq!(pins(&p.board, Slot::Backlog), vec![Pin::Epic(1)]);
    assert_eq!(pins(&p.board, Slot::Current), vec![Pin::Issue(4)]);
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
    assert_eq!(
        writes(&p, &four()),
        vec![
            Write {
                issue: 1,
                to: v("0.10.0"),
            },
            Write {
                issue: 2,
                to: v("0.10.0"),
            },
            Write {
                issue: 3,
                to: v("0.10.0"),
            },
            Write {
                issue: 4,
                to: v("0.11.0"),
            },
        ]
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
    // Current takes 9, next takes epic 1; the rest stay in the backlog.
    assert_eq!(after.loose, vec![9, 8, 31]);
    assert_eq!(after.epics, vec![1, 4, 30]);
}

#[test]
fn order_after_keeps_a_busy_epic_at_its_index() {
    // Epic 4 has a part being built: Auto release leaves it in the backlog,
    // and the order keeps it second, where it was. Epic 1 moves to current
    // and so to the front; epic 6 follows the plan around the busy one.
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
    assert_eq!(pins(&p.board, Slot::Current), vec![Pin::Epic(6)]);
    assert_eq!(pins(&p.board, Slot::Next), vec![Pin::Epic(1)]);
    // Without the rule the plan's order would put 4 after 1: [6, 1, 4, 30].
    assert_eq!(order_after(&order, &p).epics, vec![6, 4, 1, 30]);

    // The same with the busy epic first: it stays first.
    let order = Order {
        priority: vec![],
        epics: vec![4, 6, 1],
        loose: vec![],
    };
    assert_eq!(order_after(&order, &p).epics, vec![4, 6, 1]);
}

#[test]
fn order_after_keeps_a_busy_epic_when_a_person_moves_it_round_it() {
    // A refresh counts as busy, as in apply: epic 4 has a part whose pull
    // request is being refreshed, stays third, and the person's plan puts
    // epic 9 first.
    let before = board(
        vec![epic(1, &[t(2)]), epic(6, &[t(7)]), epic(4, &[busy(5)])],
        vec![],
        vec![epic(9, &[t(10)])],
    );
    let after = place(&before, &Pin::Epic(9), Slot::Current, 0).unwrap();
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
    assert_eq!(order_after(&order, &p).epics, vec![9, 1, 4, 6]);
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
    assert_eq!(order_after(&order, &p).epics, vec![8, 1]);
}

#[test]
fn a_plan_reads_and_writes_as_json() {
    let b = board(vec![], vec![], vec![epic(1, &[t(2)])]);
    let p = auto(&b, CAP);
    let json = serde_json::to_value(&p).unwrap();
    assert_eq!(json["moves"][0]["pin"], serde_json::json!({"epic": 1}));
    assert_eq!(json["moves"][0]["to"], "current");
    assert_eq!(json["board"]["current"][0]["tickets"][0]["stage"], "open");
    let back: Plan = serde_json::from_value(json).unwrap();
    assert_eq!(back, p);
}

// What a pass with Obeya does about the latest release.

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
    let all: Vec<u64> = strays(&vw, &four()).iter().map(|w| w.issue).collect();
    assert_eq!(all, vec![20, 21, 22, 1, 7]);
    let skip: BTreeSet<u64> = [1, 20].into_iter().collect();
    assert_eq!(
        strays_except(&vw, &four(), &skip),
        vec![Write {
            issue: 7,
            to: v("0.12.0"),
        }],
        "the skipped issue, and a skipped epic with its parts, stay as they are"
    );
    assert_eq!(
        strays_except(&vw, &four(), &BTreeSet::new()),
        strays(&vw, &four())
    );
}

#[test]
fn a_refill_tells_the_open_tickets_it_moved() {
    let b = board(
        vec![],
        vec![],
        vec![epic(100, &[t(1), t(2)]), u(t(3)), u(busy(4))],
    );
    let p = refill(&b, 0, 5).unwrap();
    assert_eq!(moved_tickets(&p), vec![1, 2, 3]);
    let still = auto(&board(loose([1]), vec![], vec![]), CAP);
    assert!(moved_tickets(&still).is_empty());
}
