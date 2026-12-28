//! Every case of the spec's "The decision" and "How long a factory has been
//! held" (docs/specs/2026-10-17-industry.md), and the week it describes.

use decision::{
    Allowance, DiskHold, Factory, Pool, Priority, Report, Seconds, State, Theirs, Why, decide,
};

const DAY: Seconds = 86_400;
const HOUR: Seconds = 3_600;
const T0: Seconds = 1_760_000_000;
const STUCK_AFTER: Seconds = 1_800;

fn pool(ceiling: u32) -> Pool {
    Pool {
        ceiling,
        max_wait: DAY,
        stuck_after: STUCK_AFTER,
    }
}

/// A factory that answered, with `waiting` issues it could start and
/// nothing else to say.
fn up(name: &str, priority: Priority, running: u32, waiting: u32) -> Factory {
    Factory {
        name: name.into(),
        priority,
        running,
        report: Some(Report {
            waiting,
            startable: waiting,
            ..Report::default()
        }),
        budget_spent: false,
        disk_held: None,
        wip: None,
        waiting_review: None,
        sandboxes: 0,
        theirs: None,
    }
}

/// `f` under a limit industry did not set, that lets it start `starts`.
fn under_theirs(mut f: Factory, starts: u32) -> Factory {
    f.theirs = Some(Theirs {
        starts,
        plan: false,
    });
    f
}

/// Such a factory gets no slot, whatever its priority and whatever holds the
/// rest; what it may start is taken from the room of the others, and what
/// it is allowed is said as the limit says it.
#[test]
fn a_limit_industry_did_not_set_takes_its_room_and_no_slot() {
    for (ceiling, starts, left) in [(4, 0, 3), (4, 2, 1), (4, 3, 0), (4, u32::MAX, 0), (1, 1, 0)] {
        for change in [|f| f, at_budget, disk_held] {
            let a = under_theirs(change(up("a", Priority::High, 1, 5)), starts);
            let b = up("b", Priority::Low, 0, 5);
            let d = decide(&pool(ceiling), &[a, b], &State::default(), T0);
            assert_eq!(
                *get(&d, "a"),
                Allowance {
                    cycles: starts.saturating_add(1),
                    plan: false,
                    slots: 0,
                    why: Why::NotOurs,
                },
                "{ceiling} {starts}"
            );
            assert_eq!(get(&d, "b").slots, left, "{ceiling} {starts}");
        }
    }
}

/// Down, it still counts at that limit; and time under it is no time held
/// for priority nor time stuck.
#[test]
fn a_limit_industry_did_not_set_counts_when_down_and_runs_no_clock() {
    let a = under_theirs(down("a", Priority::Normal, 1), 2);
    let b = up("b", Priority::Normal, 0, 5);
    let d = decide(&pool(4), &[a, b], &State::default(), T0);
    assert_eq!((get(&d, "a").cycles, get(&d, "a").why), (3, Why::Down));
    assert_eq!(get(&d, "b").slots, 1);

    let a = under_theirs(roomy("a", Priority::Normal, 0, 5), 0);
    let mut state = State::default();
    for at in [T0, T0 + DAY, T0 + 2 * DAY] {
        let d = decide(
            &pool(1),
            &[a.clone(), up("b", Priority::Normal, 0, 5)],
            &state,
            at,
        );
        assert!(d.stuck.is_empty());
        let kept = &d.state.factories["a"];
        assert_eq!((kept.held, kept.stuck_for), (0, 0));
        state = d.state;
    }
}

/// A limit is known as industry's by its whole reason.
#[test]
fn industry_knows_the_reasons_it_writes() {
    for w in Why::ALL {
        assert!(Why::wrote(w.reason()), "{w:?}");
        assert!(!Why::wrote(&format!("{} ", w.reason())), "{w:?}");
        assert!(!Why::wrote(w.word()), "{w:?}");
    }
    for r in [
        "",
        "industry",
        "industry: ",
        "industry: for the demo",
        "draining",
    ] {
        assert!(!Why::wrote(r), "{r:?}");
    }
}

/// `f` at its token budget, whatever else it has to say about itself.
fn at_budget(mut f: Factory) -> Factory {
    f.budget_spent = true;
    f
}

/// A factory that did not answer: like `up`, with no report.
fn down(name: &str, priority: Priority, running: u32) -> Factory {
    Factory {
        report: None,
        ..up(name, priority, running, 0)
    }
}

fn with(mut f: Factory, change: impl FnOnce(&mut Report)) -> Factory {
    change(f.report.as_mut().expect("an up factory"));
    f
}

