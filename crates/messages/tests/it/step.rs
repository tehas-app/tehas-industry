//! The states of a request, one test for each way a reading moves it.

use messages::{
    Asked, DoneWhen, Issue, Landed, QUIET, Reading, Request, State, Step, UNCLEAR, Unclear, stands,
    step,
};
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
        opened: Some(0),
        approved: Some(true),
        running: Some(false),
        in_review: Some(false),
        landed: Some(None),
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
        room: Some(None),
        unclear: None,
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

/// Every reading with all its parts: of the request's own issue, of another
/// one, and of a factory that is gone.
fn readings() -> Vec<Reading> {
    let mut asked = vec![Asked::Gone];
    for key in [5, 6] {
        for state in [
            TicketState::Open,
            TicketState::Closed(CloseReason::Done),
            TicketState::Closed(CloseReason::NotPlanned),
            TicketState::Closed(CloseReason::Duplicate(number(5))),
            TicketState::Closed(CloseReason::Duplicate(number(6))),
        ] {
            for bits in 0..16 {
                for landed in [None, Some(merged()), Some(released())] {
                    asked.push(Asked::Issue(Issue {
                        key: number(key),
                        state: state.clone(),
                        opened: Some(i64::from(bits & 8 != 0)),
                        approved: Some(bits & 1 != 0),
                        running: Some(bits & 2 != 0),
                        in_review: Some(bits & 4 != 0),
                        landed: Some(landed),
                    }));
                }
            }
        }
    }
    let mut all = Vec::new();
    for asked in asked {
        for waits in [true, false] {
            for room in [None, Some(room())] {
                for at in [AT, QUIET] {
                    all.push(Reading {
                        at,
                        waits: Some(waits),
                        asked: Some(asked.clone()),
                        unclear: None,
                        room: Some(room.clone()),
                    });
                }
            }
        }
    }
    all
}

/// `full` with one part not read, once for each part.
fn with_a_part_unread(full: &Reading) -> Vec<Reading> {
    let mut all = vec![
        Reading {
            waits: None,
            ..full.clone()
        },
        Reading {
            asked: None,
            ..full.clone()
        },
        Reading {
            room: None,
            ..full.clone()
        },
    ];
    if let Some(Asked::Issue(issue)) = &full.asked {
        let unread: [fn(&mut Issue); 5] = [
            |i| i.opened = None,
            |i| i.approved = None,
            |i| i.running = None,
            |i| i.in_review = None,
            |i| i.landed = None,
        ];
        for part in unread {
            let mut issue = issue.clone();
            part(&mut issue);
            all.push(Reading {
                asked: Some(Asked::Issue(issue)),
                ..full.clone()
            });
        }
    }
    all
}

/// Where `request` stands once `read` has nothing more to say.
fn settled(mut request: Request, read: &Reading) -> Request {
    for _ in 0..3 {
        match step(&request, read) {
            Some(step) => request = request.after(step, read),
            None => return request,
        }
    }
    panic!("it never settles: {request:?} {read:?}");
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
        approved: Some(false),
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
            approved: Some(approved),
            running: Some(true),
            ..issue()
        });
        assert_eq!(step(&at(State::Sent), &read), to(State::Building));
    }
}

