//! The words the store keeps. They are written out here, since a file made
//! by one release is read by the next.

use std::fmt::{Debug, Display};
use std::str::FromStr;

use work_orders::{Kind, Relation, Role, State};

fn holds<T: FromStr + Display + PartialEq + Debug + Copy>(words: &[(T, &str)]) {
    for (value, word) in words {
        assert_eq!(value.to_string(), *word);
        assert_eq!(word.parse::<T>().ok(), Some(*value), "{word}");
    }
    for wrong in ["", "Open", "something else"] {
        assert!(wrong.parse::<T>().is_err(), "{wrong:?}");
    }
}

#[test]
fn each_word_is_written_and_read_back() {
    holds(&[
        (State::Open, "open"),
        (State::Closed, "closed"),
        (State::Merged, "merged"),
        (State::Split, "split"),
        (State::Abandoned, "abandoned"),
    ]);
    holds(&[
        (Relation::PartOf, "part-of"),
        (Relation::SplitFrom, "split-from"),
    ]);
    holds(&[(Role::Origin, "origin"), (Role::Linked, "linked")]);
    holds(&[
        (Kind::Ticket, "ticket"),
        (Kind::Blueprint, "blueprint"),
        (Kind::Change, "change"),
    ]);
}
