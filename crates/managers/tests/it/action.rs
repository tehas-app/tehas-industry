//! What a manager can do, and what it never can.

use managers::{Action, Manager, Mode, NoAction, PersonOnly, action, belongs};

use crate::support::project;

#[test]
fn each_action_is_read_by_its_word() {
    for a in Action::ALL {
        assert_eq!(action(a.as_str()), Ok(a));
    }
    for word in ["", "order", "Order-Factory", "order_factory", " merge"] {
        assert_eq!(action(word), Err(NoAction::Unknown), "{word:?}");
    }
}

#[test]
fn every_person_only_word_is_refused_by_name() {
    let words = [
        "access",
        "money",
        "publish",
        "merge",
        "licence",
        "visibility",
        "real-data",
        "delete-others",
        "loosen-check",
        "change-charter",
        "start-work",
    ];
    assert_eq!(PersonOnly::ALL.map(PersonOnly::as_str), words);
    for only in PersonOnly::ALL {
        let no = action(only.as_str()).unwrap_err();
        assert_eq!(no, NoAction::PersonOnly(only));
        assert_eq!(
            no.to_string(),
            format!("{} always goes to a person", only.as_str())
        );
    }
}

#[test]
fn an_action_has_its_manager() {
    let of = |who: &Manager| -> Vec<&str> {
        let own = Action::ALL.into_iter().filter(|a| belongs(*a, who));
        own.map(Action::as_str).collect()
    };
    let project = of(&project("web"));
    assert_eq!(
        project,
        [
            "ask-details",
            "answer-fact",
            "accept-request",
            "decline-request",
            "return-request",
            "order-factory",
        ]
    );
    assert_eq!(
        of(&Manager::Program),
        [
            "ask-details",
            "answer-fact",
            "order-between",
            "plan-machine"
        ]
    );
}

#[test]
fn the_modes_are_ordered_and_read_by_their_words() {
    assert!(Mode::Off < Mode::Propose && Mode::Propose < Mode::Decide);
    for mode in Mode::ALL {
        assert_eq!(Mode::of(mode.as_str()), Some(mode));
    }
    for word in ["", "Decide", "on", "yes"] {
        assert_eq!(Mode::of(word), None, "{word:?}");
    }
}