fn get<'a>(d: &'a decision::Decision, name: &str) -> &'a Allowance {
    &d.allowances[name]
}

fn held(state: &State, name: &str) -> Seconds {
    state.factories[name].held
}

fn stuck_for(state: &State, name: &str) -> Seconds {
    state.factories[name].stuck_for
}

use Priority::{High, Low, Normal};

// --- The decision -----------------------------------------------------------

#[test]
fn free_room_is_the_ceiling_minus_running_in_every_factory() {
    let fs = [up("a", High, 2, 5), up("b", Low, 1, 5)];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "a").slots, 1);
    assert_eq!(get(&d, "a").cycles, 3);
    assert_eq!(get(&d, "b").cycles, 1);
}

#[test]
fn a_pool_over_its_ceiling_gives_nothing_and_stops_nothing() {
    let fs = [up("a", High, 3, 5), up("b", Low, 2, 5)];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "a").cycles, 3);
    assert_eq!(get(&d, "b").cycles, 2);
    assert_eq!(get(&d, "a").why, Why::PoolFull);
}

#[test]
fn the_highest_priority_with_work_waiting_gets_the_slots() {
    let fs = [
        up("low", Low, 0, 5),
        up("high", High, 0, 5),
        up("normal", Normal, 0, 5),
    ];
    let d = decide(&pool(2), &fs, &State::default(), T0);
    assert_eq!(get(&d, "high").slots, 2);
    assert_eq!(get(&d, "normal").slots, 0);
    assert_eq!(get(&d, "normal").why, Why::Priority);
    assert_eq!(get(&d, "low").why, Why::Priority);
}

#[test]
fn slots_are_handed_out_one_at_a_time_down_the_priorities() {
    let fs = [
        up("high", High, 0, 1),
        up("normal", Normal, 0, 1),
        up("low", Low, 0, 5),
    ];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "high").slots, 1);
    assert_eq!(get(&d, "normal").slots, 1);
    assert_eq!(get(&d, "low").slots, 2);
    assert_eq!(get(&d, "high").why, Why::Given);
}

#[test]
fn a_factory_gets_no_more_than_its_own_room() {
    let fs = [
        with(up("a", High, 1, 5), |r| r.room = Some(1)),
        up("b", Low, 0, 5),
    ];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "a").cycles, 2);
    assert_eq!(get(&d, "b").slots, 2);
}

#[test]
fn ties_go_to_the_oldest_last_start() {
    let fs = [
        with(up("a", Normal, 1, 5), |r| r.last_start = Some(T0 - HOUR)),
        with(up("b", Normal, 1, 5), |r| {
            r.last_start = Some(T0 - 2 * HOUR)
        }),
    ];
    let d = decide(&pool(3), &fs, &State::default(), T0);
    assert_eq!(get(&d, "b").slots, 1);
    assert_eq!(get(&d, "a").slots, 0);
}

#[test]
fn a_factory_that_never_started_is_the_oldest_in_a_tie() {
    let fs = [
        with(up("a", Normal, 1, 5), |r| r.last_start = Some(T0 - DAY)),
        up("b", Normal, 0, 5),
    ];
    let d = decide(&pool(2), &fs, &State::default(), T0);
    assert_eq!(get(&d, "b").slots, 1);
}

#[test]
fn equals_take_turns_within_one_decision() {
    let fs = [up("a", Normal, 0, 5), up("b", Normal, 0, 5)];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "a").slots, 2);
    assert_eq!(get(&d, "b").slots, 2);
}

#[test]
fn paused_nothing_waiting_and_down_keep_what_runs_and_start_nothing() {
    let fs = [
        with(up("paused", High, 1, 5), |r| r.paused = true),
        up("idle", High, 1, 0),
        down("down", High, 1),
        up("low", Low, 0, 5),
    ];
    let d = decide(&pool(6), &fs, &State::default(), T0);
    for (name, why) in [
        ("paused", Why::Paused),
        ("idle", Why::NothingWaiting),
        ("down", Why::Down),
    ] {
        assert_eq!(get(&d, name).cycles, 1, "{name}");
        assert_eq!(get(&d, name).why, why, "{name}");
    }
    // The down factory's cycle still counts against the ceiling.
    assert_eq!(get(&d, "low").slots, 3);
}

// --- The token budget (spec, "Limits, later") -------------------------------

