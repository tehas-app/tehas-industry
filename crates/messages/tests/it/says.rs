//! What a refusal says, and what it does not.

use std::collections::HashSet;

use messages::{Id, Limit, Refusal, Visibility, says};

const HIDDEN: &str = "That factory takes no messages from here.";

fn refusals() -> Vec<Refusal> {
    let mut all = vec![
        Refusal::WrongBody,
        Refusal::Empty,
        Refusal::TooLong(5),
        Refusal::HoldsSecret,
        Refusal::NamesPrivate,
        Refusal::KeyTaken,
        Refusal::NotTaken,
        Refusal::SideNotRead,
        Refusal::OwnFactory,
        Refusal::NoReleaseYet,
        Refusal::NoTicket,
        Refusal::StillOpen(Id(1)),
        Refusal::SaidNo(Id(1)),
    ];
    all.extend(
        [
            Limit::NotesAnHour,
            Limit::NotesWaiting,
            Limit::RequestsOpen,
            Limit::RequestsADay,
        ]
        .map(|limit| Refusal::TooMany { limit, again: None }),
    );
    all
}

/// All that hangs on what the other side is, or on which names are secret.
#[test]
fn every_refusal_reads_the_same_to_a_public_sender() {
    for sender in [Some(Visibility::Public), None] {
        for refusal in [
            Refusal::NotTaken,
            Refusal::SideNotRead,
            Refusal::NamesPrivate,
        ] {
            assert_eq!(says(&refusal, sender), HIDDEN, "{refusal:?}");
        }
    }
    let private = Some(Visibility::Private);
    assert_eq!(says(&Refusal::NotTaken, private), HIDDEN);
    assert_ne!(says(&Refusal::NamesPrivate, private), HIDDEN);
    assert_ne!(says(&Refusal::SideNotRead, private), HIDDEN);
}

/// On a public repository too, once the factory takes messages from there:
/// before that, `reaches` says the one sentence, and nothing else is asked.
#[test]
fn each_refusal_is_one_sentence_of_its_own() {
    let private = Some(Visibility::Private);
    let mut seen = HashSet::new();
    for refusal in refusals() {
        let said = says(&refusal, private);
        assert!(said.ends_with('.') && said.len() > 10, "{refusal:?}");
        assert!(seen.insert(said), "{refusal:?} says {said:?} too");
        if ![Refusal::NamesPrivate, Refusal::SideNotRead].contains(&refusal) {
            assert_eq!(says(&refusal, Some(Visibility::Public)), said);
        }
    }
}
