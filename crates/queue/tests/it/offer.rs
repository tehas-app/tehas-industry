use queue::ticket::{Hold, Ticket, may_change, may_withdraw};

fn held() -> Ticket {
    Ticket::Held(Hold {
        by: "jules".into(),
        reason: "later".into(),
        waited_on: Vec::new(),
    })
}

#[test]
fn withdraw_is_offered_until_production_starts() {
    for t in [
        Ticket::NotReady,
        Ticket::Queued,
        held(),
        Ticket::Waits(vec![3]),
        Ticket::Question,
    ] {
        assert!(may_withdraw(&t, false, false), "{t:?}");
    }
}

#[test]
fn withdraw_is_not_offered_while_a_turn_or_refresh_runs_or_after() {
    for t in [
        Ticket::Running,
        Ticket::Planning,
        Ticket::Refreshing,
        Ticket::NeedsPerson,
        Ticket::InReview,
        Ticket::Done,
    ] {
        assert!(!may_withdraw(&t, false, false), "{t:?}");
    }
}

#[test]
fn withdraw_is_not_offered_with_a_pull_request_or_once_a_cycle_started() {
    assert!(!may_withdraw(&Ticket::Queued, true, false));
    assert!(!may_withdraw(&Ticket::Question, false, true));
    assert!(!may_withdraw(&Ticket::NotReady, true, true));
}

#[test]
fn change_follows_the_lock() {
    for t in [Ticket::Running, Ticket::Planning, Ticket::Refreshing] {
        assert!(!may_change(&t), "{t:?}");
    }
    for t in [Ticket::NotReady, Ticket::Queued, held(), Ticket::Question] {
        assert!(may_change(&t), "{t:?}");
    }
}