#[test]
fn a_factory_at_its_budget_keeps_what_runs_and_starts_nothing() {
    let fs = [at_budget(up("spent", High, 2, 5))];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "spent").cycles, 2, "what runs, and nothing more");
    assert_eq!(get(&d, "spent").slots, 0);
    assert_eq!(get(&d, "spent").why, Why::BudgetSpent);
}

#[test]
fn a_factory_at_its_budget_does_not_stop_another_one() {
    // The pool has the room; only the spent factory is held.
    let fs = [at_budget(up("spent", High, 0, 5)), up("free", Low, 0, 5)];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "spent").cycles, 0);
    assert_eq!(get(&d, "spent").why, Why::BudgetSpent);
    assert_eq!(get(&d, "free").slots, 4, "the spent one asks for none");
    assert_eq!(
        get(&d, "free").why,
        Why::PoolFull,
        "it wanted more than the pool had"
    );
}

#[test]
fn a_factory_with_room_and_no_budget_is_unchanged() {
    let fs = [up("a", High, 1, 2), up("b", Low, 0, 1)];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "a").slots, 2);
    assert_eq!(get(&d, "a").why, Why::Given);
    assert_eq!(get(&d, "b").slots, 1);
    assert_eq!(get(&d, "b").why, Why::Given);
}

#[test]
fn a_paused_factory_at_its_budget_is_still_paused() {
    // The reasons that hold a factory at what runs say so first; the budget
    // is not what a person paused it for.
    let fs = [at_budget(with(up("paused", High, 1, 5), |r| {
        r.paused = true
    }))];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "paused").why, Why::Paused);
    assert_eq!(get(&d, "paused").cycles, 1);
}

#[test]
fn a_down_factory_at_its_budget_says_it_did_not_answer() {
    // Nothing was read from the factory, so "down" is the whole of what the
    // loop knows, and it holds what runs the same way.
    let mut f = down("gone", High, 1);
    f.budget_spent = true;
    let d = decide(&pool(4), &[f], &State::default(), T0);
    assert_eq!(get(&d, "gone").why, Why::Down);
    assert_eq!(get(&d, "gone").cycles, 1);
}

#[test]
fn a_factory_at_its_budget_says_so() {
    let fs = [at_budget(up("spent", High, 0, 5))];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(get(&d, "spent").why, Why::BudgetSpent);
}

#[test]
fn the_held_clock_stops_while_a_factory_is_at_its_budget() {
    assert_eq!(stopped_by(at_budget(up("low", Low, 0, 5))), 30 + HOUR);
}

#[test]
fn a_stale_factory_does_not_hold_the_pool() {
    // A stale report counts as down, and the loop gives it no report.
    let fs = [
        Factory {
            name: "stale".into(),
            priority: High,
            running: 0,
            report: None,
            budget_spent: false,
            disk_held: None,
            wip: None,
            waiting_review: None,
            sandboxes: 0,
            theirs: None,
        },
        up("other", Normal, 0, 5),
    ];
    let d = decide(&pool(2), &fs, &State::default(), T0);
    assert_eq!(get(&d, "other").slots, 2);
    assert!(get(&d, "other").plan);
}

#[test]
fn plan_is_on_unless_the_disk_holds() {
    // Only the disk guard turns planning off; see
    // a_disk_hold_gives_every_factory_a_limit_of_0.
    let fs = [
        up("idle", Normal, 0, 0),
        up("busy", High, 2, 5),
        with(up("paused", Low, 0, 3), |r| r.paused = true),
        at_budget(up("spent", Normal, 0, 3)),
        down("gone", Normal, 1),
    ];
    let d = decide(&pool(2), &fs, &State::default(), T0);
    for name in ["idle", "busy", "paused", "spent", "gone"] {
        assert!(get(&d, name).plan, "{name}");
    }
}

#[test]
fn the_waiting_limit_beats_priority() {
    let fs = [up("high", High, 0, 5), up("low", Low, 0, 5)];
    let mut state = State::default();
    state.factories.insert(
        "low".into(),
        decision::FactoryState {
            held: DAY + 1,
            passed_over: true,
            ..Default::default()
        },
    );
    let d = decide(&pool(1), &fs, &state, T0);
    assert_eq!(get(&d, "low").slots, 1);
    assert_eq!(get(&d, "low").why, Why::WaitingLimit);
    assert_eq!(get(&d, "high").slots, 0);
}

#[test]
fn held_exactly_max_wait_is_not_yet_over_it() {
    let fs = [up("high", High, 0, 5), up("low", Low, 0, 5)];
    let mut state = State::default();
    state.factories.insert(
        "low".into(),
        decision::FactoryState {
            held: DAY,
            ..Default::default()
        },
    );
    let d = decide(&pool(1), &fs, &state, T0);
    assert_eq!(get(&d, "high").slots, 1);
}

