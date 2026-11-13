use concierge::gate::{ALLOWED, Look, Rounds, Seen, State, next};

const REPO: &str = "acme/web";
const NOW: i64 = 100_000;

fn tools(names: &[&str]) -> Option<Vec<String>> {
    Some(names.iter().map(|n| (*n).to_owned()).collect())
}

fn good() -> Look {
    Look {
        repo: Seen::Public,
        tools: tools(&ALLOWED),
        repo_said: Some(REPO.to_owned()),
    }
}

fn unknown() -> Look {
    Look {
        repo: Seen::Unknown,
        tools: None,
        repo_said: None,
    }
}

fn open_at(checked: i64) -> State {
    State::Open { checked }
}

fn is_open(s: &State) -> bool {
    matches!(s, State::Open { .. })
}

#[test]
fn allowed_is_the_dashboard_key_s_four() {
    assert_eq!(
        ALLOWED,
        [
            "factory_status",
            "factory_issues",
            "factory_endings",
            "factory_stats"
        ]
    );
}

#[test]
fn starts_closed() {
    assert!(!is_open(&State::default()));
}

#[test]
fn public_with_dashboard_tools_opens() {
    assert_eq!(
        next(&State::default(), &good(), REPO, NOW),
        State::Open { checked: NOW }
    );
}

#[test]
fn fewer_tools_than_allowed_open_too() {
    let look = Look {
        tools: tools(&["factory_status", "factory_issues"]),
        ..good()
    };
    assert!(is_open(&next(&State::default(), &look, REPO, NOW)));
}

#[test]
fn a_good_look_renews_an_open_gate() {
    assert_eq!(
        next(&open_at(NOW - 600), &good(), REPO, NOW),
        State::Open { checked: NOW }
    );
}

#[test]
fn private_closes_at_once() {
    let look = Look {
        repo: Seen::Private,
        ..good()
    };
    for state in [open_at(NOW), State::default()] {
        assert!(!is_open(&next(&state, &look, REPO, NOW)));
    }
}

#[test]
fn private_closes_whatever_else_is_unknown() {
    let look = Look {
        repo: Seen::Private,
        ..unknown()
    };
    assert!(!is_open(&next(&open_at(NOW), &look, REPO, NOW)));
}

#[test]
fn full_key_closes() {
    let look = Look {
        tools: tools(&["factory_status", "factory_issues", "factory_log"]),
        ..good()
    };
    assert!(!is_open(&next(&open_at(NOW), &look, REPO, NOW)));
}

#[test]
fn full_key_closes_with_the_repository_unknown() {
    let look = Look {
        tools: tools(&["factory_log"]),
        ..unknown()
    };
    assert!(!is_open(&next(&open_at(NOW), &look, REPO, NOW)));
}

#[test]
fn wrong_repo_closes() {
    let look = Look {
        repo_said: Some("acme/other".to_owned()),
        ..good()
    };
    assert!(!is_open(&next(&open_at(NOW), &look, REPO, NOW)));
}

#[test]
fn wrong_repo_closes_with_the_repository_unknown() {
    let look = Look {
        repo_said: Some("acme/other".to_owned()),
        ..unknown()
    };
    assert!(!is_open(&next(&open_at(NOW), &look, REPO, NOW)));
}

#[test]
fn unknown_keeps_open_for_30_minutes() {
    let checked = NOW - 1800;
    assert_eq!(
        next(&open_at(checked), &unknown(), REPO, NOW),
        State::Open { checked }
    );
    assert!(!is_open(&next(
        &open_at(checked - 1),
        &unknown(),
        REPO,
        NOW
    )));
}

#[test]
fn unknown_does_not_renew() {
    // A long run of unknown must reach the 30 minutes.
    let mut state = open_at(NOW);
    for minutes in (10..=30).step_by(10) {
        state = next(&state, &unknown(), REPO, NOW + minutes * 60);
        assert_eq!(state, State::Open { checked: NOW });
    }
    state = next(&state, &unknown(), REPO, NOW + 1801);
    assert!(!is_open(&state));
}

#[test]
fn unknown_does_not_open() {
    assert!(!is_open(&next(&State::default(), &unknown(), REPO, NOW)));
}

