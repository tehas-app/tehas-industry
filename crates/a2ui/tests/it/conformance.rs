//! The copied upstream conformance cases, run through the reader. The
//! flow is upstream's `run_tests.py`: for each suite, take the catalog
//! from the suite file's own `catalog` field, not from the data; for
//! each case, build the message from `data` and require it to parse and
//! apply when `valid`, and to be refused when not. Upstream validates a
//! case on its own against the schema; the reader state has a life of
//! its own, so an update gets its surface from a bare create first.

use std::fs;
use std::path::{Path, PathBuf};

use a2ui::{Catalog, Message, Reader};
use serde_json::Value;

/// The basic catalog, the one a suite without a `catalog` field means.
pub(crate) const BASIC: &str = "catalog.basic.json";

/// The cases, beside this crate's tests.
pub(crate) fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases")
}

/// One of the copied catalogs, parsed.
pub(crate) fn catalog(name: &str) -> Catalog {
    let text = fs::read_to_string(cases_dir().join(name)).expect("the catalog is copied");
    Catalog::parse(&text).expect("the copied catalog parses")
}

/// Parse the message and apply it, on a reader of its own. An update
/// arrives with its surface already created. The id is read from the
/// raw case data, so the harness needs nothing beyond parse and apply.
pub(crate) fn apply_case(catalog: &Catalog, data: &Value) -> Result<(), a2ui::Error> {
    let text = serde_json::to_string(data).expect("the case carries data");
    let message = Message::parse(&text)?;
    let mut reader = Reader::new(catalog.clone());
    if let Some(surface_id) = seed_id(data) {
        let seed = serde_json::json!({
            "version": "1.0",
            "createSurface": { "surfaceId": surface_id },
        });
        reader.apply(&Message::parse(&seed.to_string())?)?;
    }
    reader.apply(&message)
}

/// The surface an update or a call names, read from the raw datum.
fn seed_id(data: &Value) -> Option<String> {
    for kind in [
        "updateComponents",
        "updateDataModel",
        "deleteSurface",
        "callRendererFunction",
    ] {
        if let Some(body) = data.get(kind) {
            return body
                .get("surfaceId")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
    }
    None
}

#[test]
fn every_copied_case_is_applied_or_refused() {
    let mut files: Vec<PathBuf> = fs::read_dir(cases_dir())
        .expect("the cases are copied")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|tail| tail == "json"))
        .collect();
    files.sort();
    let mut failures: Vec<String> = Vec::new();
    let mut total = 0usize;
    for file in files {
        let name = file
            .file_name()
            .expect("a named file")
            .to_string_lossy()
            .to_string();
        let text = fs::read_to_string(&file).expect("the case file reads");
        let suite: Value = match serde_json::from_str(&text) {
            Ok(suite) => suite,
            Err(e) => {
                failures.push(format!("{name}: does not parse: {e}"));
                continue;
            }
        };
        // The catalogs sit in the same folder and hold no tests.
        let Some(tests) = suite.get("tests").and_then(Value::as_array) else {
            continue;
        };
        let catalog = catalog(
            suite
                .get("catalog")
                .and_then(Value::as_str)
                .unwrap_or(BASIC),
        );
        for (number, case) in tests.iter().enumerate() {
            total += 1;
            let description = case
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("a case")
                .to_string();
            let expected = case.get("valid").and_then(Value::as_bool).unwrap_or(true);
            let outcome = apply_case(&catalog, &case["data"]);
            let applied = outcome.is_ok();
            if applied != expected {
                let why = match &outcome {
                    Ok(()) => "applied".to_string(),
                    Err(e) => e.to_string(),
                };
                failures.push(format!(
                    "{name} case {number} ({description}): expected applied={expected}, got {why}"
                ));
            }
        }
    }
    assert!(total > 100, "the copied suites carry only {total} cases");
    assert!(
        failures.is_empty(),
        "the reader disagrees with the copied cases:\n{}",
        failures.join("\n")
    );
}

#[test]
fn the_contact_form_stream_applies() {
    let mut reader = Reader::new(catalog(BASIC));
    let text =
        fs::read_to_string(cases_dir().join("contact_form_example.jsonl")).expect("the example");
    for (number, line) in text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
    {
        let message = Message::parse(line).unwrap_or_else(|e| panic!("line {}: {e}", number + 1));
        reader
            .apply(&message)
            .unwrap_or_else(|e| panic!("line {}: {e}", number + 1));
    }
}