#[test]
fn the_longest_held_goes_first_and_gets_one_slot_by_the_limit() {
    let fs = [
        up("high", High, 0, 5),
        up("low1", Low, 0, 5),
        up("low2", Low, 0, 5),
    ];
    let mut state = State::default();
    for (name, h) in [("low1", DAY + 10), ("low2", DAY + 20)] {
        state.factories.insert(
            name.into(),
            decision::FactoryState {
                held: h,
                passed_over: true,
                ..Default::default()
            },
        );
    }
    let d = decide(&pool(1), &fs, &state, T0);
    assert_eq!(get(&d, "low2").slots, 1);

    // With more room each held factory gets one slot, then priority.
    let d = decide(&pool(4), &fs, &state, T0);
    assert_eq!(get(&d, "low2").slots, 1);
    assert_eq!(get(&d, "low1").slots, 1);
    assert_eq!(get(&d, "high").slots, 2);
}

// --- How long a factory has been held ---------------------------------------

/// Two calls, 30 seconds apart, with the same factories.
fn twice(fs: &[Factory]) -> State {
    let d = decide(&pool(1), fs, &State::default(), T0);
    decide(&pool(1), fs, &d.state, T0 + 30).state
}

#[test]
fn the_clock_runs_while_a_slot_it_could_use_went_elsewhere() {
    let fs = [up("high", High, 0, 5), up("low", Low, 0, 5)];
    let state = twice(&fs);
    assert_eq!(held(&state, "low"), 30);
    assert_eq!(held(&state, "high"), 0);
}

#[test]
fn the_clock_does_not_start_when_the_pool_is_full_but_nothing_was_given() {
    // Running cycles took the room before low wanted any. That is not
    // priority taking a slot from it.
    let fs = [up("high", High, 1, 5), up("low", Low, 0, 5)];
    let state = twice(&fs);
    assert_eq!(held(&state, "low"), 0);
}

#[test]
fn the_clock_keeps_running_while_the_pool_stays_full_after_a_pass_over() {
    let d = decide(
        &pool(1),
        &[up("high", High, 0, 5), up("low", Low, 0, 5)],
        &State::default(),
        T0,
    );
    let fs = [up("high", High, 1, 5), up("low", Low, 0, 5)];
    let d = decide(&pool(1), &fs, &d.state, T0 + HOUR);
    let d = decide(&pool(1), &fs, &d.state, T0 + 2 * HOUR);
    assert_eq!(held(&d.state, "low"), 2 * HOUR);
}

/// Low is passed over at T0, then `then` holds for an hour, then the old
/// conditions return for another hour.
fn stopped_by(then: Factory) -> Seconds {
    let p = pool(1);
    let busy = [up("high", High, 0, 5), up("low", Low, 0, 5)];
    let d = decide(&p, &busy, &State::default(), T0);
    let d = decide(&p, &[up("high", High, 1, 5), then], &d.state, T0 + 30);
    let full = [up("high", High, 1, 5), up("low", Low, 0, 5)];
    let d = decide(&p, &full, &d.state, T0 + 30 + HOUR);
    let d = decide(&p, &full, &d.state, T0 + 30 + 2 * HOUR);
    held(&d.state, "low")
}

#[test]
fn the_clock_stops_while_paused() {
    let paused = with(up("low", Low, 0, 5), |r| r.paused = true);
    assert_eq!(stopped_by(paused), 30 + HOUR);
}

#[test]
fn the_clock_stops_at_the_factorys_own_limits() {
    let full = with(up("low", Low, 0, 5), |r| r.room = Some(0));
    assert_eq!(stopped_by(full), 30 + HOUR);
}

#[test]
fn the_clock_stops_with_nothing_waiting() {
    assert_eq!(stopped_by(up("low", Low, 0, 0)), 30 + HOUR);
}

#[test]
fn the_clock_stops_while_down() {
    let down = Factory {
        name: "low".into(),
        priority: Low,
        running: 0,
        report: None,
        budget_spent: false,
        disk_held: None,
        wip: None,
        waiting_review: None,
        sandboxes: 0,
        theirs: None,
    };
    assert_eq!(stopped_by(down), 30 + HOUR);
}

