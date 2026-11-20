//! The parser for an app release's `.tehas/release` declaration: the three
//! keys it carries, and every way a hand-written file can be refused. Every
//! case passes the file's body as a string; nothing is read.

use settings::envfile;
use settings::release_parse::{ReleaseReport, Rollback, parse};

const PATH: &str = ".tehas/release";

fn refusals(text: &str) -> Vec<String> {
    match parse(PATH, text) {
        Ok(report) => panic!("{text:?} parsed as {report:?}"),
        Err(problems) => problems,
    }
}

/// The one refusal `text` gets, which must name the file and carry `says`.
fn refused(text: &str, says: &str) {
    let problems = refusals(text);
    assert_eq!(problems.len(), 1, "{text:?} gave {problems:?}");
    assert!(
        problems[0].starts_with(&format!("{PATH}: ")),
        "{:?} does not name the file",
        problems[0]
    );
    assert!(
        problems[0].contains(says),
        "{:?} does not say {says:?}",
        problems[0]
    );
}

#[test]
fn a_repeated_key_is_refused_rather_than_the_later_line_winning() {
    let text = "schema = 9\nrollback = both\nmin-rollback = 9\nschema = 10\n";
    // The parser this one must not be: the secrets reader refuses every
    // line, as a space before = is a command to the shell.
    assert_eq!(envfile::value_of(text, "schema"), None);
    assert_eq!(envfile::problems(text).len(), 4);

    refused(text, "line 4: schema is set again (first on line 1)");
}

#[test]
fn a_key_repeated_with_the_same_value_is_still_refused() {
    refused(
        "schema = 9\nrollback = both\nmin-rollback = 9\nrollback = both\n",
        "line 4: rollback is set again (first on line 2)",
    );
    refused(
        "schema = 9\nrollback = both\nmin-rollback = 9\n min-rollback=9\n",
        "line 4: min-rollback is set again (first on line 3)",
    );
}

#[test]
fn a_well_formed_declaration_carries_each_value() {
    let report = parse(
        PATH,
        "schema = 9\nrollback = forward-only\nmin-rollback = 8\n",
    );
    assert_eq!(
        report,
        Ok(ReleaseReport {
            schema: 9,
            rollback: Rollback::ForwardOnly,
            min_rollback: 8,
        })
    );
    let report = report.unwrap();
    assert_eq!(report.schema, 9);
    assert_eq!(report.rollback, Rollback::ForwardOnly);
    assert_eq!(report.min_rollback, 8);
}

#[test]
fn spacing_comments_and_blank_lines_are_allowed() {
    let text = "# written by hand\n\n  schema=0\n\t# the cost of going back\nrollback =   data-loss  \nmin-rollback= 18446744073709551615\r\n";
    assert_eq!(
        parse(PATH, text),
        Ok(ReleaseReport {
            schema: 0,
            rollback: Rollback::DataLoss,
            min_rollback: u64::MAX,
        })
    );
}

#[test]
fn every_rollback_word_parses_back_from_what_it_prints() {
    for rollback in [Rollback::Both, Rollback::ForwardOnly, Rollback::DataLoss] {
        let text = format!("schema = 1\nrollback = {rollback}\nmin-rollback = 1\n");
        assert_eq!(parse(PATH, &text).map(|r| r.rollback), Ok(rollback));
    }
    assert_eq!(Rollback::Both.to_string(), "both");
    assert_eq!(Rollback::ForwardOnly.to_string(), "forward-only");
    assert_eq!(Rollback::DataLoss.to_string(), "data-loss");
}

#[test]
fn a_missing_key_is_refused_by_name() {
    let cases = [
        ("rollback = both\nmin-rollback = 9\n", "schema is missing"),
        ("schema = 9\nmin-rollback = 9\n", "rollback is missing"),
        ("schema = 9\nrollback = both\n", "min-rollback is missing"),
    ];
    for (text, says) in cases {
        refused(text, says);
    }
}

#[test]
fn an_empty_text_is_refused_with_each_missing_key() {
    for text in ["", "\n\n", "# nothing yet\n"] {
        assert_eq!(
            refusals(text),
            [
                format!("{PATH}: schema is missing"),
                format!("{PATH}: rollback is missing"),
                format!("{PATH}: min-rollback is missing"),
            ],
            "{text:?}"
        );
    }
}

