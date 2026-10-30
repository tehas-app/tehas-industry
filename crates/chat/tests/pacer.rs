use chat::pacer::{Action, Input, Pacer, REPORT_PROMPT};
use chat::rpc::ToPi;

const PASS: &str = "Run one millwright pass.";
const HOUR: i64 = 3600;

fn prompt(m: &str) -> Action {
    Action::Send(ToPi::Prompt(m.to_string()))
}

fn steer(m: &str) -> Action {
    Action::Send(ToPi::Steer(m.to_string()))
}

/// A pacer whose pi is up, idle, and has just run its first pass at `t`.
fn idle_at(t: i64) -> Pacer {
    let mut p = Pacer::new(10);
    assert!(p.on(Input::Up).is_empty());
    assert_eq!(p.on(Input::Tick(t)), vec![prompt(PASS)]);
    assert!(p.on(Input::TurnEnd).is_empty());
    p
}

#[test]
fn nothing_is_sent_before_pi_is_up() {
    let mut p = Pacer::new(10);
    assert!(p.on(Input::Tick(0)).is_empty());
    assert!(p.on(Input::Event("run 7 parked".into())).is_empty());
    assert!(p.on(Input::Admin("hello".into())).is_empty());
    assert_eq!(p.on(Input::Up), vec![prompt("hello")]);
}

#[test]
fn admin_when_idle_is_a_prompt() {
    let mut p = idle_at(0);
    assert_eq!(p.on(Input::Admin("hello".into())), vec![prompt("hello")]);
}

#[test]
fn event_and_move_when_idle_are_prompts() {
    let mut p = idle_at(0);
    assert_eq!(
        p.on(Input::Event("run 7 parked".into())),
        vec![prompt("run 7 parked")]
    );
    p.on(Input::TurnEnd);
    let note = "You moved #456 to the top of Priority.";
    assert_eq!(p.on(Input::Moved(note.into())), vec![prompt(note)]);
}

#[test]
fn admin_during_turn_is_a_steer() {
    let mut p = idle_at(0);
    p.on(Input::Admin("first".into()));
    assert_eq!(
        p.on(Input::Admin("prioritize #2".into())),
        vec![steer("prioritize #2")]
    );
}

#[test]
fn events_during_turn_batch_into_one_prompt() {
    let mut p = idle_at(0);
    p.on(Input::Admin("first".into()));
    assert!(p.on(Input::Event("run 7 parked".into())).is_empty());
    assert!(
        p.on(Input::Moved("You moved #456 to the top.".into()))
            .is_empty()
    );
    assert!(p.on(Input::Event("run 8 started".into())).is_empty());
    assert_eq!(
        p.on(Input::TurnEnd),
        vec![prompt(
            "run 7 parked\nYou moved #456 to the top.\nrun 8 started"
        )]
    );
    // The batch began a turn of its own.
    assert_eq!(p.on(Input::Admin("and?".into())), vec![steer("and?")]);
}

#[test]
fn turn_with_jobs_is_not_over() {
    let mut p = idle_at(0);
    p.on(Input::Admin("dispatch a review".into()));
    assert!(p.on(Input::Jobs(1)).is_empty());
    // pi settled, but a subagent's report is owed and will start a new run.
    assert!(p.on(Input::TurnEnd).is_empty());
    assert!(p.on(Input::Event("run 7 parked".into())).is_empty());
    assert!(p.on(Input::Tick(HOUR)).is_empty());
    // A steer, not a prompt: pi refuses a prompt while it runs, and the
    // report can start a run at any moment. A steer waits for that run.
    assert_eq!(p.on(Input::Admin("and?".into())), vec![steer("and?")]);
    // The report was handed to pi; its run has not ended yet.
    assert!(p.on(Input::Jobs(0)).is_empty());
    assert_eq!(p.on(Input::TurnEnd), vec![prompt("run 7 parked")]);
}