#[test]
fn a_part_of_the_look_unknown_does_not_open() {
    let parts = [
        Look {
            repo: Seen::Unknown,
            ..good()
        },
        Look {
            tools: None,
            ..good()
        },
        Look {
            repo_said: None,
            ..good()
        },
    ];
    for look in parts {
        assert!(
            !is_open(&next(&State::default(), &look, REPO, NOW)),
            "{look:?}"
        );
        assert_eq!(
            next(&open_at(NOW - 5), &look, REPO, NOW),
            open_at(NOW - 5),
            "{look:?}"
        );
    }
}

#[test]
fn closed_stays_closed_and_keeps_since() {
    let closed = next(
        &open_at(NOW),
        &Look {
            repo: Seen::Private,
            ..good()
        },
        REPO,
        NOW + 1,
    );
    let later = next(&closed, &unknown(), REPO, NOW + 500);
    assert_eq!(later, closed);
    let State::Closed { since, .. } = later else {
        panic!("{later:?}")
    };
    assert_eq!(since, NOW + 1);
}

#[test]
fn a_closed_gate_opens_on_a_good_look() {
    let closed = next(
        &open_at(NOW),
        &Look {
            repo: Seen::Private,
            ..good()
        },
        REPO,
        NOW,
    );
    assert!(is_open(&next(&closed, &good(), REPO, NOW + 600)));
}

#[test]
fn case_of_repo() {
    let look = Look {
        repo_said: Some("Acme/Web".to_owned()),
        ..good()
    };
    assert!(is_open(&next(&State::default(), &look, "acme/web", NOW)));
}

#[test]
fn why_is_a_word_of_the_service() {
    let private = Look {
        repo: Seen::Private,
        ..good()
    };
    let full = Look {
        tools: tools(&["factory_log"]),
        ..good()
    };
    let wrong = Look {
        repo_said: Some("x/y".to_owned()),
        ..good()
    };
    let word = |look: &Look| match next(&open_at(NOW), look, REPO, NOW) {
        State::Closed { why, .. } => why,
        s => panic!("{s:?}"),
    };
    assert_eq!(word(&private), "private");
    assert_eq!(word(&full), "scope");
    assert_eq!(word(&wrong), "repository");
}

const ROUNDS: Rounds = Rounds {
    every: 600,
    soonest: 60,
};

fn closed_for(why: &str) -> State {
    State::Closed {
        why: why.to_owned(),
        since: NOW - 1,
    }
}

#[test]
fn an_unanswered_gate_asks_just_after_the_allowance_renews() {
    for why in ["unchecked", "unknown"] {
        let states = [open_at(NOW), closed_for(why)];
        assert_eq!(ROUNDS.after(&states, Some(NOW + 200), NOW), 201, "{why}");
    }
}

#[test]
fn a_round_comes_no_sooner_and_no_later_than_its_bounds() {
    let states = [closed_for("unchecked")];
    assert_eq!(ROUNDS.after(&states, Some(NOW + 1), NOW), 60);
    assert_eq!(ROUNDS.after(&states, Some(NOW + 3000), NOW), 600);
}

#[test]
fn no_time_to_go_by_is_a_full_round() {
    let states = [closed_for("unchecked")];
    assert_eq!(ROUNDS.after(&states, None, NOW), 600);
}

#[test]
fn an_allowance_renewed_before_the_round_was_planned_asks_at_the_soonest() {
    // The keeper can plan its next round after the reset has passed: a late
    // plan, or a slow first round. The gate is still unanswered and the
    // allowance is back, so it asks again soon, not a whole round later.
    for why in ["unchecked", "unknown"] {
        let states = [closed_for(why)];
        assert_eq!(ROUNDS.after(&states, Some(NOW), NOW), 60, "{why}");
        assert_eq!(ROUNDS.after(&states, Some(NOW - 5), NOW), 60, "{why}");
        assert_eq!(ROUNDS.after(&states, Some(i64::MIN), NOW), 60, "{why}");
    }
}

#[test]
fn a_gate_closed_on_an_answer_waits_a_full_round() {
    for why in ["private", "scope", "repository"] {
        let states = [closed_for(why)];
        assert_eq!(ROUNDS.after(&states, Some(NOW + 200), NOW), 600, "{why}");
    }
    assert_eq!(ROUNDS.after(&[open_at(NOW)], Some(NOW + 200), NOW), 600);
    assert_eq!(ROUNDS.after(&[], Some(NOW + 200), NOW), 600);
}
