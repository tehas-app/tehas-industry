//! Which state may follow which.

use work_orders::{OnSet, State};

const ALL: [State; 5] = [
    State::Open,
    State::Closed,
    State::Merged,
    State::Split,
    State::Abandoned,
];

/// What leads from one state (a row) to another (a column), in the order of
/// [`ALL`]: a person's `set`, a `merge`, a `split`, nothing to do (`same`),
/// or no way (`-`). Five words are the whole input, so this is every case.
const TABLE: [[&str; 5]; 5] = [
    ["same", "set", "merge", "split", "set"],
    ["set", "same", "merge", "-", "-"],
    ["-", "-", "-", "-", "-"],
    ["-", "-", "-", "-", "-"],
    ["set", "-", "merge", "-", "same"],
];

fn way(from: State, to: State) -> &'static str {
    match (from.on_set(to), to) {
        (OnSet::Changes, _) => "set",
        (OnSet::Stays, _) => "same",
        (OnSet::Refused, State::Merged) if from.may_be_merged() => "merge",
        (OnSet::Refused, State::Split) if from.may_be_split() => "split",
        (OnSet::Refused, _) => "-",
    }
}

#[test]
fn every_pair_of_states() {
    for (from, row) in ALL.into_iter().zip(TABLE) {
        for (to, want) in ALL.into_iter().zip(row) {
            assert_eq!(way(from, to), want, "{from} to {to}");
        }
    }
}

#[test]
fn only_an_open_one_takes_others_over() {
    let may: Vec<State> = ALL.into_iter().filter(|s| s.may_survive()).collect();
    assert_eq!(may, [State::Open]);
}
