//! `api/openapi.yaml` and the router answer the same routes, both ways,
//! and the document's schema references hold: the route set comes from
//! the reader's ROUTES table alone, and the samples in `api/` pass the
//! schemas the document names (#2092).

use std::collections::BTreeSet;

use serde_json::Value;
use testing::schema::check;
use xtask::root;
use xtask::surface::generate;

const DOC: &str = "api/openapi.yaml";

fn doc_text() -> String {
    std::fs::read_to_string(root().join(DOC)).unwrap_or_else(|e| panic!("{DOC}: {e}"))
}

/// The public routes the reader returns, as `GET /health`.
fn reader_routes() -> BTreeSet<String> {
    let surface = generate(&root()).unwrap_or_else(|e| panic!("cargo xtask surface: {e}"));
    surface
        .names
        .iter()
        .filter_map(|n| n.strip_prefix("route "))
        .map(str::to_owned)
        .collect()
}

/// The document's operations, as `GET /health`: the path keys and the
/// method keys written at their two and four spaces, with the document's
/// `{name}` braces turned into the reader's angle brackets.
fn doc_routes(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut path: Option<String> = None;
    for line in text.lines() {
        if line == "components:" {
            break;
        }
        if let Some(rest) = line.strip_prefix("  ")
            && !rest.starts_with(' ')
            && let Some(p) = rest.strip_suffix(':')
            && p.starts_with('/')
        {
            path = Some(p.to_owned());
            continue;
        }
        let method = match line.strip_prefix("    ") {
            Some("get:") => "GET",
            Some("post:") => "POST",
            _ => continue,
        };
        if let Some(p) = &path {
            out.insert(format!(
                "{} {}",
                method,
                p.replace('{', "<").replace('}', ">")
            ));
        }
    }
    out
}

#[test]
fn the_document_lists_every_route_the_router_answers() {
    let want = reader_routes();
    let got = doc_routes(&doc_text());
    let missing: Vec<&String> = want.iter().filter(|r| !got.contains(*r)).collect();
    assert!(
        missing.is_empty(),
        "the document leaves out the routes the router answers: {missing:?}"
    );
}

#[test]
fn the_document_names_no_route_the_router_does_not_answer() {
    let want = reader_routes();
    let got = doc_routes(&doc_text());
    let extra: Vec<&String> = got.iter().filter(|r| !want.contains(*r)).collect();
    assert!(
        extra.is_empty(),
        "the document names routes the router does not answer: {extra:?}"
    );
}

/// Every `$ref` names a document in `api/`, and the samples pass the
/// schemas named there: the document describes the answers the code
/// keeps, not another contract.
#[test]
fn the_document_refs_hold_their_samples() {
    let root = root();
    let text = doc_text();
    let refs: Vec<String> = text
        .lines()
        .filter_map(|l| {
            l.trim()
                .strip_prefix("$ref: \"")
                .map(|r| r.trim_end_matches('"').to_owned())
        })
        .collect();
    assert!(
        !refs.is_empty(),
        "the document refers to the schemas in api/"
    );
    for r in &refs {
        assert!(
            root.join("api").join(r).is_file(),
            "the document names api/{r}, which is not there"
        );
    }
    for (schema, sample) in [
        ("status.schema.json", "status.sample.json"),
        ("status.schema.json", "status.records.json"),
        ("view-list.schema.json", "view-list.sample.json"),
    ] {
        assert!(
            refs.iter().any(|r| r == schema),
            "the document leaves out {schema}"
        );
        let schema: Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("api").join(schema)).unwrap())
                .expect("the schema is JSON");
        let sample: Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("api").join(sample)).unwrap())
                .expect("the sample is JSON");
        let errors = check(&schema, &sample);
        assert!(
            errors.is_empty(),
            "{sample} does not pass {schema}: {}",
            errors.join("\n")
        );
    }
}
