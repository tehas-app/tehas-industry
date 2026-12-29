//! What a refusal counts for that comes after the end of its sign-in.

use workshop_auth::{Ends, Person};

fn person() -> Person {
    Person::new("jules".into(), "gho_secret".into()).opened()
}

fn key(person: &Person) -> Option<String> {
    Some(person.key().to_owned())
}

/// The refusal of a question from before the end counts. One that began after
/// it was lent no token, and neither was one of a sign-in that is not over.
#[test]
fn a_refusal_counts_from_before_the_end_alone() {
    let mut ends = Ends::default();
    let p = person();
    let before = p.looked_up();
    assert!(!ends.refused_since(&before, 1_000), "it is not over");
    ends.note(key(&p), 1_000);
    assert!(!ends.refused_since(&p.looked_up(), 1_000), "from after it");
    assert!(ends.refused_since(&before, 1_000));
    assert!(!ends.refused_since(&person().looked_up(), 1_000), "another");
}

/// Each question that was lent no token takes one answer away, and no more.
#[test]
fn an_answer_to_a_question_with_no_token_counts_for_nothing() {
    let mut ends = Ends::default();
    let p = person();
    let asked = p.looked_up();
    ends.lent_nothing(p.key());
    ends.note(key(&p), 1_000);
    for _ in 0..2 {
        ends.lent_nothing(p.key());
    }
    let answers = [(); 3].map(|()| ends.refused_since(&asked, 1_000));
    assert_eq!(answers, [false, false, true]);
}

/// What is kept of the sign-ins that ended is dropped after ten minutes, and
/// the oldest first past the most that are kept.
#[test]
fn an_end_is_kept_for_a_short_while_and_few_are() {
    for (answered, counts) in [(1_600, true), (1_601, false)] {
        let mut ends = Ends::default();
        let asked = person().looked_up();
        ends.note(key(&asked), 1_000);
        assert_eq!(ends.refused_since(&asked, answered), counts, "{answered}");
        ends.note(None, answered);
        let kept = ends.refused_since(&asked, 1_000);
        assert_eq!(kept, counts, "{answered}: it is dropped");
    }
    for (more, counts) in [(1_023, true), (1_024, false)] {
        let mut ends = Ends::default();
        let asked = person().looked_up();
        ends.note(key(&asked), 1_000);
        for n in 0..more {
            ends.note(Some(format!("another-{n}")), 1_000);
        }
        assert_eq!(ends.refused_since(&asked, 1_000), counts, "{more} more");
    }
}