#[test]
fn the_clock_goes_back_to_zero_when_the_factory_starts_a_cycle() {
    let p = pool(1);
    let fs = [up("high", High, 0, 5), up("low", Low, 0, 5)];
    let d = decide(&p, &fs, &State::default(), T0);
    let d = decide(&p, &fs, &d.state, T0 + HOUR);
    assert_eq!(held(&d.state, "low"), HOUR);

    let started = with(up("low", Low, 1, 5), |r| {
        r.last_start = Some(T0 + HOUR + 10)
    });
    let d = decide(
        &p,
        &[up("high", High, 0, 5), started.clone()],
        &d.state,
        T0 + HOUR + 30,
    );
    assert_eq!(held(&d.state, "low"), 0);
    assert!(!d.state.factories["low"].passed_over);

    // The same start seen again is not a new one.
    let d = decide(
        &p,
        &[up("high", High, 0, 5), started],
        &d.state,
        T0 + 2 * HOUR,
    );
    assert_eq!(held(&d.state, "low"), 0);
}

#[test]
fn a_clock_that_went_backwards_adds_nothing() {
    let fs = [up("high", High, 0, 5), up("low", Low, 0, 5)];
    let d = decide(&pool(1), &fs, &State::default(), T0);
    let d = decide(&pool(1), &fs, &d.state, T0 + 60);
    let d = decide(&pool(1), &fs, &d.state, T0);
    assert_eq!(held(&d.state, "low"), 60);
}

#[test]
fn a_factory_gone_from_the_pool_is_gone_from_the_state() {
    let d = decide(&pool(1), &[up("a", Normal, 0, 1)], &State::default(), T0);
    let d = decide(&pool(1), &[up("b", Normal, 0, 1)], &d.state, T0 + 30);
    assert!(!d.state.factories.contains_key("a"));
}

// --- The week the spec describes --------------------------------------------

/// Simulated factories, each always busy with `waiting` issues, cycles of
/// `cycle` seconds, a decision every 30 seconds for a week. A factory
/// starts what its allowance lets it at once. Returns starts per factory.
fn week(specs: &[(&str, Priority, u32)], ceiling: u32, cycle: Seconds) -> Vec<u32> {
    let p = pool(ceiling);
    let mut ends: Vec<Vec<Seconds>> = vec![Vec::new(); specs.len()];
    let mut last: Vec<Option<Seconds>> = vec![None; specs.len()];
    let mut starts = vec![0u32; specs.len()];
    let mut state = State::default();
    let mut now = T0;
    while now < T0 + 7 * DAY {
        for e in &mut ends {
            e.retain(|&end| end > now);
        }
        let fs: Vec<Factory> = specs
            .iter()
            .enumerate()
            .map(|(i, &(name, priority, waiting))| {
                with(up(name, priority, ends[i].len() as u32, waiting), |r| {
                    r.last_start = last[i]
                })
            })
            .collect();
        let d = decide(&p, &fs, &state, now);
        state = d.state;
        for (i, &(name, _, _)) in specs.iter().enumerate() {
            while (ends[i].len() as u32) < d.allowances[name].cycles {
                ends[i].push(now + cycle);
                last[i] = Some(now);
                starts[i] += 1;
            }
        }
        now += 30;
    }
    starts
}

#[test]
fn high_and_low_both_busy_all_week_low_starts_about_one_cycle_a_day() {
    let starts = week(&[("a", High, 5), ("b", Low, 5)], 1, 2 * HOUR);
    assert!((5..=7).contains(&starts[1]), "b started {}", starts[1]);
    assert!(starts[0] > 70, "a started {}", starts[0]);
}

#[test]
fn when_high_has_nothing_waiting_low_uses_all_the_room() {
    let starts = week(&[("a", High, 0), ("b", Low, 5)], 2, 2 * HOUR);
    assert_eq!(starts[0], 0);
    assert_eq!(starts[1], 2 * 7 * 12);
}

#[test]
fn equal_priorities_alternate() {
    let starts = week(&[("a", Normal, 5), ("b", Normal, 5)], 1, 2 * HOUR);
    assert_eq!(starts[0], starts[1]);
}

// --- A factory with room that starts nothing --------------------------------

/// `up`, with room for four more by its own caps.
fn roomy(name: &str, priority: Priority, running: u32, waiting: u32) -> Factory {
    with(up(name, priority, running, waiting), |r| r.room = Some(4))
}