#[test]
fn pass_after_interval_only_when_idle() {
    let mut p = idle_at(0);
    assert!(p.on(Input::Tick(9 * 60)).is_empty());
    assert_eq!(p.on(Input::Tick(10 * 60)), vec![prompt(PASS)]);
    // Due again at 20 minutes, but a turn is running then.
    p.on(Input::TurnEnd);
    p.on(Input::Admin("hello".into()));
    assert!(p.on(Input::Tick(20 * 60)).is_empty());
    assert!(p.on(Input::TurnEnd).is_empty());
    assert_eq!(p.on(Input::Tick(21 * 60)), vec![prompt(PASS)]);
    p.on(Input::TurnEnd);
    assert!(p.on(Input::Tick(30 * 60)).is_empty());
    assert_eq!(p.on(Input::Tick(31 * 60)), vec![prompt(PASS)]);
}

#[test]
fn pass_waits_while_down() {
    let mut p = idle_at(0);
    assert_eq!(p.on(Input::Down(60)), vec![Action::Restart]);
    assert!(p.on(Input::Tick(HOUR)).is_empty());
    p.on(Input::Up);
    assert_eq!(p.on(Input::Tick(HOUR)), vec![prompt(REPORT_PROMPT)]);
    p.on(Input::TurnEnd);
    assert_eq!(p.on(Input::Tick(HOUR + 30)), vec![prompt(PASS)]);
}

#[test]
fn report_comes_an_hour_after_the_first_tick_and_each_hour_after() {
    let mut p = idle_at(0);
    assert_eq!(p.on(Input::Tick(HOUR - 30)), vec![prompt(PASS)]);
    p.on(Input::TurnEnd);
    assert_eq!(p.on(Input::Tick(HOUR)), vec![prompt(REPORT_PROMPT)]);
    p.on(Input::TurnEnd);
    assert!(p.on(Input::Tick(HOUR + 30)).is_empty());
    assert_eq!(p.on(Input::Tick(HOUR + 600)), vec![prompt(PASS)]);
    p.on(Input::TurnEnd);
    assert_eq!(p.on(Input::Tick(2 * HOUR)), vec![prompt(REPORT_PROMPT)]);
}

#[test]
fn report_waits_for_a_turn_to_end() {
    let mut p = idle_at(0);
    p.on(Input::Admin("hello".into()));
    assert!(p.on(Input::Tick(HOUR)).is_empty());
    p.on(Input::TurnEnd);
    assert_eq!(p.on(Input::Tick(HOUR + 30)), vec![prompt(REPORT_PROMPT)]);
}

#[test]
fn a_long_pass_cannot_keep_the_report_waiting() {
    let mut p = idle_at(0);
    // Every turn runs past the next pass's time, so a pass is always due.
    for t in [15 * 60, 30 * 60, 45 * 60] {
        assert_eq!(p.on(Input::Tick(t)), vec![prompt(PASS)]);
        p.on(Input::TurnEnd);
    }
    assert_eq!(p.on(Input::Tick(HOUR)), vec![prompt(REPORT_PROMPT)]);
}

#[test]
fn admin_while_down_waits_for_up() {
    let mut p = idle_at(0);
    p.on(Input::Admin("first".into()));
    assert_eq!(p.on(Input::Down(60)), vec![Action::Restart]);
    assert!(p.on(Input::Admin("are you there?".into())).is_empty());
    assert!(p.on(Input::Admin("prioritize #2".into())).is_empty());
    assert!(p.on(Input::TurnEnd).is_empty());
    assert_eq!(
        p.on(Input::Up),
        vec![prompt("are you there?\n\nprioritize #2")]
    );
}

#[test]
fn admin_before_events_after_up() {
    let mut p = idle_at(0);
    p.on(Input::Down(60));
    assert!(p.on(Input::Event("run 7 parked".into())).is_empty());
    assert!(p.on(Input::Admin("prioritize #2".into())).is_empty());
    assert!(
        p.on(Input::Moved("You moved #2 to the top.".into()))
            .is_empty()
    );
    assert_eq!(p.on(Input::Up), vec![prompt("prioritize #2")]);
    // The events, in the order they came, once the person was answered.
    assert_eq!(
        p.on(Input::TurnEnd),
        vec![prompt("run 7 parked\nYou moved #2 to the top.")]
    );
}