#[test]
fn an_open_pr_is_in_review() {
    for running in [true, false] {
        let read = read(Issue {
            running: Some(running),
            in_review: Some(true),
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
            landed: Some(Some(merged())),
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
            landed: Some(Some(landed)),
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
        landed: Some(Some(merged())),
        ..closed(CloseReason::Done)
    });
    assert_eq!(step(&request, &read), to(State::Done(merged())));
}

#[test]
fn a_change_landed_by_a_train_is_not_declined() {
    // Its own pull request closed with no merge; the train's brought it.
    let read = read(Issue {
        in_review: Some(false),
        landed: Some(Some(merged())),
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
    // Opened again and completed between two readings: what landed is over.
    assert_eq!(
        step(
            &at(State::Merged(commit())),
            &read(closed(CloseReason::Done))
        ),
        to(answered(None))
    );
}

#[test]
fn a_duplicate_is_followed_once() {
    let first = at(State::Building);
    let followed = step(&first, &read(duplicate(6)));
    assert_eq!(followed, Some(Step::Follow(number(6))));
    let request = first.after(followed.unwrap(), &read(duplicate(6)));
    assert_eq!(request.filed(), ticket("port", 6));
    // Nothing is known of the other one yet.
    assert_eq!(request.state, State::Sent);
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
    for state in states().into_iter().filter(State::ended) {
        // Closed again already, too: it was opened in between.
        for issue in [issue(), closed(CloseReason::NotPlanned)] {
            let request = at(state.clone());
            assert_eq!(step(&request, &read(issue.clone())), None, "{state:?}");
            let again = read(Issue {
                opened: Some(1),
                ..issue
            });
            assert_eq!(step(&request, &again), to(State::Sent), "{state:?}");
            let nobody = Reading {
                waits: Some(false),
                ..again
            };
            assert_eq!(step(&request, &nobody), None, "{state:?}");
        }
    }
}

#[test]
fn an_answer_in_a_room_ends_it_with_the_link() {
    let answer = Reading {
        room: Some(Some(room())),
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
        for asked in [Some(Asked::Gone), Some(Asked::Issue(issue()))] {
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
            landed: Some(Some(released())),
            ..issue()
        })
    };
    assert_eq!(
        step(&at(State::InReview), &there),
        to(State::Done(released()))
    );
}

#[test]
fn a_read_that_fails_changes_nothing_and_is_told_once_after_the_quiet_days() {
    for request in requests() {
        for at in [AT, QUIET, i64::MAX] {
            let failed = Reading {
                at,
                ..reading(None)
            };
            let long = at.saturating_sub(request.since) >= QUIET;
            let tell = long && !request.told && !request.state.ended();
            let want = tell.then_some(Step::Tell);
            assert_eq!(step(&request, &failed), want, "{request:?}");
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
    let told = request.after(Step::Tell, &late(QUIET));
    assert_eq!((&told.state, told.since), (&State::Sent, 0));
    assert_eq!(step(&told, &late(QUIET * 9)), None);
    // A change of state starts the days anew.
    let moved = told;
    let building = |at| Reading {
        at,
        ..read(Issue {
            running: Some(true),
            ..issue()
        })
    };
    let moved = moved.after(Step::To(State::Building), &building(QUIET));
    assert_eq!(step(&moved, &building(2 * QUIET - 1)), None);
    assert_eq!(step(&moved, &building(2 * QUIET)), Some(Step::Tell));
}

/// Over every request and reading: a reading is used up by its step. One
/// opened again goes on from the start by the same reading.
#[test]
fn the_same_reading_twice_steps_once() {
    let mut steps = 0;
    for request in requests() {
        for read in readings() {
            let Some(first) = step(&request, &read) else {
                continue;
            };
            steps += 1;
            let after = request.clone().after(first, &read);
            if request.state.ended() {
                settled(after, &read);
            } else {
                assert_eq!(step(&after, &read), None, "{request:?} {read:?}");
            }
        }
    }
    assert!(steps > 0);
}

/// Over every request and reading: one that ended moves only when its own
/// issue was opened again, and only back to the start.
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
                    Some(Asked::Issue(i)) if i.key == request.issue && i.opened > Some(request.opened)
                ),
                "{request:?} {read:?}"
            );
        }
    }
    assert!(moved > 0);
}

/// Over every request and reading of its own issue: what the issue does is
/// always noticed. Where a request ends up is where one just sent would, so
/// no state before it holds it back. One that ended needs an opening for it.
#[test]
fn no_state_holds_a_request_back() {
    let mut compared = 0;
    for request in requests() {
        for read in readings() {
            let Some(Asked::Issue(issue)) = &read.asked else {
                continue;
            };
            let opened = issue.opened > Some(request.opened) && read.waits == Some(true);
            if issue.key != request.issue || (request.state.ended() && !opened) {
                continue;
            }
            compared += 1;
            let sent = Request {
                state: State::Sent,
                ..request.clone()
            };
            let (got, want) = (settled(request.clone(), &read), settled(sent, &read));
            assert_eq!(
                (&got.state, &got.issue),
                (&want.state, &want.issue),
                "{request:?} {read:?}"
            );
        }
    }
    assert!(compared > 0);
}

/// Over every request and reading: with one part not read, a request makes
/// the step that the whole reading makes, or none, or tells a person.
#[test]
fn a_part_not_read_changes_nothing() {
    for request in requests() {
        for full in readings() {
            let whole = step(&request, &full);
            for read in with_a_part_unread(&full) {
                let got = step(&request, &read);
                assert!(
                    matches!(got, None | Some(Step::Tell)) || got == whole,
                    "{request:?} {read:?}: {got:?}, and the whole {whole:?}"
                );
            }
        }
    }
}

