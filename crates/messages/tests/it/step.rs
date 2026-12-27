//! The states of a request, one test for each way a reading moves it.

use messages::{Asked, DoneWhen, Issue, Landed, QUIET, Reading, Request, State, Step, step};
use tehas_ports::{CloseReason, CommitId, TagName, TicketState, WebLink};

use crate::support::{filed, number, ticket};

const AT: i64 = 1_000;

fn commit() -> CommitId {
    CommitId::new("abcdef1").unwrap()
}

fn merged() -> Landed {
    Landed {
        commit: commit(),
        tag: None,
    }
}

fn released() -> Landed {
    Landed {
        tag: Some(TagName::new("v1.2.0").unwrap()),
        ..merged()
    }
}

fn room() -> WebLink {
    WebLink::new("https://example.org/rooms/7").unwrap()
}

fn answered(room: Option<WebLink>) -> State {
    State::Answered { room }
}

/// A request in `state` that is done when released, its issue number 5.
fn at(state: State) -> Request {
    Request {
        state,
        ..filed(1, &ticket("web", 1), &ticket("port", 5), &["web"])
    }
}

/// Its issue, open and approved, with nothing begun.
fn issue() -> Issue {
    Issue {
        key: number(5),
        state: TicketState::Open,
        approved: true,
        running: false,
        in_review: false,
        landed: None,
    }
}

fn closed(why: CloseReason) -> Issue {
    Issue {
        state: TicketState::Closed(why),
        ..issue()
    }
}

fn duplicate(of: u64) -> Issue {
    closed(CloseReason::Duplicate(number(of)))
}

fn reading(asked: Option<Asked>) -> Reading {
    Reading {
        at: AT,
        waits: Some(true),
        asked,
        room: None,
    }
}

fn read(issue: Issue) -> Reading {
    reading(Some(Asked::Issue(issue)))
}

fn to(state: State) -> Option<Step> {
    Some(Step::To(state))
}

/// A state of each sort.
fn states() -> Vec<State> {
    vec![
        State::Sent,
        State::WaitingApproval,
        State::Building,
        State::InReview,
        State::Merged(commit()),
        State::Unreachable,
        State::Done(released()),
        State::Declined,
        answered(None),
        answered(Some(room())),
        State::Withdrawn,
    ]
}

fn open_states() -> impl Iterator<Item = State> {
    states().into_iter().filter(|s| !s.ended())
}

/// Every reading of the request's own issue, of another one, of a factory
/// that is gone and of nothing.
fn readings() -> Vec<Reading> {
    let mut asked = vec![None, Some(Asked::Gone)];
    for key in [5, 6] {
        for state in [
            TicketState::Open,
            TicketState::Closed(CloseReason::Done),
            TicketState::Closed(CloseReason::NotPlanned),
            TicketState::Closed(CloseReason::Duplicate(number(5))),
            TicketState::Closed(CloseReason::Duplicate(number(6))),
        ] {
            for bits in 0..8 {
                for landed in [None, Some(merged()), Some(released())] {
                    asked.push(Some(Asked::Issue(Issue {
                        key: number(key),
                        state: state.clone(),
                        approved: bits & 1 != 0,
                        running: bits & 2 != 0,
                        in_review: bits & 4 != 0,
                        landed,
                    })));
                }
            }
        }
    }
    let mut all = Vec::new();
    for asked in asked {
        for waits in [None, Some(true), Some(false)] {
            for room in [None, Some(room())] {
                for at in [AT, QUIET] {
                    all.push(Reading {
                        at,
                        waits,
                        asked: asked.clone(),
                        room: room.clone(),
                    });
                }
            }
        }
    }
    all
}

/// Every request: each state, each "done when", followed or not, told or not.
fn requests() -> Vec<Request> {
    let mut all = Vec::new();
    for state in states() {
        for done in [DoneWhen::Merged, DoneWhen::Released] {
            for bits in 0..4 {
                all.push(Request {
                    done,
                    followed: bits & 1 != 0,
                    told: bits & 2 != 0,
                    ..at(state.clone())
                });
            }
        }
    }
    all
}

#[test]
fn an_issue_nobody_approved_waits_for_approval() {
    let read = read(Issue {
        approved: false,
        ..issue()
    });
    assert_eq!(step(&at(State::Sent), &read), to(State::WaitingApproval));
}

#[test]
fn an_approved_issue_waits_for_its_turn() {
    assert_eq!(step(&at(State::Sent), &read(issue())), None);
    assert_eq!(
        step(&at(State::WaitingApproval), &read(issue())),
        to(State::Sent)
    );
}

