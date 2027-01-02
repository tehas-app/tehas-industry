//! `api/openapi.yaml` and the router answer the same routes, both ways,
//! and the document holds together: the route set comes from the reader's
//! ROUTES table alone, every templated path declares its path parameters,
//! every `$ref` names a schema document in `api/`, and the samples pass
//! the schemas (#2092).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use testing::check;
use xtask::root;
use xtask::surface::Code;
use xtask::surface::ROUTES;
use xtask::surface::checkout;
use xtask::surface::generate;
use xtask::surface::routes;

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
    /// The path keys of the `paths:` region, counted as the scan walks
    /// them. Two keys of one name are two keys: the reader of a real
    /// YAML would keep the last, and a count that differs from the
    /// route table's says the document and the table part ways.
    path_keys: usize,
    /// Every line of the region that fits none of the known shapes, as
    /// `line 57: "\t/hidden:"`. A line the scan cannot classify must
    /// not pass as nothing: malformed YAML may not hide a path from
    /// the checks beside it (#2092).
    unclassified: Vec<String>,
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
    let mut path_keys = 0;
    let mut unclassified = Vec::new();
    let mut region = false;
    for (n, line) in text.lines().enumerate() {
        if !region {
            if line == "paths:" {
                region = true;
            }
            continue;
        }
        if line == "components:" {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with("    ") {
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
            continue;
        }
        if line.starts_with("  ")
            && !line.starts_with("   ")
            && let Some(rest) = line.strip_prefix("  ")
            && let Some(p) = path_of(rest)
            && p.starts_with('/')
        {
            path = Some(p.to_owned());
            path_keys += 1;
            continue;
        }
        unclassified.push(format!("line {}: {line:?}", n + 1));
    }
    DocScan {
        listed,
        other,
        path_keys,
        unclassified,
    }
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

/// The scan answers for every line of the `paths:` region: a line it
/// cannot classify is reported, not skipped. This is the guard a real
/// YAML parse would give (#2092); there is no YAML reader in the lock.
#[test]
fn the_document_hides_no_line_from_the_scan() {
    let got = doc_scan(&doc_text());
    assert!(
        got.path_keys > 0,
        "the scan counts path keys of the document"
    );
    assert!(
        got.unclassified.is_empty(),
        "lines of the document the scan cannot classify: {:?}",
        got.unclassified
    );
}

/// The shapes a mistyped document brings: an under-indented path key,
/// a path key pushed to the margin, a tab before one, and a method
/// lost on the path level. None may pass as nothing.
#[test]
fn a_line_the_scan_cannot_classify_is_reported() {
    for bad in [
        "paths:\n /hidden:\n    get:\ncomponents:\n",
        "paths:\n/x:\n    get:\ncomponents:\n",
        "paths:\n\t/x:\n    get:\ncomponents:\n",
        "paths:\n  /x:\n  get:\ncomponents:\n",
    ] {
        let got = doc_scan(bad);
        assert_eq!(got.unclassified.len(), 1, "the odd line of {bad:?}");
    }
}

/// The lines, by number, where a value written without quotes holds `: `
/// or ends with a colon. No reader of YAML takes such a line, and the
/// scans of this file, which go by the line, would not see it.
fn loose_colons(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    // The depth of the key whose value runs on over deeper lines, and
    // whether that value is plain: a `|` or `>` text may hold anything.
    let mut value: Option<(usize, bool)> = None;
    for (n, line) in text.lines().enumerate() {
        let mut rest = line.trim_start();
        if rest.is_empty() {
            continue;
        }
        let mut depth = line.len() - rest.len();
        if let Some((_, is_plain)) = value.filter(|(key, _)| depth > *key) {
            if is_plain && has_colon(rest) {
                found.push(n + 1);
            }
            continue;
        }
        value = None;
        if rest.starts_with('#') {
            continue;
        }
        while let Some(item) = rest.strip_prefix("- ") {
            depth += rest.len() - item.trim_start().len();
            rest = item.trim_start();
        }
        let after = match rest.split_once(": ") {
            Some((_, after)) => after.trim_start(),
            None if rest.ends_with(':') => continue,
            None => rest,
        };
        value = match after.chars().next() {
            Some('|' | '>') => Some((depth, false)),
            Some('"' | '\'' | '{' | '[') | None => None,
            Some(_) => {
                if has_colon(after) {
                    found.push(n + 1);
                }
                Some((depth, true))
            }
        };
    }
    found
}

fn has_colon(plain: &str) -> bool {
    let plain = plain.split(" #").next().unwrap_or_default().trim_end();
    plain.contains(": ") || plain.ends_with(':')
}

/// The whole document, its head too, can be read by a reader of YAML as
/// far as its colons go (#3453).
#[test]
fn no_text_of_the_document_holds_a_loose_colon() {
    assert_eq!(loose_colons(&doc_text()), Vec::<usize>::new(), "{DOC}");
    for (text, want) in [
        ("a: b\n  c: d\n", vec![2]),
        ("a: b: c\n", vec![1]),
        ("a: b:\n", vec![1]),
        ("- a: b\n  c: d\n  e: f\n    g: h\n", vec![4]),
        ("a: >-\n  b: c\nd: e\n", vec![]),
        (
            "a: 'b: c'\nd: {e: f}\ng: http://h\ni:\n  j: k # l: m\n",
            vec![],
        ),
    ] {
        assert_eq!(loose_colons(text), want, "{text:?}");
    }
}

/// One path key per route of the table: the document and the reader's
/// ROUTES table may not drift apart on how many paths there are, not
/// only on which ones.
#[test]
fn path_keys_count_the_document_against_the_table() {
    let table = reader_routes();
    let table_paths: BTreeSet<&str> = table.iter().map(|r| r.split_once(' ').unwrap().1).collect();
    let got = doc_scan(&doc_text());
    assert_eq!(
        got.path_keys,
        table_paths.len(),
        "path keys against the route table's paths"
    );
}

/// Two keys of one name are two keys: a scan that dedupes would let a
/// duplicate hide a differing second copy, which the reader of a real
/// YAML would answer with the last one only.
#[test]
fn a_path_key_written_twice_is_counted_twice() {
    let got = doc_scan("paths:\n  /x:\n    get:\n  /x:\n    get:\ncomponents:\n");
    assert_eq!(got.path_keys, 2, "a duplicate key is not a single path");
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

/// The targets of every `$ref:` line of the document.
fn doc_refs(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let v = l.trim().strip_prefix("$ref:")?.trim();
            for q in ['"', '\''] {
                if let Some(inner) = v.strip_prefix(q) {
                    return Some(inner.strip_suffix(q).unwrap_or(v).to_owned());
                }
            }
            Some(v.to_owned())
        })
        .collect()
}