/// The opening is what a request that ends is later held to, so none ends
/// without it.
#[test]
fn no_request_ends_on_an_issue_whose_opening_was_not_read() {
    for request in requests() {
        for mut read in readings() {
            if let Some(Asked::Issue(issue)) = &mut read.asked {
                issue.opened = None;
                let got = step(&request, &read);
                assert!(
                    matches!(got, None | Some(Step::Tell)),
                    "{request:?} {read:?}: {got:?}"
                );
            }
        }
    }
}

#[test]
fn a_change_whose_landing_was_not_read_is_not_answered() {
    let request = at(State::InReview);
    let missed = read(Issue {
        landed: None,
        ..closed(CloseReason::Done)
    });
    assert_eq!(step(&request, &missed), None);
    let found = read(Issue {
        landed: Some(Some(released())),
        ..closed(CloseReason::Done)
    });
    assert_eq!(step(&request, &found), to(State::Done(released())));
}

#[test]
fn what_landed_for_one_issue_is_not_the_next_ones() {
    let first = at(State::Merged(commit()));
    let request = first.after(Step::Follow(number(6)), &read(duplicate(6)));
    let next = read(Issue {
        key: number(6),
        ..closed(CloseReason::Done)
    });
    assert_eq!(step(&request, &next), to(answered(None)));
}

/// A reading that decides nothing though the site answered.
fn undecided() -> Reading {
    Reading {
        unclear: Some(Unclear::IssueNotShown),
        ..reading(None)
    }
}

#[test]
fn a_person_is_told_after_so_many_readings_and_once() {
    assert_eq!(UNCLEAR, 30);
    let ask = Some(Step::Ask(Unclear::IssueNotShown));
    for state in open_states() {
        for (before, want) in [
            (0, Some(Step::Count)),
            (UNCLEAR - 2, Some(Step::Count)),
            (UNCLEAR - 1, ask.clone()),
            (UNCLEAR, None),
        ] {
            let now = Request {
                unclear: before,
                ..at(state.clone())
            };
            assert_eq!(step(&now, &undecided()), want, "{state:?} {before}");
            let Some(step) = want else { continue };
            // It moves in nothing but the count.
            let counted = Request {
                unclear: before + 1,
                ..now.clone()
            };
            assert_eq!(now.after(step, &undecided()), counted);
        }
    }
}

#[test]
fn a_site_that_could_not_be_asked_neither_counts_nor_clears() {
    for unclear in [0, 5, UNCLEAR] {
        let now = Request {
            unclear,
            ..at(State::Sent)
        };
        assert_eq!(step(&now, &reading(None)), None);
    }
}

#[test]
fn a_reading_that_decides_starts_the_count_anew() {
    // It says the same state as before, so there is nothing else to do.
    let now = Request {
        unclear: 5,
        ..at(State::Sent)
    };
    let read = read(issue());
    assert_eq!(step(&now, &read), Some(Step::Clear));
    let after = now.after(Step::Clear, &read);
    assert_eq!(after, at(State::Sent));
    assert_eq!(step(&after, &read), None);
}

#[test]
fn a_request_that_is_over_asks_nobody() {
    for state in states().into_iter().filter(State::ended) {
        assert_eq!(step(&at(state), &undecided()), None);
    }
}

/// Being told of the silence is no reading that decided something.
#[test]
fn a_silence_that_is_told_keeps_the_count() {
    let silent = Reading {
        at: QUIET,
        ..reading(None)
    };
    let counted = Request {
        unclear: 7,
        since: 0,
        ..at(State::Sent)
    };
    assert_eq!(step(&counted, &silent), Some(Step::Tell));
    let after = counted.after(Step::Tell, &silent);
    assert_eq!((after.unclear, after.told, after.since), (7, true, 0));
}

/// Before anything is said of a request: what is kept of it is so by the
/// reading, and what cannot be told is not taken as so.
#[test]
fn a_request_stands_only_by_what_was_read() {
    let mut told = [0; 3];
    for request in requests() {
        for read in readings() {
            let got = stands(&request, &read);
            let next = step(&request, &read);
            match got {
                Some(true) => {
                    told[0] += 1;
                    let stays = !matches!(next, Some(Step::To(_) | Step::Follow(_)));
                    assert!(stays, "{request:?} {read:?}");
                }
                Some(false) => {
                    told[1] += 1;
                    let moves = matches!(next, Some(Step::To(_) | Step::Follow(_)));
                    assert!(moves, "{request:?} {read:?}");
                }
                None => told[2] += 1,
            }
        }
        assert_eq!(stands(&request, &reading(None)), None);
    }
    assert!(told.iter().all(|n| *n > 0), "{told:?}");
}