#[test]
fn issues_in_line_that_cannot_start_run_neither_clock() {
    // "low" is passed over, so its held clock runs.
    let p = pool(1);
    let d = decide(
        &p,
        &[roomy("high", High, 0, 5), roomy("low", Low, 0, 5)],
        &State::default(),
        T0,
    );
    assert!(d.state.factories["low"].clock);

    // Then every issue in line waits on a person: nothing is startable.
    let waiting_on_people = with(roomy("low", Low, 0, 5), |r| r.startable = 0);
    let fs = [roomy("high", High, 1, 5), waiting_on_people];
    let d = decide(&p, &fs, &d.state, T0 + HOUR);
    // The hour before this call was held, as the last call said.
    assert_eq!(held(&d.state, "low"), HOUR);
    assert_eq!(get(&d, "low").why, Why::NothingWaiting);
    assert_eq!(get(&d, "low").slots, 0);

    let d = decide(&p, &fs, &d.state, T0 + 2 * HOUR);
    assert_eq!(held(&d.state, "low"), HOUR, "the held clock stopped");
    assert_eq!(stuck_for(&d.state, "low"), 0, "and the stuck one never ran");
    assert!(d.stuck.is_empty());
}

#[test]
fn room_and_startable_issues_with_no_start_is_stuck_until_a_start() {
    let p = pool(4);
    let fs = [roomy("a", Normal, 0, 2)];
    let mut d = decide(&p, &fs, &State::default(), T0);
    assert_eq!(get(&d, "a").why, Why::Given);
    // Thirty-second turns, and no start.
    let mut now = T0;
    while now - T0 <= STUCK_AFTER {
        assert!(d.stuck.is_empty(), "not yet stuck at {}", now - T0);
        now += 30;
        d = decide(&p, &fs, &d.state, now);
    }
    assert_eq!(stuck_for(&d.state, "a"), STUCK_AFTER + 30);
    assert!(d.stuck.contains("a"), "past stuck_after");
    assert_eq!(get(&d, "a").why, Why::Given, "stuck is not held");

    // A newer start sets the stuck clock back to zero.
    let started = with(roomy("a", Normal, 1, 2), |r| r.last_start = Some(now + 10));
    let d = decide(&p, &[started], &d.state, now + 30);
    assert_eq!(stuck_for(&d.state, "a"), 0);
    assert!(d.stuck.is_empty());
}

#[test]
fn held_and_stuck_are_two_clocks() {
    // "low" is passed over for "high" and its held clock starts.
    let d = decide(
        &pool(1),
        &[roomy("high", High, 0, 5), roomy("low", Low, 0, 5)],
        &State::default(),
        T0,
    );
    // The pool grows and "low" is given all it can use, and starts nothing:
    // its held clock keeps running, as the spec says it does until a start,
    // and its stuck clock starts.
    let fs = [roomy("high", High, 1, 5), roomy("low", Low, 0, 5)];
    let d = decide(&pool(9), &fs, &d.state, T0 + HOUR);
    assert_eq!(get(&d, "low").why, Why::Given);
    let d = decide(&pool(9), &fs, &d.state, T0 + 2 * HOUR);
    assert_eq!(held(&d.state, "low"), 2 * HOUR);
    assert_eq!(stuck_for(&d.state, "low"), HOUR);
    assert_ne!(held(&d.state, "low"), stuck_for(&d.state, "low"));
}

#[test]
fn a_factory_held_for_others_is_not_stuck() {
    let p = pool(1);
    let fs = [roomy("high", High, 1, 5), roomy("low", Low, 0, 5)];
    let mut d = decide(&p, &fs, &State::default(), T0);
    d = decide(&p, &fs, &d.state, T0 + 2 * STUCK_AFTER);
    assert_eq!(get(&d, "low").why, Why::PoolFull);
    assert_eq!(stuck_for(&d.state, "low"), 0);
    assert!(d.stuck.is_empty());
}

#[test]
fn a_stuck_factory_paused_is_no_longer_stuck() {
    let p = pool(4);
    let fs = [roomy("a", Normal, 0, 2)];
    let d = decide(&p, &fs, &State::default(), T0);
    let d = decide(&p, &fs, &d.state, T0 + 2 * STUCK_AFTER);
    assert!(d.stuck.contains("a"));
    let paused = [with(roomy("a", Normal, 0, 2), |r| r.paused = true)];
    let d = decide(&p, &paused, &d.state, T0 + 2 * STUCK_AFTER + 30);
    assert!(d.stuck.is_empty());
}

#[test]
fn a_state_saved_before_the_stuck_clock_still_loads() {
    let old = r#"{"at":1760000000,"factories":{"a":{"held":60,"passed_over":true,"clock":true,"last_start":null}}}"#;
    let state: State = serde_json::from_str(old).unwrap();
    assert_eq!(state.factories["a"].held, 60);
    assert_eq!(state.factories["a"].stuck_for, 0);
}