#[test]
fn up_without_admin_sends_events() {
    let mut p = idle_at(0);
    p.on(Input::Down(60));
    p.on(Input::Event("run 7 parked".into()));
    assert_eq!(p.on(Input::Up), vec![prompt("run 7 parked")]);
}

#[test]
fn restart_forgets_the_old_jobs() {
    let mut p = idle_at(0);
    p.on(Input::Admin("dispatch".into()));
    p.on(Input::Jobs(2));
    p.on(Input::TurnEnd);
    p.on(Input::Down(60));
    p.on(Input::Up);
    assert_eq!(p.on(Input::Admin("hello".into())), vec![prompt("hello")]);
}

#[test]
fn fifth_down_within_hour_gives_up() {
    let mut p = idle_at(0);
    for t in [100, 200, 300, 400] {
        assert_eq!(p.on(Input::Down(t)), vec![Action::Restart]);
        p.on(Input::Up);
    }
    assert_eq!(
        p.on(Input::Down(100 + HOUR - 1)),
        vec![Action::GiveUp("pi stopped 5 times within an hour".into())]
    );
    // Stopped: nothing more goes to pi, and nothing restarts it.
    assert!(p.on(Input::Admin("hello".into())).is_empty());
    assert!(p.on(Input::Up).is_empty());
    assert!(p.on(Input::Tick(10 * HOUR)).is_empty());
    assert!(p.on(Input::Down(10 * HOUR)).is_empty());
}

#[test]
fn downs_spread_over_hours_restart() {
    let mut p = idle_at(0);
    for i in 0..12 {
        assert_eq!(
            p.on(Input::Down(i * 20 * 60)),
            vec![Action::Restart],
            "down {i}"
        );
        p.on(Input::Up);
    }
}

#[test]
fn resumed_sends_the_summary_before_what_waited() {
    let mut p = idle_at(0);
    assert_eq!(p.on(Input::Down(100)), vec![Action::Restart]);
    assert!(p.on(Input::Admin("are you there".into())).is_empty());
    assert!(p.on(Input::Event("run 7 parked".into())).is_empty());
    assert_eq!(
        p.on(Input::Resumed("Where you left off: x".into())),
        vec![prompt("Where you left off: x\n\nare you there")]
    );
    assert_eq!(p.on(Input::TurnEnd), vec![prompt("run 7 parked")]);
}

#[test]
fn resumed_alone_is_one_prompt() {
    let mut p = Pacer::new(10);
    assert_eq!(
        p.on(Input::Resumed("Where you left off: x".into())),
        vec![prompt("Where you left off: x")]
    );
    // It is a turn like any other: the administrator steers it.
    assert_eq!(p.on(Input::Admin("hi".into())), vec![steer("hi")]);
}

#[test]
fn a_stranded_steer_starts_a_turn_when_idle() {
    let mut p = idle_at(0);
    assert_eq!(
        p.on(Input::Stranded),
        vec![prompt(chat::pacer::STRANDED_PROMPT)]
    );
    // That turn runs, so a second notice of the same steer starts nothing.
    assert!(p.on(Input::Stranded).is_empty());
}

#[test]
fn a_stranded_steer_waits_for_a_run_already_going() {
    let mut p = idle_at(0);
    p.on(Input::Admin("first".into()));
    // The running turn reads what is queued at its next step.
    assert!(p.on(Input::Stranded).is_empty());
    let mut p = idle_at(0);
    p.on(Input::Jobs(1));
    assert!(p.on(Input::Stranded).is_empty());
}

#[test]
fn a_stranded_steer_is_nothing_while_down() {
    let mut p = idle_at(0);
    p.on(Input::Down(10));
    assert!(p.on(Input::Stranded).is_empty());
}