/// Every `$ref` names a schema document in `api/` (a sample read as a
/// schema accepts everything), and the samples pass the schemas: the
/// document names the shapes the code keeps, not another contract.
#[test]
fn the_document_refs_hold_their_samples() {
    let root = root();
    let text = doc_text();
    let refs = doc_refs(&text);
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

/// What one operation declares: its security, as alternatives each an
/// ordered list of schemes, and the response codes it documents.
#[derive(Default)]
struct Operation {
    security: Vec<Vec<String>>,
    statuses: Vec<u16>,
}

/// The operations under `paths:`, keyed as the reader spells routes,
/// with their security and documented codes.
fn doc_ops(text: &str) -> BTreeMap<String, Operation> {
    let mut ops: BTreeMap<String, Operation> = BTreeMap::new();
    let mut path: Option<String> = None;
    let mut route: Option<String> = None;
    let mut sec = false;
    let mut resp = false;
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
            route = None;
            continue;
        }
        if let Some(key) = line.strip_prefix("    ").and_then(|m| m.strip_suffix(':'))
            && !key.starts_with(' ')
            && METHODS.contains(&key)
            && let Some(p) = &path
        {
            route = Some(format!(
                "{} {}",
                key.to_uppercase(),
                p.replace('{', "<").replace('}', ">")
            ));
            ops.entry(route.clone().unwrap()).or_default();
            sec = false;
            resp = false;
            continue;
        }
        let Some(r) = &route else { continue };
        if line.starts_with("      ") && !line.starts_with("       ") {
            sec = line.trim() == "security:";
            resp = line.trim() == "responses:";
            continue;
        }
        if sec && let Some(item) = line.strip_prefix("        - ") {
            let scheme = item.split(':').next().unwrap_or_default().trim().to_owned();
            ops.get_mut(r).unwrap().security.push(vec![scheme]);
        } else if sec
            && line.starts_with("          ")
            && let Some((s, _)) = line.trim_start().split_once(':')
            && ops.get(r).is_some_and(|o| !o.security.is_empty())
        {
            ops.get_mut(r)
                .unwrap()
                .security
                .last_mut()
                .unwrap()
                .push(s.trim().to_owned());
        } else if resp
            && let Some(code) = line.trim().strip_prefix('"')
            && let Some(rest) = code.strip_suffix("\":")
            && let Ok(n) = rest.parse::<u16>()
        {
            ops.get_mut(r).unwrap().statuses.push(n);
        }
    }
    ops
}

/// `components.securitySchemes`, as each scheme's attributes.
fn doc_schemes(text: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut scheme: Option<String> = None;
    let mut on = false;
    for line in text.lines() {
        if line == "  securitySchemes:" {
            on = true;
            continue;
        }
        if !on {
            continue;
        }
        if line == "  schemas:" {
            break;
        }
        if let Some(rest) = line.strip_prefix("    ")
            && !rest.starts_with(' ')
            && let Some(name) = rest.strip_suffix(':')
        {
            scheme = Some(name.to_owned());
            out.insert(name.to_owned(), BTreeMap::new());
        } else if let (Some(s), true) = (&scheme, line.starts_with("      "))
            && !line.starts_with("       ")
            && let Some((k, v)) = line.trim_start().split_once(": ")
        {
            out.get_mut(s.as_str())
                .unwrap()
                .insert(k.to_owned(), v.trim().to_owned());
        }
    }
    out
}

/// Each route the router answers and the table's sources that answer it,
/// read through the reader itself: the mapping shares the table's owner. A
/// public route of no source there, the senders', has no owner, so [`NAMED`]
/// alone says where each of its faults is. The routes that the Interface's
/// program answers are not here but in [`THEIRS`].
fn route_owners() -> BTreeMap<String, Vec<(String, String)>> {
    let sources: Vec<&str> = ROUTES
        .iter()
        .filter(|s| s.kind == "route")
        .map(|s| s.file)
        .collect();
    let code = Code::load(&root(), &sources).expect("the route files parse");
    let mut owners: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for s in ROUTES.iter().filter(|s| s.kind == "route") {
        let set = routes(&code, s.file, s.func, s.prefix).unwrap_or_else(|e| panic!("{e}"));
        for r in set {
            owners
                .entry(r)
                .or_default()
                .push((s.file.to_owned(), s.func.to_owned()));
        }
    }
    let theirs = the_interface_s();
    for r in reader_routes().difference(&theirs) {
        owners.entry(r.clone()).or_default();
    }
    owners
}

/// The routes on the list of the Interface that industry is built with.
fn the_interface_s() -> BTreeSet<String> {
    let folder = checkout(&root()).unwrap_or_else(|e| panic!("{e}"));
    let list = std::fs::read_to_string(folder.join("api/public-names.txt")).unwrap();
    let routes = list.lines().filter_map(|l| l.strip_prefix("route "));
    let routes: BTreeSet<String> = routes.map(str::to_owned).collect();
    assert!(routes.contains("GET /health"), "{routes:?}");
    routes
}

/// The name the tower gives the faults the document may document.
fn status_name(n: u16) -> Option<&'static str> {
    Some(match n {
        400 => "BAD_REQUEST",
        401 => "UNAUTHORIZED",
        403 => "FORBIDDEN",
        404 => "NOT_FOUND",
        409 => "CONFLICT",
        413 => "PAYLOAD_TOO_LARGE",
        422 => "UNPROCESSABLE_ENTITY",
        429 => "TOO_MANY_REQUESTS",
        500 => "INTERNAL_SERVER_ERROR",
        502 => "BAD_GATEWAY",
        503 => "SERVICE_UNAVAILABLE",
        504 => "GATEWAY_TIMEOUT",
        _ => return None,
    })
}

/// How a file says a fault: the person acts answer with a number, the
/// rest of the doors with the tower's name. The person acts' numbers are
/// matched with the whitespace gone, so an arm written across lines
/// still says its number. The text arrives with comments and strings
/// already gone: see `code_only`.
fn says(text: &str, file: &str, n: u16) -> bool {
    if file.ends_with("ticket_acts.rs") {
        let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        flat.contains(&format!("fail({n},")) || flat.contains(&format!("status:{n}"))
    } else {
        match status_name(n) {
            Some(name) => text.contains(&format!("StatusCode::{name}")),
            None => text.contains(&format!("from_u16({n})")),
        }
    }
}

