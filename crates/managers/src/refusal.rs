//! Why something is refused.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The decision is another's. A manager undoes only its own.
    NotItsOwn,
    /// The record did nothing that can be undone.
    NothingToUndo,
    /// This person could not have answered for the manager.
    MayNotUndo,
    /// The action did not step back.
    NothingToRestore,
    /// The decision was undone before.
    UndoneBefore,
    /// The question does not have 2 to 4 choices, or two read the same.
    BadChoices,
    /// The recommendation is none of the choices.
    NoRecommendation,
    /// The question asks nothing, or gives no reason.
    Empty,
    /// A question about a matter names the choice that agrees, and no other
    /// question does.
    BadAgreement,
    /// The question has no such choice.
    NoSuchChoice,
    /// The matter is not the one the question is about.
    NotItsMatter,
    /// The question goes to others than those who answer its manager.
    WrongAudience,
    /// The question ended, or its matter waits for no answer any more.
    Ended,
    /// This person may not answer it.
    MayNotAnswer,
    /// The subject changed since, or could not be read.
    Changed,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refusal::NotItsOwn => "a manager undoes only its own decisions",
            Refusal::NothingToUndo => "this record holds nothing to undo",
            Refusal::BadChoices => "a question has 2 to 4 choices, each with words of its own",
            Refusal::NoRecommendation => "a question recommends one of its choices",
            Refusal::Empty => "a question says what it asks and why",
            Refusal::BadAgreement => {
                "a question about a matter names the choice that agrees, and no other does"
            }
            Refusal::NoSuchChoice => "the question has no such choice",
            Refusal::NotItsMatter => "the question is about another matter",
            Refusal::MayNotUndo => "this person does not answer for the manager",
            Refusal::NothingToRestore => "the action did not step back",
            Refusal::UndoneBefore => "the decision was undone before",
            Refusal::WrongAudience => "the question goes to those who answer its manager",
            Refusal::Ended => "the question waits for no answer any more",
            Refusal::MayNotAnswer => "this person may not answer the question",
            Refusal::Changed => "what the question is about changed, or could not be read",
        })
    }
}

impl std::error::Error for Refusal {}