#[test]
fn an_empty_value_is_refused_by_key() {
    let cases = [
        (
            "schema =\nrollback = both\nmin-rollback = 9\n",
            "line 1: schema is empty",
        ),
        (
            "schema = 9\nrollback =  \nmin-rollback = 9\n",
            "line 2: rollback is empty",
        ),
        (
            "schema = 9\nrollback = both\nmin-rollback=\n",
            "line 3: min-rollback is empty",
        ),
    ];
    for (text, says) in cases {
        refused(text, says);
    }
}

#[test]
fn an_unrecognised_rollback_word_is_refused() {
    for word in [
        "BOTH",
        "Both",
        "forward_only",
        "\"both\"",
        "both # note",
        "none",
    ] {
        refused(
            &format!("schema = 9\nrollback = {word}\nmin-rollback = 9\n"),
            &format!("line 2: rollback {word:?} is not both, forward-only or data-loss"),
        );
    }
}

#[test]
fn a_malformed_number_is_refused_for_either_key() {
    let malformed = [
        "nine",
        "-1",
        "+9",
        "007",
        "00",
        "1e3",
        "9.0",
        "9 # note",
        "\"9\"",
        "18446744073709551616",
        "99999999999999999999999",
    ];
    for value in malformed {
        refused(
            &format!("schema = {value}\nrollback = both\nmin-rollback = 9\n"),
            &format!("line 1: schema {value:?} is a malformed number"),
        );
        refused(
            &format!("schema = 9\nrollback = both\nmin-rollback = {value}\n"),
            &format!("line 3: min-rollback {value:?} is a malformed number"),
        );
    }
}

#[test]
fn an_unknown_key_is_refused_by_name() {
    let cases = [
        ("Schema", "\"Schema\" is not a key"),
        ("min_rollback", "\"min_rollback\" is not a key"),
        ("export schema", "\"export schema\" is not a key"),
        ("floor", "\"floor\" is not a key"),
    ];
    for (key, says) in cases {
        let text = format!("schema = 9\nrollback = both\nmin-rollback = 9\n{key} = 1\n");
        refused(&text, &format!("line 4: {says}"));
    }
}

#[test]
fn a_wrongly_cased_key_is_unknown_and_its_key_missing() {
    assert_eq!(
        refusals("Schema = 9\nrollback = both\nmin-rollback = 9\n"),
        [
            format!("{PATH}: line 1: \"Schema\" is not a key (schema, rollback, min-rollback)"),
            format!("{PATH}: schema is missing"),
        ]
    );
}

#[test]
fn a_line_that_is_not_a_pair_is_refused_by_its_number_in_the_whole_text() {
    refused(
        "# header\n\nschema = 9\nrollback = both\n\nmin-rollback = 9\nschema 9\n",
        "line 7: not key = value",
    );
    refused(
        "schema = 9\nrollback = both\nmin-rollback = 9\n= 9\n",
        "line 4: not key = value",
    );
}

#[test]
fn every_problem_is_listed() {
    let text = "schema = 9\nschema = 9\nfloor = 3\nrollback = both\n";
    assert_eq!(
        refusals(text),
        [
            format!("{PATH}: line 2: schema is set again (first on line 1)"),
            format!("{PATH}: line 3: \"floor\" is not a key (schema, rollback, min-rollback)"),
            format!("{PATH}: min-rollback is missing"),
        ]
    );
}

#[test]
fn the_path_is_the_callers() {
    let Err(problems) = parse("v1.2.0:.tehas/release", "schema = 9\n") else {
        panic!("parsed");
    };
    assert!(
        problems
            .iter()
            .all(|p| p.starts_with("v1.2.0:.tehas/release: ")),
        "{problems:?}"
    );
}

#[test]
fn the_parser_reads_nothing() {
    let source = include_str!("../../src/release_parse.rs");
    for word in [
        "std::fs",
        "std::net",
        "std::time",
        "SystemTime",
        "Instant",
        "std::env",
        "std::process",
    ] {
        assert!(!source.contains(word), "release_parse.rs uses {word}");
    }
}