#[test]
fn a_running_cycle_is_building() {
    // Whoever started it: a cycle that runs was approved.
    for approved in [true, false] {
        let read = read(Issue {
            approved,
            running: true,
            ..issue()
        });
        assert_eq!(step(&at(State::Sent), &read), to(State::Building));
    }
}

#[test]
fn an_open_pr_is_in_review() {
    for running in [true, false] {
        let read = read(Issue {
            running,
            in_review: true,
            ..issue()
        });
        assert_eq!(step(&at(State::Building), &read), to(State::InReview));
    }
}

#[test]
fn a_merged_pr_is_merged_with_its_commit() {
    for state in [TicketState::Open, TicketState::Closed(CloseReason::Done)] {
        let read = read(Issue {
            state,
            landed: Some(merged()),
            ..issue()
        });
        assert_eq!(
            step(&at(State::InReview), &read),
            to(State::Merged(commit()))
        );
    }
}

#[test]
fn done_when_released_waits_for_the_tag() {
    let waiting = at(State::Merged(commit()));
    let landed = |landed| {
        read(Issue {
            landed: Some(landed),
            ..closed(CloseReason::Done)
        })
    };
    assert_eq!(step(&waiting, &landed(merged())), None);
    assert_eq!(
        step(&waiting, &landed(released())),
        to(State::Done(released()))
    );
}

#[test]
fn done_when_merged_is_done_at_the_merge() {
    let request = Request {
        done: DoneWhen::Merged,
        ..at(State::InReview)
    };
    let read = read(Issue {
        landed: Some(merged()),
        ..closed(CloseReason::Done)
    });
    assert_eq!(step(&request, &read), to(State::Done(merged())));
}

#[test]
fn a_change_landed_by_a_train_is_not_declined() {
    // Its own pull request closed with no merge; the train's brought it.
    let read = read(Issue {
        in_review: false,
        landed: Some(merged()),
        ..closed(CloseReason::Done)
    });
    assert_eq!(
        step(&at(State::InReview), &read),
        to(State::Merged(commit()))
    );
}

#[test]
fn an_issue_closed_as_not_planned_is_declined() {
    for state in open_states() {
        assert_eq!(
            step(&at(state.clone()), &read(closed(CloseReason::NotPlanned))),
            to(State::Declined),
            "{state:?}"
        );
    }
}

#[test]
fn an_issue_completed_with_no_change_is_answered() {
    assert_eq!(
        step(&at(State::Building), &read(closed(CloseReason::Done))),
        to(answered(None))
    );
    // A change that landed stays landed, though this reading missed it.
    assert_eq!(
        step(
            &at(State::Merged(commit())),
            &read(closed(CloseReason::Done))
        ),
        None
    );
}

#[test]
fn a_duplicate_is_followed_once() {
    let first = at(State::Building);
    let followed = step(&first, &read(duplicate(6)));
    assert_eq!(followed, Some(Step::Follow(number(6))));
    let request = first.after(followed.unwrap(), AT);
    assert_eq!(request.filed(), ticket("port", 6));
    assert_eq!(request.state, State::Building);
    let of_other = |issue| {
        read(Issue {
            key: number(6),
            ..issue
        })
    };
    assert_eq!(
        step(&request, &of_other(closed(CloseReason::NotPlanned))),
        to(State::Declined)
    );
    assert_eq!(step(&request, &of_other(duplicate(7))), to(answered(None)));
}

#[test]
fn a_duplicate_of_itself_is_answered() {
    assert_eq!(
        step(&at(State::Sent), &read(duplicate(5))),
        to(answered(None))
    );
}

#[test]
fn a_reading_of_another_issue_changes_nothing() {
    for request in requests() {
        let mut read = read(closed(CloseReason::NotPlanned));
        let Some(Asked::Issue(issue)) = &mut read.asked else {
            unreachable!()
        };
        issue.key = number(6);
        assert_eq!(step(&request, &read), None, "{request:?}");
    }
}

#[test]
fn an_issue_opened_again_goes_back_to_sent() {
    for state in [State::Done(released()), State::Declined, answered(None)] {
        assert_eq!(
            step(&at(state.clone()), &read(issue())),
            to(State::Sent),
            "{state:?}"
        );
    }
    // A change that landed can leave its issue open: nobody opened it again.
    let still_open = read(Issue {
        landed: Some(released()),
        ..issue()
    });
    assert_eq!(step(&at(State::Done(released())), &still_open), None);
    // Nobody waits for one that was withdrawn.
    assert_eq!(step(&at(State::Withdrawn), &read(issue())), None);
}