/// `f` under the disk guard's hold.
fn disk_held(mut f: Factory) -> Factory {
    f.disk_held = Some(DiskHold::Full);
    f
}

#[test]
fn a_disk_hold_gives_every_factory_a_limit_of_0() {
    // A limit of 0 starts nothing new and stops nothing: tehas counts a
    // limit only against starts, so the two cycles of "busy" run on.
    let fs = [
        disk_held(up("busy", High, 2, 5)),
        disk_held(up("idle", Low, 0, 0)),
        disk_held(at_budget(up("spent", Normal, 1, 3))),
    ];
    let d = decide(&pool(8), &fs, &State::default(), T0);
    for name in ["busy", "idle", "spent"] {
        let a = get(&d, name);
        assert_eq!(a.why, Why::DiskHeld(DiskHold::Full), "{name}");
        assert_eq!((a.cycles, a.plan, a.slots), (0, false, 0), "{name}");
    }
}

/// A guard that is silent holds as a full disk does, and is not told as one.
#[test]
fn a_disk_hold_says_which_it_is() {
    for hold in [DiskHold::Full, DiskHold::Silent, DiskHold::Unread] {
        let mut f = up("a", Normal, 1, 3);
        f.disk_held = Some(hold);
        let d = decide(&pool(4), &[f], &State::default(), T0);
        let a = get(&d, "a");
        assert_eq!((a.why, a.cycles), (Why::DiskHeld(hold), 0));
        let full = a.why.reason().contains("over its hold line");
        assert_eq!(full, hold == DiskHold::Full, "{hold:?}");
        assert_eq!(a.why.word(), "held by the disk guard");
    }
}

#[test]
fn a_down_factory_under_a_disk_hold_says_it_did_not_answer() {
    let d = decide(
        &pool(4),
        &[disk_held(down("gone", Normal, 1))],
        &State::default(),
        T0,
    );
    assert_eq!(get(&d, "gone").why, Why::Down);
}

#[test]
fn a_disk_hold_runs_neither_the_held_nor_the_stuck_clock() {
    // Held for the disk is not held for priority, and not stuck: nothing a
    // factory or another factory does keeps it waiting.
    let room = |f: Factory| with(f, |r| r.room = Some(2));
    let fs = [
        disk_held(room(up("a", High, 0, 3))),
        disk_held(room(up("b", Low, 0, 3))),
    ];
    let mut state = State::default();
    let mut d = decide(&pool(1), &fs, &state, T0);
    for turn in 1..=100 {
        state = d.state.clone();
        d = decide(&pool(1), &fs, &state, T0 + turn * 30);
    }
    for name in ["a", "b"] {
        let s = &d.state.factories[name];
        assert_eq!((s.held, s.stuck_for), (0, 0), "{name}");
        assert!(!s.clock && !s.stuck_clock, "{name}");
    }
    assert!(d.stuck.is_empty());
}

#[test]
fn the_same_factories_get_room_again_once_the_hold_lifts() {
    let held = [
        disk_held(up("a", High, 1, 3)),
        disk_held(up("b", Low, 0, 3)),
    ];
    let d = decide(&pool(4), &held, &State::default(), T0);
    assert_eq!(get(&d, "a").cycles, 0);
    let free = [up("a", High, 1, 3), up("b", Low, 0, 3)];
    let d = decide(&pool(4), &free, &d.state, T0 + 30);
    assert_eq!(get(&d, "a").why, Why::Given);
    assert_eq!(get(&d, "a").cycles, 4);
    assert!(get(&d, "a").plan);
    assert_eq!(get(&d, "b").why, Why::Priority);
}

// --- The work-in-progress cap -------------------------------------------------

/// `f` with a `wip` of `cap` and `waiting` pull requests waiting for review,
/// or none read.
fn wip(mut f: Factory, cap: u32, waiting: Option<u32>) -> Factory {
    f.wip = Some(cap);
    f.waiting_review = waiting;
    f
}

#[test]
fn running_cycles_and_waiting_pull_requests_share_the_wip() {
    // A wip of 4, one cycle running and two pull requests waiting: one more.
    let d = decide(
        &pool(8),
        &[wip(up("a", Normal, 1, 5), 4, Some(2))],
        &State::default(),
        T0,
    );
    let a = get(&d, "a");
    assert_eq!((a.slots, a.cycles), (1, 2));
    // Given: as with its own caps, the reason names a wip only when full.
    assert_eq!(a.why, Why::Given);
}

