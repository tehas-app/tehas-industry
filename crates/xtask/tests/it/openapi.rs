//! `api/openapi.yaml` and the router answer the same routes, both ways,
//! and the document holds together: the route set comes from the reader's
//! ROUTES table alone, every templated path declares its path parameters,
//! every `$ref` names a schema document in `api/`, and the samples pass
//! the schemas (#2092).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use testing::schema::check;
use xtask::root;
use xtask::surface::ROUTES;
use xtask::surface::code::Code;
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
/// read through the reader itself: the mapping shares the table's owner.
fn route_owners() -> BTreeMap<String, Vec<(String, String)>> {
    let sources: Vec<&str> = ROUTES
        .iter()
        .filter(|s| s.kind == "route")
        .map(|s| s.file)
        .collect();
    let code = Code::load(&root(), &sources).expect("the route files parse");
    let mut owners: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for s in ROUTES.iter().filter(|s| s.kind == "route") {
        let set = routes::routes(&code, s.file, s.func, s.prefix).unwrap_or_else(|e| panic!("{e}"));
        for r in set {
            owners
                .entry(r)
                .or_default()
                .push((s.file.to_owned(), s.func.to_owned()));
        }
    }
    owners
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

/// How a file says a fault: the wizard's family answers with a number,
/// the rest of the doors with the tower's name. The wizard's numbers are
/// matched with the whitespace gone, so an arm written across lines
/// still says its number, and the digits must end and the name must
/// begin: `status:4220` and `http_status:422` say no 422. The text
/// arrives with comments and strings already gone: see `code_only`.
fn says(text: &str, file: &str, n: u16) -> bool {
    if file.ends_with("wizard_api.rs") {
        let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if flat.contains(&format!("fail({n},")) {
            return true;
        }
        // The digits must end and the name must begin: status:4220 says
        // no 422, and http_status:422 says no 422 either (#2231).
        let pat = format!("status:{n}");
        let mut from = 0usize;
        while let Some(found) = flat[from..].find(&pat) {
            let at = from + found;
            let after = at + pat.len();
            let begun = at == 0
                || !flat[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            let ended = !flat[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit());
            if begun && ended {
                return true;
            }
            from = at + 1;
        }
        false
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
/// there: an `r` that ends an identifier starts nothing, while a `b` or
/// `c` prefix that begins no identifier is part of the head, so `br"`
/// and `cr"` open raw strings too (#2231).
fn raw_head(cs: &[char], i: usize) -> Option<usize> {
    let mut at = i;
    if at > 0
        && (cs[at - 1] == 'b' || cs[at - 1] == 'c')
        && !(at > 1 && (cs[at - 2].is_alphanumeric() || cs[at - 2] == '_'))
    {
        at -= 1;
    }
    if at > 0 && (cs[at - 1].is_alphanumeric() || cs[at - 1] == '_') {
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
        vec!["obeyaKey", "senderKey", "session", "wizardKey"],
        "the document's schemes",
    );
    assert_eq!(schemes["senderKey"]["type"], "http");
    assert_eq!(schemes["senderKey"]["scheme"], "bearer");
    for (name, header) in [
        ("wizardKey", "x-industry-wizard"),
        ("obeyaKey", "x-industry-obeya"),
        ("session", "x-industry-session"),
    ] {
        assert_eq!(schemes[name]["type"], "apiKey", "{name}");
        assert_eq!(schemes[name]["in"], "header", "{name}");
        assert_eq!(schemes[name]["name"], header, "{name}");
    }
    let web = std::fs::read_to_string(root().join("crates/workshop/src/web.rs"))
        .expect("web.rs is there");
    for header in [
        "x-industry-wizard",
        "x-industry-obeya",
        "x-industry-session",
    ] {
        assert!(
            web.contains(&format!("\"{header}\"")),
            "the document's header {header} is not read in web.rs",
        );
    }
    assert!(
        web.contains("site::bearer"),
        "the sender's bearer key is not read in web.rs",
    );
}

/// The door each operation stands behind is written into it: the
/// messages take the sender key, the wizard and Obeya families their
/// own key with a person's session, all but the four seats' entries.
#[test]
fn every_operation_declares_the_key_of_its_door() {
    let ops = doc_ops(&doc_text());
    let mut checked = 0;
    for (route, op) in &ops {
        let want: &[&str] = if route.contains(" /api/") {
            &["senderKey"]
        } else if route == "POST /wizard/take" || route == "GET /wizard/serves" {
            &["wizardKey"]
        } else if route.contains(" /wizard/") {
            &["wizardKey", "session"]
        } else if route == "POST /obeya/take" || route == "GET /obeya/serves" {
            &["obeyaKey"]
        } else if route.contains(" /obeya/") {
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
const WIZ: &str = "crates/workshop/src/wizard_api.rs";
const OBEYA: &str = "crates/workshop/src/web/obeya.rs";

const SITE: &str = "crates/site/src/lib.rs";

/// The gates a door borrows an answer from by calling it: the token the
/// owning function's own text must hold, the gate's file, and the gate
/// function whose text says the fault. A token that stands only in a
/// comment, or in another function of the file, borrows nothing: the
/// door itself must make the call, and comments are gone before any
/// matching. The body gate's token is absent on purpose: the doors that
/// read their bodies past this file's view answer at the interface, in
/// `AT_INTERFACE`. Every pair must answer a documented fault on its
/// own: `every_shared_gate_carries_weight` weighs each entry and goes
/// red on a decorative one. The wizard's gates answer through the
/// route-keyed `NAMED` table today, so the list stands empty; a pair
/// earns its place by carrying weight (#2231).
const SHARED: [(&str, &str, &str); 0] = [];

/// The pairs a door answers through a function other than its owner:
/// the route, the number, the file of the answering function, that
/// function's name, and the way there. Every pair names the function
/// whose own text says the literal: no reading goes across a file or a
/// function boundary beyond the `SHARED` gates, and no pair answers for
/// a route it does not name. A route and number the table does not
/// carry, with no owning text saying it and no gate called, fails the
/// test: that is the document naming a fault no code answers.
#[rustfmt::skip]
const NAMED: [(&str, u16, &str, &str, &str); 203] = [
    ("GET /api/<factory>/messages/<id>", 401, WEB, "message_answer",
     "dispatch -> chat_data -> message_answer; sender_of finds no key, the handler itself answers UNAUTHORIZED"),
    ("GET /api/<factory>/messages/<id>", 403, WEB, "message_answer",
     "chat_data -> message_answer; the sender may not message this factory, the handler itself answers FORBIDDEN"),
    ("GET /api/<factory>/messages/<id>", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /auth/frame", 400, WEB, "frame",
     "auth_router GET /auth/frame -> h_frame -> App::frame; an origin that is not the wizard's or Obeya's, or a challenge that is not one, is BAD_REQUEST in frame's own body"),
    ("GET /auth/frame", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /auth/frame", 503, WEB, "frame",
     "h_frame -> App::frame; auth.frame_code failing is SERVICE_UNAVAILABLE in frame's own body"),
    ("GET /host/bridge.json", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /host/obeya/ticket/<n>", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /host/ticket/<n>", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("GET /obeya/f/<factory>/activity", 400, OBEYA, "obeya_activity",
     "obeya_factory -> obeya_activity; a missing or non-numeric issue param is BAD_REQUEST in the handler itself"),
    ("GET /obeya/f/<factory>/activity", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; wizard_api::triage answering not-a-reader is refused FORBIDDEN in obeya_reader"),
    ("GET /obeya/f/<factory>/activity", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/activity", 422, WIZ, "refused",
     "read gate obeya_reader -> wizard_api::triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/activity", 502, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; a triage error maps to StatusCode::BAD_GATEWAY in obeya_reader"),
    ("GET /obeya/f/<factory>/activity", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site reaching GitHub for the factory answers fail(503,"),
    ("GET /obeya/f/<factory>/events", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN before the stream is ever opened"),
    ("GET /obeya/f/<factory>/events", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/events", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/events", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /obeya/f/<factory>/events", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /obeya/f/<factory>/queue", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/queue", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/queue", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/queue", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /obeya/f/<factory>/queue", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /obeya/f/<factory>/releases", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/releases", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/releases", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/releases", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /obeya/f/<factory>/releases", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /obeya/f/<factory>/report", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/report", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/report", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/report", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error (reporter's GitHub read, through triage) to StatusCode::BAD_GATEWAY"),
    ("GET /obeya/f/<factory>/report", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /obeya/f/<factory>/skills", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/skills", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/skills", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/skills", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /obeya/f/<factory>/skills", 503, WEB, "skills_answer",
     "obeya_factory -> skills_answer; a factory whose skills cannot be read is SERVICE_UNAVAILABLE in skills_answer's own body"),
    ("GET /obeya/f/<factory>/ticket/<n>", 400, WEB, "ticket_of",
     "obeya_ticket -> obeya_ticket_saying -> ticket_of; an issue number that is not a number in range is BAD_REQUEST in ticket_of"),
    ("GET /obeya/f/<factory>/ticket/<n>", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/ticket/<n>", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/ticket/<n>", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/ticket/<n>", 502, WEB, "ticket_view",
     "obeya_ticket_saying -> ticket_view; the issue read failing is refused BAD_GATEWAY in ticket_view"),
    ("GET /obeya/f/<factory>/ticket/<n>", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /obeya/f/<factory>/ticket/<n>/debug", 400, WEB, "ticket_of",
     "obeya_debug -> ticket_of; a bad issue number is BAD_REQUEST in ticket_of"),
    ("GET /obeya/f/<factory>/ticket/<n>/debug", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/ticket/<n>/debug", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/ticket/<n>/debug", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/ticket/<n>/debug", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY (obeya_debug itself is in web/debug_output.rs, outside the three files)"),
    ("GET /obeya/f/<factory>/ticket/<n>/debug", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /obeya/f/<factory>/ticket/<n>/entry/<id>", 400, WEB, "ticket_of",
     "obeya_entry -> ticket_of; a bad issue number is BAD_REQUEST in ticket_of"),
    ("GET /obeya/f/<factory>/ticket/<n>/entry/<id>", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/ticket/<n>/entry/<id>", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/ticket/<n>/entry/<id>", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/ticket/<n>/entry/<id>", 502, OBEYA, "obeya_entry",
     "obeya_entry answers StatusCode::BAD_GATEWAY itself when the recent issue read fails"),
    ("GET /obeya/f/<factory>/ticket/<n>/entry/<id>", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /obeya/f/<factory>/ticket/<n>/session", 400, OBEYA, "obeya_session",
     "obeya_session itself answers BAD_REQUEST when the offset is not a number of bytes"),
    ("GET /obeya/f/<factory>/ticket/<n>/session", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/ticket/<n>/session", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/ticket/<n>/session", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/ticket/<n>/session", 502, OBEYA, "obeya_session",
     "obeya_session answers StatusCode::BAD_GATEWAY itself when the issue or the console cannot be read"),
    ("GET /obeya/f/<factory>/ticket/<n>/session", 503, OBEYA, "obeya_session",
     "obeya_session answers SERVICE_UNAVAILABLE itself while no console has been given for the factory"),
    ("GET /obeya/f/<factory>/ticket/<n>/session", 504, OBEYA, "obeya_session",
     "obeya_session answers GATEWAY_TIMEOUT itself when the console read passes CONSOLE_WAIT"),
    ("GET /obeya/f/<factory>/tickets", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("GET /obeya/f/<factory>/tickets", 409, WIZ, "refused",
     "the door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/f/<factory>/tickets", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/f/<factory>/tickets", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY"),
    ("GET /obeya/f/<factory>/tickets", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /obeya/who", 400, WIZ, "who",
     "the gate who answers 400 in its own body; the typed accessor of the same name says no fault"),
    ("GET /obeya/who", 403, WIZ, "refused",
     "obeya_route -> wizard_api::who -> standing; refused maps GitHub's Forbidden outcome to fail(403,"),
    ("GET /obeya/who", 404, WIZ, "repo_of",
     "obeya_route -> who -> repo_of; a factory Obeya is not on for answers fail(404,"),
    ("GET /obeya/who", 409, WIZ, "refused",
     "the standing read reaches refused, whose Conflict arm answers CONFLICT"),
    ("GET /obeya/who", 422, WIZ, "refused",
     "obeya_route -> who -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /obeya/who", 502, WIZ, "refused",
     "the standing read reaches refused, whose fallback arm answers BAD_GATEWAY"),
    ("GET /obeya/who", 503, WIZ, "site_of",
     "obeya_route -> who -> standing -> site_of; no site for the factory answers fail(503,"),
    ("GET /wizard/who", 400, WIZ, "who",
     "the gate who answers 400 in its own body; the typed accessor of the same name says no fault"),
    ("GET /wizard/who", 401, WEB, "wizard_route",
     "dispatch -> wizard_route; a missing or wrong wizard key, or a dead session, is refused UNAUTHORIZED in wizard_route's own body"),
    ("GET /wizard/who", 403, WIZ, "refused",
     "wizard_route -> serve -> who -> standing; refused maps GitHub's Forbidden outcome to fail(403,"),
    ("GET /wizard/who", 404, WIZ, "repo_of",
     "serve -> who -> repo_of; a factory the wizard is not on for answers fail(404,"),
    ("GET /wizard/who", 409, WIZ, "refused",
     "the standing read reaches refused, whose Conflict arm answers CONFLICT"),
    ("GET /wizard/who", 422, WIZ, "refused",
     "serve -> who -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("GET /wizard/who", 502, WIZ, "refused",
     "the standing read reaches refused, whose fallback arm answers BAD_GATEWAY"),
    ("GET /wizard/who", 503, WIZ, "site_of",
     "serve -> who -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /api/<factory>/messages", 400, WEB, "post_message",
     "chat_data -> post_message; a message with no text is BAD_REQUEST in the handler itself"),
    ("POST /api/<factory>/messages", 401, WEB, "post_message",
     "dispatch -> chat_data -> post_message; sender_of finds no key and the handler itself answers UNAUTHORIZED"),
    ("POST /api/<factory>/messages", 403, WEB, "post_message",
     "chat_data -> post_message; the sender may not message this factory, FORBIDDEN in the handler itself"),
    ("POST /api/<factory>/messages", 404, SITE, "not_found",
     "the door's only 404 is web.rs not_found(), which answers through site::not_found"),
    ("POST /api/<factory>/messages", 429, WEB, "post_message",
     "post_message -> take_message refusing past MESSAGES_PER_HOUR is TOO_MANY_REQUESTS in post_message's own body"),
    ("POST /obeya/f/<factory>/file", 400, OBEYA, "obeya_file",
     "obeya_file answers BAD_REQUEST itself when rules::filing rejects the body"),
    ("POST /obeya/f/<factory>/file", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/file", 409, OBEYA, "file_target",
     "obeya_file -> file_target; releases not both made, or the epic not open, is refusal StatusCode::CONFLICT in file_target"),
    ("POST /obeya/f/<factory>/file", 422, WIZ, "refused",
     "obeya_file -> wizard_api::file -> refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/file", 502, OBEYA, "obeya_file",
     "obeya_file answers BAD_GATEWAY itself when the filed numbers cannot be read or the milestone place is refused"),
    ("POST /obeya/f/<factory>/file", 503, OBEYA, "obeya_file",
     "obeya_file answers SERVICE_UNAVAILABLE itself when the factory has no milestone sites"),
    ("POST /obeya/f/<factory>/queue", 400, OBEYA, "obeya_move",
     "obeya_move answers BAD_REQUEST itself when the body is not a queue move"),
    ("POST /obeya/f/<factory>/queue", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/queue", 409, OBEYA, "obeya_move",
     "obeya_move -> queue::apply refusing the move is error StatusCode::CONFLICT in obeya_move's own body"),
    ("POST /obeya/f/<factory>/queue", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/queue", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY"),
    ("POST /obeya/f/<factory>/queue", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /obeya/f/<factory>/releases/apply", 400, OBEYA, "obeya_apply",
     "obeya_apply answers BAD_REQUEST itself when the press names no plan"),
    ("POST /obeya/f/<factory>/releases/apply", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/releases/apply", 409, OBEYA, "obeya_apply",
     "obeya_apply answers CONFLICT itself when the board moved since the plan (PLAN_STALE)"),
    ("POST /obeya/f/<factory>/releases/apply", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/releases/apply", 502, OBEYA, "write_releases",
     "obeya_apply -> write_releases; a failed milestone write is refuse(StatusCode::BAD_GATEWAY in write_releases"),
    ("POST /obeya/f/<factory>/releases/apply", 503, OBEYA, "write_releases",
     "obeya_apply -> write_releases; no milestone sites is refuse(StatusCode::SERVICE_UNAVAILABLE in write_releases"),
    ("POST /obeya/f/<factory>/releases/move", 400, OBEYA, "obeya_place",
     "obeya_place answers BAD_REQUEST itself for a press without a pin, a to, a numeric at, or a named basis"),
    ("POST /obeya/f/<factory>/releases/move", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/releases/move", 409, OBEYA, "obeya_place",
     "obeya_place answers CONFLICT itself for a stale basis, a slot that is not open, or release::place refusing"),
    ("POST /obeya/f/<factory>/releases/move", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/releases/move", 502, OBEYA, "write_releases",
     "obeya_place -> write_releases; a failed milestone write is refuse(StatusCode::BAD_GATEWAY"),
    ("POST /obeya/f/<factory>/releases/move", 503, OBEYA, "write_releases",
     "obeya_place -> write_releases; no milestone sites is refuse(StatusCode::SERVICE_UNAVAILABLE"),
    ("POST /obeya/f/<factory>/releases/plan", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/releases/plan", 409, OBEYA, "plans",
     "obeya_plan -> plans; releases or queue not read yet is refusal StatusCode::CONFLICT in plans' own body"),
    ("POST /obeya/f/<factory>/releases/plan", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/releases/plan", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY"),
    ("POST /obeya/f/<factory>/releases/plan", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /obeya/f/<factory>/releases/prepare", 400, OBEYA, "release_press",
     "obeya_prepare -> release_press; a press naming no kind of release is refuse(StatusCode::BAD_REQUEST in release_press"),
    ("POST /obeya/f/<factory>/releases/prepare", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/releases/prepare", 409, OBEYA, "obeya_prepare",
     "obeya_prepare answers CONFLICT itself when the offer cannot be prepared or the pass refuses with Refused::Conflict"),
    ("POST /obeya/f/<factory>/releases/prepare", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/releases/prepare", 502, OBEYA, "release_failed",
     "obeya_prepare -> release_failed; a press GitHub failed is error(StatusCode::BAD_GATEWAY in release_failed"),
    ("POST /obeya/f/<factory>/releases/prepare", 503, OBEYA, "obeya_prepare",
     "obeya_prepare answers SERVICE_UNAVAILABLE itself with no milestone setup or sites"),
    ("POST /obeya/f/<factory>/releases/release", 400, OBEYA, "release_press",
     "obeya_release -> release_press; a press naming no kind of release is refuse(StatusCode::BAD_REQUEST in release_press"),
    ("POST /obeya/f/<factory>/releases/release", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/releases/release", 409, OBEYA, "obeya_release",
     "obeya_release answers CONFLICT itself when the offer is not prepared or the pass refuses with Refused::Conflict"),
    ("POST /obeya/f/<factory>/releases/release", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/releases/release", 502, OBEYA, "release_failed",
     "obeya_release -> release_failed; a press GitHub failed is error(StatusCode::BAD_GATEWAY in release_failed"),
    ("POST /obeya/f/<factory>/releases/release", 503, OBEYA, "obeya_release",
     "obeya_release answers SERVICE_UNAVAILABLE itself with no milestone setup or sites"),
    ("POST /obeya/f/<factory>/report", 400, WEB, "read_body_up_to",
     "obeya_report (web/debug_output.rs) reads its body through read_body_up_to, which answers BAD_REQUEST when the request cannot be read"),
    ("POST /obeya/f/<factory>/report", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/report", 409, WIZ, "refused",
     "the report door's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("POST /obeya/f/<factory>/report", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/report", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY (obeya_report's own refusals are in web/debug_output.rs)"),
    ("POST /obeya/f/<factory>/report", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /obeya/f/<factory>/ticket/<n>/act", 400, OBEYA, "obeya_act",
     "obeya_act answers BAD_REQUEST itself for a press of kind log, a body that is not an answer, or a body that is not a press"),
    ("POST /obeya/f/<factory>/ticket/<n>/act", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/ticket/<n>/act", 409, OBEYA, "obeya_act",
     "obeya_act answers CONFLICT itself for To the top before the first sync"),
    ("POST /obeya/f/<factory>/ticket/<n>/act", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/ticket/<n>/act", 502, WEB, "press_on",
     "obeya_act -> press_on; the issue read failing is refuse(StatusCode::BAD_GATEWAY in press_on"),
    ("POST /obeya/f/<factory>/ticket/<n>/act", 503, WEB, "answer_routed",
     "obeya_act -> obeya_answer -> answer_routed; a factory without the answer feature is refuse(StatusCode::SERVICE_UNAVAILABLE in answer_routed"),
    ("POST /obeya/f/<factory>/ticket/<n>/act", 504, WEB, "answer_on",
     "answer_routed -> answer_on; tehas answer with no answer in time is refuse(StatusCode::GATEWAY_TIMEOUT in answer_on"),
    ("POST /obeya/f/<factory>/ticket/<n>/change", 400, OBEYA, "object",
     "obeya_walk -> object; a body that is not a JSON object is refuse(StatusCode::BAD_REQUEST in object"),
    ("POST /obeya/f/<factory>/ticket/<n>/change", 403, WIZ, "target",
     "obeya_walk -> App::walk -> wizard_api::serve -> change -> target; a person who cannot read the repository is fail(403, in target"),
    ("POST /obeya/f/<factory>/ticket/<n>/change", 409, OBEYA, "unfrozen",
     "obeya_walk -> unfrozen; text frozen while the ticket or its epic is planned or built is refuse(StatusCode::CONFLICT in unfrozen"),
    ("POST /obeya/f/<factory>/ticket/<n>/change", 422, WIZ, "refused",
     "change -> save -> refused maps GitHub's Refused outcome on the edit to fail(422,"),
    ("POST /obeya/f/<factory>/ticket/<n>/change", 502, WIZ, "refused",
     "the door's presses reach refused, whose fallback arm answers BAD_GATEWAY"),
    ("POST /obeya/f/<factory>/ticket/<n>/change", 503, WIZ, "site_of",
     "change -> target -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /obeya/f/<factory>/ticket/<n>/comment", 400, OBEYA, "obeya_comment",
     "obeya_comment answers BAD_REQUEST itself for a press with no comment, nothing to post, or a text too long"),
    ("POST /obeya/f/<factory>/ticket/<n>/comment", 403, OBEYA, "obeya_reader",
     "obeya_factory -> obeya_reader; not-a-reader is refused FORBIDDEN in the read gate"),
    ("POST /obeya/f/<factory>/ticket/<n>/comment", 409, OBEYA, "obeya_comment",
     "obeya_comment's guard answering an open millwright ask it does not answer is json_answer(StatusCode::CONFLICT, ASK_WAITS) in the handler"),
    ("POST /obeya/f/<factory>/ticket/<n>/comment", 422, WIZ, "refused",
     "read gate obeya_reader -> triage -> standing; refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/ticket/<n>/comment", 502, OBEYA, "obeya_comment",
     "obeya_comment answers StatusCode::BAD_GATEWAY itself when the issue read for the ask fails"),
    ("POST /obeya/f/<factory>/ticket/<n>/comment", 503, WIZ, "site_of",
     "read gate triage -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /obeya/f/<factory>/ticket/<n>/text", 400, OBEYA, "obeya_text",
     "obeya_text answers BAD_REQUEST itself when the press holds nothing to add or rules::point_of refuses"),
    ("POST /obeya/f/<factory>/ticket/<n>/text", 403, WIZ, "target",
     "obeya_text -> wizard_api::append -> target; a person who cannot read the repository is fail(403, in target"),
    ("POST /obeya/f/<factory>/ticket/<n>/text", 409, OBEYA, "unfrozen",
     "obeya_text -> unfrozen; text frozen while the ticket or its epic is planned or built is refuse(StatusCode::CONFLICT in unfrozen"),
    ("POST /obeya/f/<factory>/ticket/<n>/text", 422, WIZ, "refused",
     "obeya_text -> wizard_api::append -> target -> seen -> refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/ticket/<n>/text", 502, OBEYA, "obeya_reader",
     "obeya_reader maps a triage error to StatusCode::BAD_GATEWAY"),
    ("POST /obeya/f/<factory>/ticket/<n>/text", 503, WIZ, "site_of",
     "append -> target -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /obeya/f/<factory>/ticket/<n>/withdraw", 400, OBEYA, "object",
     "obeya_walk -> object; a body that is not a JSON object is refuse(StatusCode::BAD_REQUEST in object"),
    ("POST /obeya/f/<factory>/ticket/<n>/withdraw", 403, WIZ, "target",
     "obeya_walk -> App::walk -> wizard_api::serve -> withdraw -> target; a person who cannot read the repository is fail(403, in target"),
    ("POST /obeya/f/<factory>/ticket/<n>/withdraw", 409, WIZ, "withdraw",
     "obeya_walk -> walk -> serve -> withdraw; the issue already closed is fail(409, in withdraw's own body"),
    ("POST /obeya/f/<factory>/ticket/<n>/withdraw", 422, WIZ, "refused",
     "withdraw -> ticket_port::press_as, whose Pressed::Failed goes to refused mapping GitHub's Refused outcome to fail(422,"),
    ("POST /obeya/f/<factory>/ticket/<n>/withdraw", 502, WIZ, "refused",
     "the door's presses reach refused, whose fallback arm answers BAD_GATEWAY"),
    ("POST /obeya/f/<factory>/ticket/<n>/withdraw", 503, WIZ, "site_of",
     "withdraw -> site_of; no site reaching GitHub for the factory answers fail(503,"),
    ("POST /obeya/take", 400, WEB, "take",
     "obeya_route -> take; a body that is not JSON, or without a code and a verifier, is BAD_REQUEST in take's own body"),
    ("POST /wizard/change", 400, WIZ, "change",
     "wizard_route -> serve -> change; a missing title or body, a title over one line or 256, or a body too long is fail(400, in change's own body"),
    ("POST /wizard/change", 401, WEB, "wizard_route",
     "dispatch -> wizard_route; a missing or wrong wizard key, or a dead session, is refused UNAUTHORIZED in wizard_route's own body"),
    ("POST /wizard/change", 403, WIZ, "target",
     "serve -> change -> target; a person who cannot read the repository is fail(403, in target's own body"),
    ("POST /wizard/change", 404, WIZ, "repo_of",
     "change -> target -> repo_of; a factory the wizard is not on for answers fail(404,"),
    ("POST /wizard/change", 409, WIZ, "change",
     "change answers fail(409, itself when the issue is closed or a cycle, blueprint turn or refresh runs on it"),
    ("POST /wizard/change", 422, WIZ, "refused",
     "change -> save -> refused maps GitHub's Refused outcome on the edit to fail(422,"),
    ("POST /wizard/change", 500, WIZ, "save",
     "save's own body answers the store that cannot note"),
    ("POST /wizard/change", 502, WIZ, "refused",
     "the door's presses reach refused, whose fallback arm answers BAD_GATEWAY"),
    ("POST /wizard/change", 503, WIZ, "site_of",
     "change -> target -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /wizard/file", 400, WIZ, "file",
     "wizard_route -> serve -> file; a missing field, a bad draft id, a bad title or a body too long is fail(400, in file's own body"),
    ("POST /wizard/file", 401, WEB, "wizard_route",
     "dispatch -> wizard_route; a missing or wrong wizard key, or a dead session, is refused UNAUTHORIZED in wizard_route's own body"),
    ("POST /wizard/file", 403, WIZ, "file",
     "file answers fail(403, itself when the person cannot open issues on the repository"),
    ("POST /wizard/file", 404, WIZ, "repo_of",
     "file -> repo_of; a factory the wizard is not on for answers fail(404,"),
    ("POST /wizard/file", 409, WIZ, "file",
     "file answers fail(409, PRESS_WAITS itself when a press may still be filing the draft"),
    ("POST /wizard/file", 422, WIZ, "refused",
     "file -> refused maps GitHub's Refused outcome on the filing to fail(422,"),
    ("POST /wizard/file", 500, WIZ, "file",
     "file answers fail(500, itself when the store cannot record the press"),
    ("POST /wizard/file", 502, WIZ, "file",
     "file answers fail(502, itself when GitHub's answer to the new issue cannot be read"),
    ("POST /wizard/file", 503, WIZ, "site_of",
     "file -> site_of; no site reaching GitHub for the factory answers fail(503,"),
    ("POST /wizard/take", 413, WEB, "read_body_up_to",
     "take -> read_body -> read_body_up_to; a body over BODY_MAX is refuse(StatusCode::PAYLOAD_TOO_LARGE"),
    ("POST /wizard/token", 403, WIZ, "refused",
     "wizard_route -> wizard_api::token -> standing; refused maps GitHub's Forbidden outcome to fail(403,"),
    ("POST /wizard/token", 409, WIZ, "refused",
     "the mint's standing reads reach refused, whose Conflict arm answers CONFLICT"),
    ("POST /wizard/token", 413, WEB, "read_body_up_to",
     "wizard_route reads the POST body through read_body -> read_body_up_to before token; over BODY_MAX is PAYLOAD_TOO_LARGE"),
    ("POST /wizard/token", 422, WIZ, "refused",
     "token -> standing -> refused maps GitHub's Refused outcome to fail(422,"),
    ("POST /wizard/token", 429, WIZ, "token",
     "the mint's own body answers the hour's ceiling in the gate token"),
    ("POST /wizard/token", 502, WIZ, "token",
     "the mint's own body answers a GitHub that gave no token in the gate token"),
    ("POST /wizard/token", 503, WIZ, "site_of",
     "token -> standing -> site_of; no site for the factory answers fail(503,"),
    ("POST /wizard/withdraw", 400, WIZ, "withdraw",
     "wizard_route -> serve -> withdraw; a reason that will not be one line is fail(400, in withdraw's own body"),
    ("POST /wizard/withdraw", 401, WEB, "wizard_route",
     "dispatch -> wizard_route; a missing or wrong wizard key, or a dead session, is refused UNAUTHORIZED in wizard_route's own body"),
    ("POST /wizard/withdraw", 403, WIZ, "target",
     "serve -> withdraw -> target; a person who cannot read the repository is fail(403, in target"),
    ("POST /wizard/withdraw", 404, WIZ, "repo_of",
     "withdraw -> target -> repo_of; a factory the wizard is not on for answers fail(404,"),
    ("POST /wizard/withdraw", 409, WIZ, "withdraw",
     "withdraw answers fail(409, itself when the issue is already closed"),
    ("POST /wizard/withdraw", 422, WIZ, "refused",
     "withdraw -> ticket_port::press_as, whose Pressed::Failed goes to refused mapping GitHub's Refused outcome to fail(422,"),
    ("POST /wizard/withdraw", 502, WIZ, "refused",
     "the door's presses reach refused, whose fallback arm answers BAD_GATEWAY"),
    ("POST /wizard/withdraw", 503, WIZ, "site_of",
     "withdraw -> site_of; no site reaching GitHub for the factory answers fail(503,"),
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

/// A raw string head may carry a byte or a char prefix: `br"a\"` holds
/// `a\`, it does not open a plain string whose `\"` swallows the
/// closing quote and everything after it. The code that follows such a
/// head still answers (#2231).
#[test]
fn a_prefixed_raw_string_head_opens_a_raw_string() {
    let byte = "fn keeper() {\n    let p = br\"a\\\";\n    StatusCode::FORBIDDEN\n}";
    assert!(
        says(&code_only(byte), "f.rs", 403),
        "a byte raw string with a backslash swallows no code",
    );
    let ch = "fn keeper() {\n    let c = cr\"a\\\";\n    StatusCode::FORBIDDEN\n}";
    assert!(
        says(&code_only(ch), "f.rs", 403),
        "a char raw string with a backslash swallows no code",
    );
    let tail = "fn keeper() {\n    let p = br\"a\\\";\n    ok()\n}";
    assert!(
        !says(&code_only(tail), "f.rs", 403),
        "a fault inside the raw string answers nothing, prefix or not",
    );
}

/// The wizard's number answers on its whole digits: `status:4220` says
/// no 422. The `fail(` side is already anchored by its comma (#2231).
#[test]
fn the_wizard_number_needs_a_boundary_after_its_digits() {
    let near = "fn keeper() {\n    let f = Fault { status: 4220, body: none() };\n}";
    assert!(
        !says(&code_only(near), "wizard_api.rs", 422),
        "status:4220 does not say 422",
    );
    let far = "fn keeper() {\n    let f = fail(4220, none());\n}";
    assert!(
        !says(&code_only(far), "wizard_api.rs", 422),
        "fail(4220, does not say 422",
    );
    let prefixed = "fn keeper() {\n    let s = keeper(http_status:422);\n}";
    assert!(
        !says(&code_only(prefixed), "wizard_api.rs", 422),
        "http_status:422 does not say 422",
    );
    let said = "fn keeper() {\n    let f = Fault { status: 422, body: none() };\n}";
    assert!(
        says(&code_only(said), "wizard_api.rs", 422),
        "status:422 still says 422",
    );
}

/// A borrowed gate must be called by the door itself: the token answers
/// only inside the owning function's own text. A call another function
/// makes, or one that stands only in a comment, borrows nothing.
#[test]
fn a_borrowed_gate_must_be_called_by_the_door_itself() {
    let text = "fn door() {\n    wizard_api::serve();\n    ok()\n}\n\
                fn stranger() {\n    wizard_api::serve();\n}\n\
                fn quiet() {\n    // wizard_api::serve\n    ok()\n}\n\
                fn serve() {\n    StatusCode::FORBIDDEN\n}";
    let shared = [("wizard_api::serve", "f.rs", "serve")];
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
    let keyed = [("GET /other", 403u16, "f.rs", "serve", "another door's pair")];
    assert!(
        !answer_of("GET /x", 403, &stranger, &keyed, &[], &mut files),
        "no other door's pair answers for this route",
    );
}

/// The `SHARED` list carries weight: each pair answers some documented
/// fault on its own, through the gate it names, where the owning text
/// and the `NAMED` table answer nothing without it. A pair that answers
/// no documented fault is decorative: take it out of the list, or give
/// the pair a door that needs it (#2231).
#[test]
fn every_shared_gate_carries_weight() {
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
    for (token, gate_file, gate) in SHARED.iter() {
        let load_bearing = ops.iter().any(|(route, op)| {
            owners.get(route).is_some_and(|own| {
                op.statuses
                    .iter()
                    .filter(|m| **m >= 400 && !AT_INTERFACE.contains(&(route.as_str(), **m)))
                    .any(|n| {
                        let through = own.iter().any(|(file, func)| {
                            fn_texts(&file_of(file), func)
                                .iter()
                                .any(|b| b.contains(token))
                                && answers(&file_of(gate_file), gate_file, gate, *n)
                        });
                        let without = answer_of(route, *n, own, &NAMED, &[], &mut file_of);
                        through && !without
                    })
            })
        });
        assert!(
            load_bearing,
            "the shared pair ({token}, {gate_file}, {gate}) answers no documented fault on its own: it is decorative",
        );
    }
}

/// The faults this test does not read because one hop stands in the
/// way: the wizard's and Obeya's POST doors and the messages door
/// answer 413 in the gate of `web.rs` that reads their body, a hop the
/// route reader cannot follow (#2197), and no text in the reader's
/// vocabulary can name it without becoming a second owner of the route
/// knowledge. Each pair is proven at the interface instead, by
/// `the_wizard_post_doors_answer_413_over_the_body_cap`
/// in `crates/workshop/tests/it/wizard_api.rs`,
/// `the_obeya_post_doors_answer_413_over_the_body_cap` in
/// `crates/workshop/tests/it/obeya_routes.rs`, and
/// `the_messages_door_answers_413_over_the_body_cap` in
/// `crates/workshop/tests/it/web.rs`, which post a body of the cap and
/// one byte to the running App. Listed by route and number: every other
/// fault of these doors still answers in the code here.
#[rustfmt::skip]
const AT_INTERFACE: [(&str, u16); 17] = [
    ("POST /wizard/change", 413),
    ("POST /wizard/file", 413),
    ("POST /wizard/withdraw", 413),
    // The chat's messages door reads its body in the same gate.
    ("POST /api/<factory>/messages", 413),
    // Obeya's twelve factory doors and the frame code's door. Their
    // bodies are read in the handlers behind `obeya_factory`, which the
    // table names as the routes' owner, so no text it reads can reach
    // the answer, and the named gate would only answer from the file's
    // other doors: decorative. The interface proof is the check.
    ("POST /obeya/f/<factory>/queue", 413),
    ("POST /obeya/f/<factory>/releases/apply", 413),
    ("POST /obeya/f/<factory>/releases/move", 413),
    ("POST /obeya/f/<factory>/releases/prepare", 413),
    ("POST /obeya/f/<factory>/releases/release", 413),
    ("POST /obeya/f/<factory>/report", 413),
    ("POST /obeya/f/<factory>/ticket/<n>/act", 413),
    ("POST /obeya/f/<factory>/ticket/<n>/change", 413),
    ("POST /obeya/f/<factory>/ticket/<n>/comment", 413),
    ("POST /obeya/f/<factory>/ticket/<n>/text", 413),
    ("POST /obeya/f/<factory>/ticket/<n>/withdraw", 413),
    ("POST /obeya/f/<factory>/file", 413),
    ("POST /obeya/take", 413),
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
            continue; // the routes no gated family answers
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

/// The other way: a fault the code nowhere says answers nothing at a
/// real door. These doors document none of the pinned statuses, and the
/// answer is no for each, so the check above turns red the day anyone
/// documents one of them. The pins read the document too: if a door
/// starts documenting a pinned status, that assertion fails first and
/// says to take the door out (#2232).
#[test]
fn an_invented_fault_answers_nothing_at_a_real_door() {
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
    for route in [
        "GET /host/bridge.json",
        "GET /host/ticket/<n>",
        "GET /host/obeya/ticket/<n>",
    ] {
        let own = owners
            .get(route)
            .unwrap_or_else(|| panic!("{route} has owners in the table"));
        let op = ops
            .get(route)
            .unwrap_or_else(|| panic!("{route} is an operation in the document"));
        for n in [409u16, 422, 503] {
            assert!(
                !op.statuses.contains(&n),
                "{route} documents {n}: this pin reads a real fault, take the door out",
            );
            assert!(
                !answer_of(route, n, own, &NAMED, &SHARED, &mut file_of),
                "{route} answers {n}, which none of its code says",
            );
        }
    }
}
