//! One fixture, both readers. `fixtures/waits.json` holds waits-lines and the
//! row each must produce, and this file reads it twice: once in Rust and once
//! in the page's JavaScript. The page and the library read the same shape, so
//! a line that is a row in one is a row in the other, with the same fields.
//! A line the two disagree about is a bug in one of them, and this is where
//! it says so.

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

/// The same cases through the page's own reader, in the page's own file. Run
/// as a test so the two readers cannot drift apart unnoticed: the shape a
/// report is written in is not owned by either side alone.
#[test]
fn the_page_reader_makes_the_fixture_says_too() {
    // Beside the pages, which are the Interface's.
    let dir = Path::new(workshop::ASSETS_DIR).with_file_name("tests");
    let page = dir.join("ask_page.js");
    // Node is how the page is checked ([`testing::node`]): an untested page
    // is not a tested one.
    let Some(out) = testing::node::run(&dir, &[page.as_os_str()], "the page reader's tests") else {
        return;
    };
    assert!(
        out.status.success(),
        "the page's reader disagrees with the fixture:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
}