#[test]
fn an_answer_in_a_room_ends_it_with_the_link() {
    let answer = Reading {
        room: Some(room()),
        ..read(issue())
    };
    let ended = answered(Some(room()));
    assert_eq!(step(&at(State::Building), &answer), to(ended.clone()));
    // The issue is still open, which does not open the request again.
    assert_eq!(step(&at(ended), &answer), None);
}

#[test]
fn a_factory_that_is_gone_is_unreachable() {
    let gone = reading(Some(Asked::Gone));
    for state in open_states().filter(|s| *s != State::Unreachable) {
        assert_eq!(
            step(&at(state.clone()), &gone),
            to(State::Unreachable),
            "{state:?}"
        );
    }
    assert_eq!(step(&at(State::Unreachable), &gone), None);
    assert_eq!(
        step(&at(State::Unreachable), &read(issue())),
        to(State::Sent)
    );
}

#[test]
fn a_ticket_that_waits_no_more_withdraws_its_request() {
    for state in open_states() {
        for asked in [None, Some(Asked::Gone), Some(Asked::Issue(issue()))] {
            let over = Reading {
                waits: Some(false),
                ..reading(asked)
            };
            assert_eq!(
                step(&at(state.clone()), &over),
                to(State::Withdrawn),
                "{state:?}"
            );
        }
    }
    // What was asked for is there: it is done, and not withdrawn.
    let there = Reading {
        waits: Some(false),
        ..read(Issue {
            landed: Some(released()),
            ..issue()
        })
    };
    assert_eq!(
        step(&at(State::InReview), &there),
        to(State::Done(released()))
    );
}

#[test]
fn a_read_that_fails_changes_nothing() {
    for request in requests() {
        for at in [AT, QUIET, i64::MAX] {
            let failed = Reading {
                at,
                waits: None,
                ..reading(None)
            };
            assert_eq!(step(&request, &failed), None, "{request:?}");
        }
    }
}

#[test]
fn fourteen_quiet_days_are_told_once() {
    assert_eq!(QUIET, 14 * 86_400);
    let request = at(State::Sent);
    let late = |at| Reading {
        at,
        ..read(issue())
    };
    assert_eq!(step(&request, &late(QUIET - 1)), None);
    assert_eq!(step(&request, &late(QUIET)), Some(Step::Tell));
    let told = request.after(Step::Tell, QUIET);
    assert_eq!((&told.state, told.since), (&State::Sent, 0));
    assert_eq!(step(&told, &late(QUIET * 9)), None);
    // A change of state starts the days anew.
    let moved = told.after(Step::To(State::Building), QUIET);
    let building = |at| Reading {
        at,
        ..read(Issue {
            running: true,
            ..issue()
        })
    };
    assert_eq!(step(&moved, &building(2 * QUIET - 1)), None);
    assert_eq!(step(&moved, &building(2 * QUIET)), Some(Step::Tell));
}

/// Over every request and reading: a reading is used up by its step.
#[test]
fn the_same_reading_twice_steps_once() {
    let mut steps = 0;
    for request in requests() {
        for read in readings() {
            let Some(first) = step(&request, &read) else {
                continue;
            };
            steps += 1;
            let reopened = request.state.ended();
            let mut after = request.clone().after(first.clone(), read.at);
            if reopened {
                assert_eq!(first, Step::To(State::Sent), "{request:?} {read:?}");
                if let Some(second) = step(&after, &read) {
                    after = after.after(second, read.at);
                }
            }
            assert_eq!(step(&after, &read), None, "{request:?} {read:?}");
        }
    }
    assert!(steps > 0);
}

/// Over every request and reading: one that ended moves only when its own
/// issue is read as open, and only back to the start.
#[test]
fn an_ended_request_moves_only_when_its_issue_is_opened_again() {
    let mut moved = 0;
    for request in requests().into_iter().filter(|r| r.state.ended()) {
        for read in readings() {
            let Some(got) = step(&request, &read) else {
                continue;
            };
            moved += 1;
            assert_eq!(got, Step::To(State::Sent), "{request:?} {read:?}");
            assert!(
                matches!(
                    &read.asked,
                    Some(Asked::Issue(i)) if i.key == request.issue && i.state == TicketState::Open
                ),
                "{request:?} {read:?}"
            );
        }
    }
    assert!(moved > 0);
}
