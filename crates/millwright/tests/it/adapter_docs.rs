//! The tehas adapter's park table is read by every pass: a row with a cell
//! too many or too few shifts every column after it.

use std::path::PathBuf;

fn adapter(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../skills/millwright/adapters/tehas")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The rows of section 1's table, split into trimmed cells.
fn park_rows() -> Vec<Vec<String>> {
    let parks = adapter("parks.md");
    let section = parks
        .split("\n## 1. Park causes\n")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("parks.md has section 1");
    section
        .lines()
        .filter(|l| l.starts_with('|'))
        .skip(2)
        .map(|l| {
            l.trim()
                .trim_start_matches('|')
                .trim_end_matches('|')
                .split('|')
                .map(|c| c.trim().to_string())
                .collect()
        })
        .collect()
}

#[test]
fn every_park_row_has_the_five_cells_of_the_header() {
    let rows = park_rows();
    assert!(!rows.is_empty());
    for row in rows {
        assert_eq!(row.len(), 5, "row {:?}", row[0]);
    }
}

#[test]
fn the_adversarial_child_timeout_has_a_row_with_its_tells_and_cases() {
    let rows = park_rows();
    let row = rows
        .iter()
        .find(|r| r[0] == "child-timeout:adversarial")
        .expect("a child-timeout:adversarial row");
    let develop = rows
        .iter()
        .position(|r| r[0] == "child-timeout:develop")
        .unwrap();
    assert_eq!(rows[develop + 1][0], "child-timeout:adversarial");
    let text = row.join(" ");
    for needle in [
        "self-killed:child-bound",
        "adversarial-loop",
        "PI_ENSEMBLE_ADVERSARIAL_BOUND_MS",
        "tehas answer <issue> retry",
        "tehas-industry #281",
        "#297",
        "#303",
        "#304",
        "tehas-lab #72",
        "#73",
    ] {
        assert!(text.contains(needle), "the row names {needle}");
    }
}

#[test]
fn causes_names_the_adversarial_bound_and_its_clamp() {
    let causes = adapter("causes.md");
    let step = causes.split("\n8. ").nth(1).expect("causes.md has step 8");
    for needle in [
        "child-timeout:adversarial",
        "PI_ENSEMBLE_ADVERSARIAL_BOUND_MS",
        "30 minutes",
        "4 hours",
        "instance.env",
    ] {
        assert!(step.contains(needle), "step 8 names {needle}");
    }
}
