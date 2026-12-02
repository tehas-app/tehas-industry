//! `api/openapi.yaml` and the router answer the same routes, both ways,
//! and the document holds together: the route set comes from the reader's
//! ROUTES table alone, every templated path declares its path parameters,
//! every `$ref` names a schema document in `api/`, and the samples pass
//! the schemas (#2092).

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

/// The document's operations under `paths:`: the ones the reader can list
/// and the ones it cannot, as `PUT /health`. The `{name}` braces turn into
/// the reader's angle brackets.
struct DocScan {
    listed: BTreeSet<String>,
    other: BTreeSet<String>,
}

/// The methods a path item may carry. The reader lists routes for two of
/// them, so anything else in the document is a route no test compares.
/// `trace` is named so an item cannot hide a method outside the list.
const METHODS: [&str; 8] = [
    "get", "post", "put", "delete", "patch", "head", "options", "trace",
];

fn doc_scan(text: &str) -> DocScan {
    let mut listed = BTreeSet::new();
    let mut other = BTreeSet::new();
    let mut path: Option<String> = None;
    for line in text.lines() {
        if line == "components:" {
            break;
        }
        if let Some(rest) = line.strip_prefix("  ")
            && !rest.starts_with(' ')
            && let Some(p) = path_of(rest)
            && p.starts_with('/')
        {
            path = Some(p.to_owned());
            continue;
        }
        if let Some(key) = line.strip_prefix("    ").and_then(|m| m.strip_suffix(':'))
            && METHODS.contains(&key)
            && let Some(p) = &path
        {
            let route = format!(
                "{} {}",
                key.to_uppercase(),
                p.replace('{', "<").replace('}', ">")
            );
            if key == "get" || key == "post" {
                listed.insert(route);
            } else {
                other.insert(route);
            }
        }
    }
    DocScan { listed, other }
}

/// The path of a path key's rest, with the quotes a YAML style may add.
fn path_of(rest: &str) -> Option<&str> {
    let p = rest.strip_suffix(':')?;
    for q in ['"', '\''] {
        if let Some(inner) = p.strip_prefix(q) {
            return inner.strip_suffix(q);
        }
    }
    Some(p)
}

/// The `{name}` braces of a path key, in order.
fn templates(path: &str) -> Vec<String> {
    path.split(['{', '}'])
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_document_lists_every_route_the_router_answers() {
    let want = reader_routes();
    assert!(!want.is_empty(), "the reader lists public routes");
    let got = doc_scan(&doc_text());
    assert!(!got.listed.is_empty(), "the document lists operations");
    assert!(
        got.other.is_empty(),
        "the document names methods the reader cannot list: {:?}",
        got.other
    );
    let missing: Vec<&String> = want.iter().filter(|r| !got.listed.contains(*r)).collect();
    assert!(
        missing.is_empty(),
        "the document leaves out the routes the router answers: {missing:?}"
    );
}

#[test]
fn the_document_names_no_route_the_router_does_not_answer() {
    let want = reader_routes();
    let got = doc_scan(&doc_text());
    let extra: Vec<&String> = got.listed.iter().filter(|r| !want.contains(*r)).collect();
    assert!(
        extra.is_empty(),
        "the document names routes the router does not answer: {extra:?}"
    );
}

/// OpenAPI 3.1 requires a path parameter for every `{name}` in a path key.
/// The line checks above cannot see that, so this one walks the path items.
#[test]
fn every_templated_path_declares_its_parameters() {
    let text = doc_text();
    let lines: Vec<&str> = text.lines().collect();
    let mut checked = 0;
    let mut i = 0;
    while i < lines.len() {
        if lines[i] == "components:" {
            break;
        }
        let is_path = lines[i]
            .strip_prefix("  ")
            .filter(|r| !r.starts_with(' '))
            .and_then(path_of)
            .is_some_and(|p| p.starts_with('/'));
        if !is_path {
            i += 1;
            continue;
        }
        let path = lines[i].trim().trim_end_matches(':');
        let names = templates(path);
        i += 1;
        let mut item: Vec<&str> = Vec::new();
        while i < lines.len() && lines[i].starts_with("    ") {
            item.push(lines[i]);
            i += 1;
        }
        if names.is_empty() {
            continue;
        }
        checked += 1;
        for n in &names {
            assert!(
                item.iter().any(|l| l.trim() == format!("- name: {n}")),
                "{path} declares no path parameter {n}",
            );
        }
        // The other way: a declared path parameter the key does not carry
        // answers nothing and would pass the checks above unseen.
        for (idx, l) in item.iter().enumerate() {
            if let Some(n) = l.trim().strip_prefix("- name: ")
                && item.get(idx + 1).is_some_and(|x| x.trim() == "in: path")
            {
                assert!(
                    names.iter().any(|t| t == n),
                    "{path} declares a path parameter {n} its key does not carry",
                );
            }
        }
        assert!(
            item.iter().filter(|l| l.trim() == "in: path").count() >= names.len(),
            "{path} declares {names:?} without an in: path for each",
        );
        assert!(
            item.iter().filter(|l| l.trim() == "required: true").count() >= names.len(),
            "{path} declares {names:?} without required: true for each",
        );
    }
    assert!(checked > 0, "the document has templated paths to check");
}

/// Every `$ref` names a schema document in `api/` (a sample read as a
/// schema accepts everything), and the samples pass the schemas: the
/// document names the shapes the code keeps, not another contract.
#[test]
fn the_document_refs_hold_their_samples() {
    let root = root();
    let text = doc_text();
    let refs: Vec<String> = text
        .lines()
        .filter_map(|l| {
            let v = l.trim().strip_prefix("$ref:")?.trim();
            for q in ['"', '\''] {
                if let Some(inner) = v.strip_prefix(q) {
                    return Some(inner.strip_suffix(q).unwrap_or(v).to_owned());
                }
            }
            Some(v.to_owned())
        })
        .collect();
    assert!(
        !refs.is_empty(),
        "the document refers to the schemas in api/"
    );
    for r in &refs {
        assert!(
            r.ends_with(".schema.json"),
            "the document refers to api/{r}, which is not a schema document",
        );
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