/// The bodies of every function named `func`, braces matched: a reading
/// heuristic for the file and name the table itself names. A method and
/// a gate can share a name, so every body of the name reads: a fault
/// written in one of them answers for the door that reaches it, and
/// still for no other.
fn fn_texts<'a>(text: &'a str, func: &str) -> Vec<&'a str> {
    let mut bodies = Vec::new();
    let needle = format!("fn {func}");
    let mut from = 0;
    while let Some(found) = text[from..].find(&needle) {
        let at = from + found;
        from = at + needle.len();
        // The name, then the signature: `(` of plain args or `<` of generics.
        let next = text[at + needle.len()..].chars().next();
        if next != Some('(') && next != Some('<') {
            continue;
        }
        let Some(rel) = text[at..].find('{') else {
            break;
        };
        let open = at + rel;
        let mut depth = 0usize;
        let mut closed = None;
        for (i, c) in text[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        closed = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(i) = closed {
            bodies.push(&text[open..open + i + 1]);
        }
    }
    bodies
}

/// The file's text with the comments gone and the bodies of strings and
/// chars gone too: no prose, in any of their shapes, may hold a name or
/// a token that stands in for code. A `//` inside a string is no
/// comment, and a brace inside prose never disturbs the matching.
fn code_only(text: &str) -> String {
    let cs: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < cs.len() {
        match cs[i] {
            '/' if cs.get(i + 1) == Some(&'/') => {
                while i < cs.len() && cs[i] != '\n' {
                    i += 1;
                }
            }
            '/' if cs.get(i + 1) == Some(&'*') => {
                let mut depth = 1usize;
                i += 2;
                while i < cs.len() && depth > 0 {
                    if cs[i] == '/' && cs.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if cs[i] == '*' && cs.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            'r' if raw_head(&cs, i).is_some() => {
                let hashes = raw_head(&cs, i).unwrap();
                i += 1 + hashes;
                out.push('"');
                i += 1;
                loop {
                    if i >= cs.len() {
                        break;
                    }
                    if cs[i] == '"' {
                        let mut j = i + 1;
                        let mut k = 0;
                        while k < hashes && cs.get(j + k) == Some(&'#') {
                            k += 1;
                            j += 1;
                        }
                        if k == hashes {
                            out.push('"');
                            i = j;
                            break;
                        }
                    }
                    i += 1;
                }
            }
            '"' => {
                out.push('"');
                i += 1;
                while i < cs.len() && cs[i] != '"' {
                    if cs[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if i < cs.len() {
                    out.push('"');
                    i += 1;
                }
            }
            '\'' if is_char_lit(&cs, i) => {
                out.push('\'');
                i += 1;
                while i < cs.len() && cs[i] != '\'' {
                    if cs[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if i < cs.len() {
                    out.push('\'');
                    i += 1;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// The number of `#` the raw string at `i` opens with, when one opens
/// there: an `r` that ends an identifier starts nothing.
fn raw_head(cs: &[char], i: usize) -> Option<usize> {
    if i > 0 && (cs[i - 1].is_alphanumeric() || cs[i - 1] == '_') {
        return None;
    }
    let mut j = i + 1;
    let mut hashes = 0;
    while cs.get(j) == Some(&'#') {
        hashes += 1;
        j += 1;
    }
    if cs.get(j) == Some(&'"') {
        Some(hashes)
    } else {
        None
    }
}

/// A quote that opens a char literal, not a lifetime: the escape or the
/// plain letter that a closing quote follows.
fn is_char_lit(cs: &[char], i: usize) -> bool {
    match (cs.get(i + 1), cs.get(i + 2)) {
        (Some(&'\\'), _) => cs.get(i + 3) == Some(&'\''),
        (Some(&c), Some(&'\'')) => c != '\'',
        _ => false,
    }
}

/// The schemes are the doors the workshop reads: the api keys name the
/// headers `web.rs` checks, and the sender key is the bearer token the
/// sender is looked up by.
#[test]
fn the_schemes_name_the_doors_the_code_reads() {
    let schemes = doc_schemes(&doc_text());
    let names: Vec<&String> = schemes.keys().collect();
    assert_eq!(
        names,
        vec!["obeyaKey", "senderKey", "session"],
        "the document's schemes",
    );
    assert_eq!(schemes["senderKey"]["type"], "http");
    assert_eq!(schemes["senderKey"]["scheme"], "bearer");
    for (name, header) in [
        ("obeyaKey", "x-industry-annex-key"),
        ("session", "x-industry-session"),
    ] {
        assert_eq!(schemes[name]["type"], "apiKey", "{name}");
        assert_eq!(schemes[name]["in"], "header", "{name}");
        assert_eq!(schemes[name]["name"], header, "{name}");
    }
    let web = std::fs::read_to_string(root().join("crates/workshop/src/web.rs"))
        .expect("web.rs is there");
    // Obeya's header is read through the annex module's const (#2260):
    // the door may name the literal or the const that holds it.
    for (header, spellings) in [
        (
            "x-industry-annex-key",
            &[
                "\"x-industry-annex-key\"",
                "annex::ANNEX_KEY_HEADER",
                "ask::OBEYA_KEY_HEADER",
            ][..],
        ),
        ("x-industry-session", &["\"x-industry-session\""][..]),
        // The door's name header (#2261) is read through the module const.
        (
            "x-industry-annex",
            &["settings::view::annex::ANNEX_HEADER", "annex::ANNEX_HEADER"][..],
        ),
    ] {
        assert!(
            spellings.iter().any(|s| web.contains(s)),
            "the document's header {header} is not read in web.rs",
        );
    }
    assert!(
        web.contains("site::bearer"),
        "the sender's bearer key is not read in web.rs",
    );
}

/// The door each operation stands behind is written into it: the
/// messages take the sender key, Obeya's family its own key with a
/// person's session, all but its two entries, which take the key alone.
/// The four reads an annex may make as itself (`factory.read`, #2271)
/// declare the annex's key alone as a second alternative.
#[test]
fn every_operation_declares_the_key_of_its_door() {
    let ops = doc_ops(&doc_text());
    let as_itself = ["tickets", "queue", "releases", "activity"]
        .map(|r| format!("GET /annex/obeya/f/<factory>/{r}"));
    let mut checked = 0;
    for (route, op) in &ops {
        if as_itself.contains(route) {
            assert_eq!(
                op.security,
                vec![
                    vec!["obeyaKey".to_owned(), "session".to_owned()],
                    vec!["obeyaKey".to_owned()],
                ],
                "{route} does not declare the person's door and the annex's own",
            );
            checked += 1;
            continue;
        }
        let want: &[&str] = if route.contains(" /api/") {
            &["senderKey"]
        } else if route == "POST /annex/obeya/take" || route == "GET /annex/obeya/serves" {
            &["obeyaKey"]
        } else if route.contains(" /annex/obeya/") {
            &["obeyaKey", "session"]
        } else {
            continue;
        };
        let want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(
            op.security,
            vec![want],
            "{route} does not declare its door's one alternative",
        );
        checked += 1;
    }
    assert!(checked > 20, "the operations checked: {checked}");
}

const WEB: &str = "crates/workshop/src/web.rs";
const ACTS: &str = "crates/workshop/src/ticket_acts.rs";
const OBEYA: &str = "crates/workshop/src/web/obeya.rs";
const READER: &str = "crates/workshop/src/web/reader.rs";
const READABLE: &str = "crates/workshop/src/web/readable.rs";

const SITE: &str = "crates/site/src/lib.rs";

/// The gates a door borrows an answer from by calling it: the token the
/// owning function's own text must hold, the gate's file, and the gate
/// function whose text says the fault. A token that stands only in a
/// comment, or in another function of the file, borrows nothing: the
/// door itself must make the call, and comments are gone before any
/// matching. The body gate's token is absent on purpose: the doors that
/// read their bodies past this file's view answer at the interface, in
/// `AT_INTERFACE`.
const SHARED: [(&str, &str, &str); 6] = [
    // What each of Obeya's factory doors asks first.
    ("self.obeya_open", OBEYA, "obeya_open"),
    // The person acts, which Obeya's family reaches by calling them.
    ("ticket_acts::walk", ACTS, "walk"),
    ("ticket_acts::who", ACTS, "who"),
    ("ticket_acts::triage", ACTS, "triage"),
    ("ticket_acts::point_refused", ACTS, "point_refused"),
    ("ticket_acts::secret_refused", ACTS, "secret_refused"),
];

/// The pairs a door answers through a function other than its owner:
/// the route, the number, the file of the answering function, that
/// function's name, and the way there. Every pair names the function
/// whose own text says the literal: no reading goes across a file or a
/// function boundary beyond the `SHARED` gates, and no pair answers for
/// a route it does not name. A route and number the table does not
/// carry, with no owning text saying it and no gate called, fails the
/// test: that is the document naming a fault no code answers.
#[rustfmt::skip]
const NAMED: [(&str, u16, &str, &str, &str); 184] = [
    ("GET /api/<factory>/messages/<id>", 401, WEB, "message_answer",
     "dispatch -> chat_data -> message_answer; sender_of finds no key, the handler itself answers UNAUTHORIZED"),
    ("GET /api/<factory>/messages/<id>", 403, WEB, "message_answer",
     "chat_data -> message_answer; the sender may not message this factory, the handler itself answers FORBIDDEN"),
    ("GET /api/<factory>/messages/<id>", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /api/<factory>/messages/<id>", 500, WEB, "message_answer",
     "chat_data -> message_answer; a store that cannot be read is INTERNAL_SERVER_ERROR in its own body"),
    ("GET /host/bridge.json", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /host/obeya/ticket/<n>", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /host/ticket/<n>", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /annex/obeya/f/<factory>/activity", 400, OBEYA, "obeya_activity",
     "obeya_factory -> obeya_activity; a missing or non-numeric issue param is BAD_REQUEST in the handler itself"),
    ("GET /annex/obeya/f/<factory>/activity", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; ticket_acts::triage answering not-a-reader is refused FORBIDDEN in shown"),
    ("GET /annex/obeya/f/<factory>/activity", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/activity", 422, ACTS, "refused",
     "read gate obeya_reader -> ticket_acts::triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/activity", 502, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; a triage error maps to StatusCode::BAD_GATEWAY in shown"),
    ("GET /annex/obeya/f/<factory>/activity", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site reaching GitHub for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/activity", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/events", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN before the stream is ever opened"),
    ("GET /annex/obeya/f/<factory>/events", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/events", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/events", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /annex/obeya/f/<factory>/events", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/events", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/queue", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/queue", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/queue", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/queue", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /annex/obeya/f/<factory>/queue", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/queue", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/releases", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/releases", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/releases", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/releases", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /annex/obeya/f/<factory>/releases", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/releases", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/report", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/report", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/report", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/report", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error (reporter's GitHub read, through triage) to StatusCode::BAD_GATEWAY"),
    ("GET /annex/obeya/f/<factory>/report", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/report", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/skills", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/skills", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/skills", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/skills", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /annex/obeya/f/<factory>/skills", 503, WEB, "skills_answer",
     "obeya_factory -> skills_answer; a factory whose skills cannot be read is SERVICE_UNAVAILABLE in skills_answer's own body"),
    ("GET /annex/obeya/f/<factory>/skills", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>", 400, WEB, "ticket_of",
     "obeya_ticket -> obeya_ticket_saying -> ticket_of; an issue number that is not a number in range is BAD_REQUEST in ticket_of"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>", 502, WEB, "ticket_view",
     "obeya_ticket_saying -> ticket_view; the issue read failing is refused BAD_GATEWAY in ticket_view"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/debug", 400, WEB, "ticket_of",
     "obeya_debug -> ticket_of; a bad issue number is BAD_REQUEST in ticket_of"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/debug", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/debug", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/debug", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/debug", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY (obeya_debug itself is in web/debug_output.rs, outside the three files)"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/debug", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/debug", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/entry/<id>", 400, WEB, "ticket_of",
     "obeya_entry -> ticket_of; a bad issue number is BAD_REQUEST in ticket_of"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/entry/<id>", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/entry/<id>", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/entry/<id>", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/entry/<id>", 502, OBEYA, "obeya_entry",
     "obeya_entry answers StatusCode::BAD_GATEWAY itself when the recent issue read fails"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/entry/<id>", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/entry/<id>", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/session", 400, OBEYA, "obeya_session",
     "obeya_session itself answers BAD_REQUEST when the offset is not a number of bytes"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/session", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/session", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/session", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/session", 502, OBEYA, "obeya_session",
     "obeya_session answers StatusCode::BAD_GATEWAY itself when the issue or the console cannot be read"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/session", 503, OBEYA, "obeya_session",
     "obeya_session answers SERVICE_UNAVAILABLE itself while no console has been given for the factory"),
    ("GET /annex/obeya/f/<factory>/ticket/<n>/session", 504, OBEYA, "obeya_session",
     "obeya_session answers GATEWAY_TIMEOUT itself when the console read passes CONSOLE_WAIT"),
    ("GET /annex/obeya/f/<factory>/tickets", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /annex/obeya/f/<factory>/tickets", 409, ACTS, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/f/<factory>/tickets", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/f/<factory>/tickets", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /annex/obeya/f/<factory>/tickets", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/f/<factory>/tickets", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("GET /annex/obeya/who", 400, ACTS, "who",
     "the gate who answers 400 in its own body; the typed accessor of the same name says no fault"),
    ("GET /annex/obeya/who", 403, ACTS, "refused",
     "obeya_route -> ticket_acts::who -> standing; refused maps GitHub's Forbidden outcome to fail(403,"),
    ("GET /annex/obeya/who", 404, ACTS, "repo_of",
     "obeya_route -> who -> repo_of; a factory Obeya is not on for answers fail(404,"),
    ("GET /annex/obeya/who", 409, ACTS, "refused",
     "the standing read reaches refused, whose Conflict arm answers CONFLICT"),
    ("GET /annex/obeya/who", 422, ACTS, "refused",
     "obeya_route -> who -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /annex/obeya/who", 502, ACTS, "not_known",
     "the standing read reaches refused, whose fallback not_known answers BAD_GATEWAY"),
    ("GET /annex/obeya/who", 503, ACTS, "site_of",
     "obeya_route -> who -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /annex/obeya/who", 504, READABLE, "ran_out",
     "the who arm -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /api/<factory>/messages", 400, WEB, "post_message",
     "chat_data -> post_message; a message with no text is BAD_REQUEST in the handler itself"),
    ("POST /api/<factory>/messages", 401, WEB, "post_message",
     "dispatch -> chat_data -> post_message; sender_of finds no key and the handler itself answers UNAUTHORIZED"),
    ("POST /api/<factory>/messages", 403, WEB, "post_message",
     "chat_data -> post_message; the sender may not message this factory, FORBIDDEN in the handler itself"),
    ("POST /api/<factory>/messages", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("POST /api/<factory>/messages", 409, WEB, "post_message",
     "chat_data -> post_message; a key used for another text is CONFLICT in the handler itself"),
    ("POST /api/<factory>/messages", 429, WEB, "post_message",
     "post_message -> take_message refusing past MESSAGES_PER_HOUR is TOO_MANY_REQUESTS in post_message's own body"),
    ("POST /api/<factory>/messages", 500, WEB, "post_message",
     "chat_data -> post_message; a message the store does not take is INTERNAL_SERVER_ERROR in its own body"),
    ("POST /annex/obeya/f/<factory>/file", 400, OBEYA, "obeya_file",
     "obeya_file answers BAD_REQUEST itself when rules::filing rejects the body"),
    ("POST /annex/obeya/f/<factory>/file", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/file", 409, OBEYA, "file_target",
     "obeya_file -> file_target; releases not both made, or the epic not open, is refusal StatusCode::CONFLICT in file_target"),
    ("POST /annex/obeya/f/<factory>/file", 422, ACTS, "refused",
     "obeya_file -> ticket_acts::file -> refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/file", 502, OBEYA, "obeya_file",
     "obeya_file answers BAD_GATEWAY itself when the filed numbers cannot be read or the milestone place is refused"),
    ("POST /annex/obeya/f/<factory>/file", 503, OBEYA, "obeya_file",
     "obeya_file answers SERVICE_UNAVAILABLE itself when the factory has no milestone sites"),
    ("POST /annex/obeya/f/<factory>/file", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/queue", 400, OBEYA, "obeya_move",
     "obeya_move answers BAD_REQUEST itself when the body is not a queue move"),
    ("POST /annex/obeya/f/<factory>/queue", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/queue", 409, OBEYA, "obeya_move",
     "obeya_move -> queue::apply refusing the move is error StatusCode::CONFLICT in obeya_move's own body"),
    ("POST /annex/obeya/f/<factory>/queue", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/queue", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY"),
    ("POST /annex/obeya/f/<factory>/queue", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /annex/obeya/f/<factory>/queue", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/releases/apply", 400, OBEYA, "obeya_apply",
     "obeya_apply answers BAD_REQUEST itself when the press names no plan"),
    ("POST /annex/obeya/f/<factory>/releases/apply", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/releases/apply", 409, OBEYA, "obeya_apply",
     "obeya_apply answers CONFLICT itself when the board moved since the plan (PLAN_STALE)"),
    ("POST /annex/obeya/f/<factory>/releases/apply", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/releases/apply", 502, OBEYA, "write_releases",
     "obeya_apply -> write_releases; a failed milestone write is refuse(StatusCode::BAD_GATEWAY in write_releases"),
    ("POST /annex/obeya/f/<factory>/releases/apply", 503, OBEYA, "write_releases",
     "obeya_apply -> write_releases; no milestone sites is refuse(StatusCode::SERVICE_UNAVAILABLE in write_releases"),
    ("POST /annex/obeya/f/<factory>/releases/apply", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/releases/move", 400, OBEYA, "obeya_place",
     "obeya_place answers BAD_REQUEST itself for a press without a pin, a to, a numeric at, or a named basis"),
    ("POST /annex/obeya/f/<factory>/releases/move", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/releases/move", 409, OBEYA, "obeya_place",
     "obeya_place answers CONFLICT itself for a stale basis, a slot that is not open, or release::place refusing"),
    ("POST /annex/obeya/f/<factory>/releases/move", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/releases/move", 502, OBEYA, "write_releases",
     "obeya_place -> write_releases; a failed milestone write is refuse(StatusCode::BAD_GATEWAY"),
    ("POST /annex/obeya/f/<factory>/releases/move", 503, OBEYA, "write_releases",
     "obeya_place -> write_releases; no milestone sites is refuse(StatusCode::SERVICE_UNAVAILABLE"),
    ("POST /annex/obeya/f/<factory>/releases/move", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/releases/plan", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/releases/plan", 409, OBEYA, "plans",
     "obeya_plan -> plans; releases or queue not read yet is refusal StatusCode::CONFLICT in plans' own body"),
    ("POST /annex/obeya/f/<factory>/releases/plan", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/releases/plan", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY"),
    ("POST /annex/obeya/f/<factory>/releases/plan", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /annex/obeya/f/<factory>/releases/plan", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/releases/prepare", 400, OBEYA, "release_press",
     "obeya_prepare -> release_press; a press naming no kind of release is refuse(StatusCode::BAD_REQUEST in release_press"),
    ("POST /annex/obeya/f/<factory>/releases/prepare", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/releases/prepare", 409, OBEYA, "obeya_prepare",
     "obeya_prepare answers CONFLICT itself when the offer cannot be prepared or the pass refuses with Refused::Conflict"),
    ("POST /annex/obeya/f/<factory>/releases/prepare", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/releases/prepare", 502, OBEYA, "release_failed",
     "obeya_prepare -> release_failed; a press GitHub failed is error(StatusCode::BAD_GATEWAY in release_failed"),
    ("POST /annex/obeya/f/<factory>/releases/prepare", 503, OBEYA, "obeya_prepare",
     "obeya_prepare answers SERVICE_UNAVAILABLE itself with no milestone setup or sites"),
    ("POST /annex/obeya/f/<factory>/releases/prepare", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/releases/release", 400, OBEYA, "release_press",
     "obeya_release -> release_press; a press naming no kind of release is refuse(StatusCode::BAD_REQUEST in release_press"),
    ("POST /annex/obeya/f/<factory>/releases/release", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/releases/release", 409, OBEYA, "obeya_release",
     "obeya_release answers CONFLICT itself when the offer is not prepared or the pass refuses with Refused::Conflict"),
    ("POST /annex/obeya/f/<factory>/releases/release", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/releases/release", 502, OBEYA, "release_failed",
     "obeya_release -> release_failed; a press GitHub failed is error(StatusCode::BAD_GATEWAY in release_failed"),
    ("POST /annex/obeya/f/<factory>/releases/release", 503, OBEYA, "obeya_release",
     "obeya_release answers SERVICE_UNAVAILABLE itself with no milestone setup or sites"),
    ("POST /annex/obeya/f/<factory>/releases/release", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/report", 400, WEB, "read_body_within",
     "obeya_whole reads its body through read_body_within, which answers BAD_REQUEST when the request cannot be read"),
    ("POST /annex/obeya/f/<factory>/report", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/report", 409, ACTS, "refused",
     "the report door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("POST /annex/obeya/f/<factory>/report", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/report", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY (obeya_report's own refusals are in web/debug_output.rs)"),
    ("POST /annex/obeya/f/<factory>/report", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /annex/obeya/f/<factory>/report", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/act", 400, OBEYA, "obeya_act",
     "obeya_act answers BAD_REQUEST itself for a press of kind log, a body that is not an answer, or a body that is not a press"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/act", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/act", 409, OBEYA, "obeya_act",
     "obeya_act answers CONFLICT itself for To the top before the first sync"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/act", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/act", 502, WEB, "press_on",
     "obeya_act -> press_on; the issue read failing is refuse(StatusCode::BAD_GATEWAY in press_on"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/act", 503, WEB, "answer_routed",
     "obeya_act -> obeya_answer -> answer_routed; a factory without the answer feature is refuse(StatusCode::SERVICE_UNAVAILABLE in answer_routed"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/act", 504, WEB, "answer_on",
     "answer_routed -> answer_on; tehas answer with no answer in time is refuse(StatusCode::GATEWAY_TIMEOUT in answer_on"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/change", 400, OBEYA, "object",
     "obeya_walk -> object; a body that is not a JSON object is refuse(StatusCode::BAD_REQUEST in object"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/change", 403, ACTS, "target",
     "obeya_walk -> App::walk -> ticket_acts::walk -> change -> target; a person who cannot read the repository is fail(403, in target"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/change", 409, OBEYA, "unfrozen",
     "obeya_walk -> unfrozen; text frozen while the ticket or its epic is planned or built is refuse(StatusCode::CONFLICT in unfrozen"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/change", 422, ACTS, "refused",
     "change -> save -> refused maps GitHub's Refused outcome on the edit to fail(422,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/change", 502, ACTS, "not_known",
     "the door's presses reach refused, whose fallback not_known answers BAD_GATEWAY"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/change", 503, ACTS, "site_of",
     "change -> target -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/change", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/comment", 400, OBEYA, "obeya_comment",
     "obeya_comment answers BAD_REQUEST itself for a press with no comment, nothing to post, or a text too long"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/comment", 403, READER, "shown",
     "obeya_factory -> obeya_reader -> App::shown; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/comment", 409, OBEYA, "obeya_comment",
     "obeya_comment's guard answering an open millwright ask it does not answer is json_answer(StatusCode::CONFLICT, ASK_WAITS) in the handler"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/comment", 422, ACTS, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/comment", 502, OBEYA, "obeya_comment",
     "obeya_comment answers StatusCode::BAD_GATEWAY itself when the issue read for the ask fails"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/comment", 503, ACTS, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/comment", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/text", 400, OBEYA, "obeya_text",
     "obeya_text answers BAD_REQUEST itself when the press holds nothing to add or rules::point_of refuses"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/text", 403, ACTS, "target",
     "obeya_text -> ticket_acts::append -> target; a person who cannot read the repository is fail(403, in target"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/text", 409, OBEYA, "unfrozen",
     "obeya_text -> unfrozen; text frozen while the ticket or its epic is planned or built is refuse(StatusCode::CONFLICT in unfrozen"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/text", 422, ACTS, "refused",
     "obeya_text -> ticket_acts::append -> target -> seen -> refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/text", 502, READER, "shown",
     "obeya_reader -> App::shown, which maps a triage error to StatusCode::BAD_GATEWAY"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/text", 503, ACTS, "site_of",
     "append -> target -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/text", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/withdraw", 400, OBEYA, "object",
     "obeya_walk -> object; a body that is not a JSON object is refuse(StatusCode::BAD_REQUEST in object"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/withdraw", 403, ACTS, "target",
     "obeya_walk -> App::walk -> ticket_acts::walk -> withdraw -> target; a person who cannot read the repository is fail(403, in target"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/withdraw", 409, ACTS, "withdraw",
     "obeya_walk -> walk -> serve -> withdraw; the issue already closed is fail(409, in withdraw's own body"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/withdraw", 422, ACTS, "refused",
     "withdraw -> ticket_port::press_as, whose Pressed::Failed goes to refused mapping GitHub's Refused outcome to fail(422,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/withdraw", 502, ACTS, "not_known",
     "the door's presses reach refused, whose fallback not_known answers BAD_GATEWAY"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/withdraw", 503, ACTS, "site_of",
     "withdraw -> site_of; no site reaching GitHub for the factory answers fail(503,"),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/withdraw", 504, READABLE, "ran_out",
     "obeya_reader -> App::right_to -> ran_out; a question without an answer in its time is GATEWAY_TIMEOUT"),
    ("POST /annex/obeya/take", 400, WEB, "take",
     "obeya_route -> take; a body that is not JSON, or without a code and a verifier, is BAD_REQUEST in take's own body"),
];

/// Does the file answer the fault for its owning function: in the text
/// of any function of that name.
fn answers(text: &str, file: &str, func: &str, n: u16) -> bool {
    fn_texts(text, func).iter().any(|b| says(b, file, n))
}

/// The answer of one documented pair: an owning function's own text
/// says the fault, or the `NAMED` table carries this very route and
/// number and the function it names says it, or an owning function's
/// own text holds a `SHARED` gate's token and the named gate says it.
/// The lists are parameters so the red fixtures can hold them open and
/// closed; the real check passes the consts.
fn answer_of(
    route: &str,
    n: u16,
    owners: &[(String, String)],
    named: &[(&str, u16, &str, &str, &str)],
    shared: &[(&str, &str, &str)],
    file_of: &mut dyn FnMut(&str) -> String,
) -> bool {
    owners
        .iter()
        .any(|(file, func)| answers(&file_of(file), file, func, n))
        || named.iter().any(|(r, m, file, helper, _why)| {
            *r == route && *m == n && answers(&file_of(file), file, helper, n)
        })
        || owners.iter().any(|(file, func)| {
            let text = file_of(file);
            shared.iter().any(|(token, gate_file, gate)| {
                fn_texts(&text, func).iter().any(|b| b.contains(token))
                    && answers(&file_of(gate_file), gate_file, gate, n)
            })
        })
}

/// The per-function check bites: a fault written in one function's text
/// answers that function alone, and a `NAMED` pair answers only for the
/// route it names. The synthetic file stands where the real ones stand:
/// `keeper` writes the fault, `other` writes nothing of its own.
#[test]
fn a_fault_said_in_one_function_does_not_answer_for_another() {
    let text = "fn keeper() {\n    StatusCode::FORBIDDEN\n}\nfn other() {\n    ok()\n}";
    let mut files = |f: &str| -> String {
        assert_eq!(f, "f.rs");
        text.to_owned()
    };
    let keeper = [("f.rs".to_owned(), "keeper".to_owned())];
    let stranger = [("f.rs".to_owned(), "other".to_owned())];
    assert!(answer_of("GET /x", 403, &keeper, &[], &[], &mut files));
    assert!(
        !answer_of("GET /x", 403, &stranger, &[], &[], &mut files),
        "the fault does not answer for the function that does not write it",
    );
    let other_door = [("GET /y", 403u16, "f.rs", "keeper", "another door's pair")];
    assert!(
        !answer_of("GET /x", 403, &stranger, &other_door, &[], &mut files),
        "the pair of another route answers nothing for this door, though its function says the fault",
    );
    let mine = [("GET /x", 403u16, "f.rs", "keeper", "this door's pair")];
    assert!(
        answer_of("GET /x", 403, &stranger, &mine, &[], &mut files),
        "the pair for this route, and only it, answers through the named function",
    );
}

/// Neither a comment nor a string may hold an answer: a fault name that
/// stands only in prose answers nothing, while the code around it still
/// does. The reading that let a `// StatusCode::FORBIDDEN` comment or a
/// string stand in for an answer is gone.
#[test]
fn neither_a_comment_nor_a_string_holds_an_answer() {
    let hidden = "fn keeper() {\n    // StatusCode::FORBIDDEN\n    ok()\n}";
    assert!(says(hidden, "f.rs", 403), "the raw text does hold the name");
    assert!(
        !says(&code_only(hidden), "f.rs", 403),
        "the comment answers nothing",
    );
    let said = "fn keeper() {\n    let hint = \"StatusCode::FORBIDDEN\";\n    ok()\n}";
    assert!(says(said, "f.rs", 403), "the raw text does hold the name");
    assert!(
        !says(&code_only(said), "f.rs", 403),
        "the string answers nothing",
    );
    let both = "fn keeper() {\n    let url = \"http://x\"; // StatusCode::FORBIDDEN\n    StatusCode::FORBIDDEN\n}";
    assert!(
        says(&code_only(both), "f.rs", 403),
        "the code answers, whatever prose stands beside it",
    );
}

/// A borrowed gate must be called by the door itself: the token answers
/// only inside the owning function's own text. A call another function
/// makes, or one that stands only in a comment, borrows nothing.
#[test]
fn a_borrowed_gate_must_be_called_by_the_door_itself() {
    let text = "fn door() {\n    ticket_acts::walk();\n    ok()\n}\n\
                fn stranger() {\n    ticket_acts::walk();\n}\n\
                fn quiet() {\n    // ticket_acts::walk\n    ok()\n}\n\
                fn walk() {\n    StatusCode::FORBIDDEN\n}";
    let shared = [("ticket_acts::walk", "f.rs", "walk")];
    let mut files = |_f: &str| -> String { code_only(text) };
    let door = [("f.rs".to_owned(), "door".to_owned())];
    let stranger = [("f.rs".to_owned(), "stranger".to_owned())];
    let quiet = [("f.rs".to_owned(), "quiet".to_owned())];
    assert!(
        answer_of("GET /x", 403, &door, &[], &shared, &mut files),
        "the door that calls the gate borrows its answer",
    );
    assert!(
        !answer_of("GET /q", 403, &quiet, &[], &shared, &mut files),
        "a call that stands only in a comment borrows nothing",
    );
    // The family's other doors borrow nothing from `door`'s call: the
    // route-keyed table, not the file, is what answers for them.
    let keyed = [("GET /other", 403u16, "f.rs", "walk", "another door's pair")];
    assert!(
        !answer_of("GET /x", 403, &stranger, &keyed, &[], &mut files),
        "no other door's pair answers for this route",
    );
}

/// The faults this test does not read because one hop stands in the
/// way: Obeya's POST doors and the messages door
/// answer 413 in the gate of `web.rs` that reads their body, a hop the
/// route reader cannot follow (#2197), and no text in the reader's
/// vocabulary can name it without becoming a second owner of the route
/// knowledge. Each pair is proven at the interface instead, by
/// `the_obeya_post_doors_answer_413_over_the_body_cap` in
/// `crates/workshop/tests/it/obeya_routes.rs`, and
/// `the_messages_door_answers_413_over_the_body_cap` in
/// `crates/workshop/tests/it/web.rs`, which post a body of the cap and
/// one byte to the running App. Listed by route and number: every other
/// fault of these doors still answers in the code here.
#[rustfmt::skip]
const AT_INTERFACE: [(&str, u16); 14] = [
    // The chat's messages door reads its body in the same gate.
    ("POST /api/<factory>/messages", 413),
    // Obeya's twelve factory doors and the frame code's door. Their
    // bodies are read in the handlers behind `obeya_factory`, which the
    // table names as the routes' owner, so no text it reads can reach
    // the answer, and the named gate would only answer from the file's
    // other doors: decorative. The interface proof is the check.
    ("POST /annex/obeya/f/<factory>/queue", 413),
    ("POST /annex/obeya/f/<factory>/releases/apply", 413),
    ("POST /annex/obeya/f/<factory>/releases/move", 413),
    ("POST /annex/obeya/f/<factory>/releases/prepare", 413),
    ("POST /annex/obeya/f/<factory>/releases/release", 413),
    ("POST /annex/obeya/f/<factory>/report", 413),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/act", 413),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/change", 413),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/comment", 413),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/text", 413),
    ("POST /annex/obeya/f/<factory>/ticket/<n>/withdraw", 413),
    ("POST /annex/obeya/f/<factory>/file", 413),
    ("POST /annex/obeya/take", 413),
];

/// Every fault a gated operation documents is said by the code that
/// answers it: mapped through the table, the literal stands in an
/// owning function's own text, or in the function a route-keyed `NAMED`
/// pair names, or in a `SHARED` gate the owning function calls.
#[test]
fn the_documented_faults_answer_in_the_code() {
    let ops = doc_ops(&doc_text());
    let owners = route_owners();
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut file_of = |file: &str| {
        texts
            .entry(file.to_owned())
            .or_insert_with(|| {
                let raw = std::fs::read_to_string(root().join(file)).unwrap();
                code_only(&raw)
            })
            .clone()
    };
    let mut checked = 0;
    for (route, op) in &ops {
        let Some(own) = owners.get(route) else {
            continue; // the Interface's
        };
        for n in op.statuses.iter().filter(|m| **m >= 400) {
            if AT_INTERFACE.contains(&(route.as_str(), *n)) {
                continue; // proven at the interface, named above
            }
            let found = answer_of(route, *n, own, &NAMED, &SHARED, &mut file_of);
            assert!(
                found,
                "{route} documents {n}, which the answering code does not say",
            );
            checked += 1;
        }
    }
    assert!(checked > 40, "the faults checked: {checked}");
}

const RELAY_GET: &str = "GET /relay/<annex>/<path>";
const RELAY_POST: &str = "POST /relay/<annex>/<path>";
const VIEW: &str = "GET /v/<part>/<view>";
const FRAME: &str = "GET /auth/frame";
const PROGRAM_RELAY: &str = "crates/program/src/relay.rs";

/// The faults the document names for the routes of the landing site that the
/// Interface's program answers, each with the function there that says it, or the
/// one here whose answer the program passes on.
#[rustfmt::skip]
const THEIRS: [(&str, u16, &str, &str, &str); 27] = [
    (RELAY_GET, 400, PROGRAM_RELAY, "answer", "a relay header named twice, a path or a version"),
    (RELAY_GET, 401, PROGRAM_RELAY, "answer", "no session"),
    (RELAY_GET, 403, PROGRAM_RELAY, "answer", "a call that is not the page's own"),
    (RELAY_GET, 404, PROGRAM_RELAY, "answer", "no annex of the name"),
    (RELAY_GET, 409, PROGRAM_RELAY, "industrys", "reload"),
    (RELAY_GET, 429, PROGRAM_RELAY, "no_stream", "no place for a stream"),
    (RELAY_GET, 502, PROGRAM_RELAY, "unreadable", "an answer that is not passed on"),
    (RELAY_GET, 503, PROGRAM_RELAY, "not_answering", "down"),
    (RELAY_GET, 504, PROGRAM_RELAY, "failed", "no answer in time"),
    (RELAY_POST, 400, PROGRAM_RELAY, "answer", "as the read, and a method"),
    (RELAY_POST, 401, PROGRAM_RELAY, "answer", "no session"),
    (RELAY_POST, 403, PROGRAM_RELAY, "answer", "a call that is not the page's own"),
    (RELAY_POST, 404, PROGRAM_RELAY, "answer", "no annex of the name"),
    (RELAY_POST, 409, PROGRAM_RELAY, "industrys", "reload"),
    (RELAY_POST, 413, PROGRAM_RELAY, "json_of", "a body over the limit"),
    (RELAY_POST, 429, PROGRAM_RELAY, "no_call", "no place for a press"),
    (RELAY_POST, 502, PROGRAM_RELAY, "unreadable", "an answer that is not passed on"),
    (RELAY_POST, 503, PROGRAM_RELAY, "not_answering", "down"),
    (RELAY_POST, 504, PROGRAM_RELAY, "failed", "no answer in time"),
    (VIEW, 404, "crates/program/src/web.rs", "not_found", "view_page -> not_found_of"),
    (VIEW, 429, "crates/program/src/door.rs", "words", "no_page, one's own share"),
    (VIEW, 502, "crates/program/src/reader.rs", "unsure", "view_page -> unsure or awaited"),
    (VIEW, 503, "crates/program/src/door.rs", "words", "no_page, all places"),
    (FRAME, 400, "crates/auth/src/sign_in.rs", "frame", "an origin or a challenge that is none"),
    (FRAME, 404, INSIDE_FRAME, "frame", "no annex's door is open: industry's answer, passed on"),
    (FRAME, 429, "crates/program/src/door.rs", "words", "no_page, one's own share"),
    (FRAME, 503, INSIDE_FRAME, "frame", "no code: industry's answer, passed on"),
];
const INSIDE_FRAME: &str = "crates/workshop/src/inside/frame.rs";

/// What the document says of the routes of [`THEIRS`] is what the Interface that
/// industry is built with answers: the same faults, no more and no fewer, and
/// each said by its function. The relay's file says no fault that is not named.
#[test]
fn the_documented_faults_of_the_interface_s_routes_answer_in_its_code() {
    let ops = doc_ops(&doc_text());
    let theirs = checkout(&root()).unwrap_or_else(|e| panic!("{e}"));
    let text = |file: &str| {
        let folder = if file == INSIDE_FRAME {
            root()
        } else {
            theirs.clone()
        };
        let raw = std::fs::read_to_string(folder.join(file)).unwrap();
        code_only(raw.split("#[cfg(test)]\nmod ").next().unwrap())
    };
    for (route, n, file, func, why) in THEIRS {
        assert!(
            answers(&text(file), file, func, n),
            "{route} {n}, {file} {func}: {why}"
        );
    }
    let named = |of: &str| -> BTreeSet<u16> {
        let its = THEIRS.iter().filter(|(route, ..)| *route == of);
        its.map(|(_, n, ..)| *n).collect()
    };
    for route in [RELAY_GET, RELAY_POST, VIEW, FRAME] {
        let faults = ops[route].statuses.iter().filter(|n| **n >= 400);
        assert_eq!(
            faults.copied().collect::<BTreeSet<_>>(),
            named(route),
            "{route}"
        );
    }
    let relay = text(PROGRAM_RELAY);
    let said = (400..600).filter(|n| status_name(*n).is_some() && says(&relay, PROGRAM_RELAY, *n));
    let both = &named(RELAY_GET) | &named(RELAY_POST);
    assert_eq!(said.collect::<BTreeSet<_>>(), both, "the relay's own file");
}

/// The other way of the refs above: no schema published in `api/` may be
/// left out of the document. A schema that joins `api/` and names nothing
/// there parts the contract from its one listing unseen. Each schema's
/// samples are walked through the code that answers them, not here: the
/// status document through the command in
/// `crates/industry/tests/it/status_view_command.rs`, the view list
/// through the keeper in `crates/workshop/src/web/view_lists.rs`.
#[test]
fn every_schema_of_api_is_named_by_the_document() {
    let mut schemas: Vec<String> = std::fs::read_dir(root().join("api"))
        .expect("api/")
        .map(|e| {
            e.expect("an entry of api/")
                .file_name()
                .into_string()
                .unwrap()
        })
        .filter(|n| n.ends_with(".schema.json"))
        .collect();
    schemas.sort();
    assert!(!schemas.is_empty(), "api publishes schemas to name");
    let refs = doc_refs(&doc_text());
    for s in &schemas {
        assert!(
            refs.iter().any(|r| r == s),
            "the document leaves out api/{s}"
        );
    }
}
