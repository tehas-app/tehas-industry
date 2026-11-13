//! The one list of factory commands. `main.rs` parses these names and
//! `host::cli` runs them on a host, so the two must never hold different
//! lists: the tests here are what says they agree, which is the invariant the
//! hand-written array of names used to keep only by its length.

use industry::host::cli::factory_ops;
use industry::ops::Op;

#[test]
fn every_name_of_the_list_parses_back_to_its_command() {
    for (op, name) in Op::ALL {
        assert_eq!(
            Op::parse(name),
            Some(op),
            "{name} is in the list but does not parse back to it"
        );
    }
}

#[test]
fn a_word_that_is_not_a_command_is_none() {
    for word in [
        "",
        "create ",
        "Create",
        "archiv",
        "delete",
        "archive; rm -rf /",
    ] {
        assert_eq!(Op::parse(word), None, "{word} is not a command");
    }
}

#[test]
fn the_names_are_the_list_and_in_its_order() {
    let names: Vec<&str> = Op::ALL.iter().map(|(_, n)| *n).collect();
    assert_eq!(names, Op::NAMES.to_vec());
}

#[test]
fn the_host_runs_exactly_the_commands_the_command_parses() {
    // The host's set is the list, not a copy of it: a name added to Op is a
    // command the host runs, and one dropped from it is a command the host
    // refuses.
    assert_eq!(factory_ops().to_vec(), Op::NAMES.to_vec());
    for name in factory_ops() {
        assert!(
            Op::parse(name).is_some(),
            "the host runs {name}, which is not a command"
        );
    }
}

#[test]
fn archive_is_a_command_of_the_host() {
    assert_eq!(Op::parse("archive"), Some(Op::Archive));
    assert!(factory_ops().contains(&"archive"));
}
