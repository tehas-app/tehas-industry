//! The one list of factory commands. `main.rs` parses these names and
//! `host::cli` runs them on a host (its tests, in industry's host_cli.rs,
//! say the two agree), so the list must say each name once and parse it
//! back.

use industry_host::ops::Op;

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
