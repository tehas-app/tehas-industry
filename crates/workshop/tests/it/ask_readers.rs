//! The Rust reader of what a report says waits: `fixtures/waits.json` holds
//! waits-lines and the row each must produce. The page reads the same shape
//! with a reader of its own, which the Interface holds to its own cases.

use std::path::Path;

use workshop_sessions::parse_waits;

#[derive(serde::Deserialize, Debug, PartialEq)]
struct Row {
    issue: u64,
    question: String,
    options: Vec<String>,
    link: String,
}

#[derive(serde::Deserialize, Debug)]
struct Case {
    line: String,
    row: Option<Row>,
}

fn cases() -> Vec<Case> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/waits.json");
    let body = std::fs::read_to_string(&path).expect("the fixture is there");
    serde_json::from_str(&body).expect("the fixture is a list of cases")
}

#[test]
fn the_rust_reader_makes_the_fixture_says() {
    for case in cases() {
        let got = parse_waits(&case.line).map(|a| Row {
            issue: a.issue.unwrap_or(0),
            question: a.question,
            options: a.options,
            link: a.link.unwrap_or_default(),
        });
        assert_eq!(got, case.row, "the line {:?}", case.line);
    }
}