#[test]
fn a_full_wip_starts_nothing_and_stops_nothing() {
    // More in progress than the wip: the running cycles keep running.
    let d = decide(
        &pool(8),
        &[wip(up("a", Normal, 2, 5), 3, Some(2))],
        &State::default(),
        T0,
    );
    let a = get(&d, "a");
    assert_eq!((a.slots, a.cycles), (0, 2));
    assert_eq!(a.why, Why::WipFull);
    assert!(a.plan);
}

#[test]
fn pull_requests_not_read_fill_the_wip() {
    let d = decide(
        &pool(8),
        &[wip(up("a", Normal, 0, 5), 4, None)],
        &State::default(),
        T0,
    );
    assert_eq!(get(&d, "a").slots, 0);
    assert_eq!(get(&d, "a").why, Why::WipFull);
}

#[test]
fn no_wip_is_no_cap() {
    let mut f = up("a", Normal, 0, 5);
    f.waiting_review = Some(9);
    let d = decide(&pool(3), &[f], &State::default(), T0);
    assert_eq!(get(&d, "a").slots, 3);
    assert_eq!(get(&d, "a").why, Why::PoolFull);
}

#[test]
fn room_under_the_wip_is_given_as_any_other() {
    let d = decide(
        &pool(8),
        &[wip(up("a", Normal, 0, 2), 5, Some(1))],
        &State::default(),
        T0,
    );
    assert_eq!(get(&d, "a").slots, 2);
    assert_eq!(get(&d, "a").why, Why::Given);
}

#[test]
fn slots_a_full_wip_cannot_use_go_to_the_others() {
    let fs = [
        wip(up("high", High, 0, 5), 2, Some(2)),
        up("low", Low, 0, 5),
    ];
    let d = decide(&pool(2), &fs, &State::default(), T0);
    assert_eq!(get(&d, "high").slots, 0);
    assert_eq!(get(&d, "low").slots, 2);
    assert_eq!(get(&d, "low").why, Why::PoolFull);
}

#[test]
fn a_full_wip_runs_neither_the_held_nor_the_stuck_clock() {
    // Waiting on reviews is waiting on a person, not on another factory or
    // on nothing.
    let fs = [
        wip(roomy("a", High, 0, 3), 1, Some(1)),
        roomy("b", Low, 0, 3),
    ];
    let mut d = decide(&pool(1), &fs, &State::default(), T0);
    for turn in 1..=100 {
        d = decide(&pool(1), &fs, &d.state, T0 + turn * 30);
    }
    let s = &d.state.factories["a"];
    assert_eq!((s.held, s.stuck_for), (0, 0));
    assert!(d.stuck.is_empty());
}

/// Every `Why` has both its renderings: the few words `industry status`
/// carries and the reason the factory shows. Each reason is its own, and
/// says it is industry's. The match names every variant, so a new
/// one fails here until it is in the list.
#[test]
fn every_why_has_a_word_and_a_reason() {
    let all = Why::ALL;
    let place = |w: Why| match w {
        Why::Down => 0,
        Why::Paused => 1,
        Why::NothingWaiting => 2,
        Why::AtOwnLimit => 3,
        Why::WipFull => 4,
        Why::Given => 5,
        Why::WaitingLimit => 6,
        Why::Priority => 7,
        Why::PoolFull => 8,
        Why::BudgetSpent => 9,
        Why::DiskHeld(DiskHold::Full) => 10,
        Why::DiskHeld(DiskHold::Silent) => 11,
        Why::DiskHeld(DiskHold::Unread) => 12,
        Why::NotOurs => 13,
    };
    assert!(all.iter().enumerate().all(|(i, w)| place(*w) == i));
    let words: std::collections::BTreeSet<_> = all.iter().map(|w| w.word()).collect();
    let reasons: std::collections::BTreeSet<_> = all.iter().map(|w| w.reason()).collect();
    // The three holds of the disk guard share their word.
    assert_eq!((words.len(), reasons.len()), (all.len() - 2, all.len()));
    for w in all {
        assert!(!w.word().is_empty(), "{w:?}");
        assert!(w.reason().starts_with("industry: "), "{w:?}");
        assert!(w.reason().len() > "industry: ".len(), "{w:?}");
    }
    assert_eq!(Why::WipFull.word(), "wip full");
    assert_eq!(
        Why::WipFull.reason(),
        "industry: cycles and pull requests awaiting review fill its wip"
    );
}
