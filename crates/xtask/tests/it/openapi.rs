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
/// the rest of the doors with the tower's name.
fn says(text: &str, file: &str, n: u16) -> bool {
    if file.ends_with("wizard_api.rs") {
        text.contains(&format!("fail({n},")) || text.contains(&format!("status: {n}"))
    } else {
        match status_name(n) {
            Some(name) => text.contains(&format!("StatusCode::{name}")),
            None => text.contains(&format!("from_u16({n})")),
        }
    }
}

/// The text of `func`'s body, braces matched: a reading heuristic for
/// the file and name the table itself names.
fn fn_text<'a>(text: &'a str, func: &str) -> Option<&'a str> {
    // The name, then the signature: `(` of plain args or `<` of generics.
    let needle = format!("fn {func}");
    let mut from = 0;
    let at = loop {
        let found = text[from..].find(&needle)? + from;
        let next = text[found + needle.len()..].chars().next()?;
        if next == '(' || next == '<' {
            break found;
        }
        from = found + needle.len();
    };
    let open = at + text[at..].find('{')?;
    let mut depth = 0usize;
    for (i, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[open..open + i + 1]);
                }
            }
            _ => {}
        }
    }
    None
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

/// The answers a door borrows from a helper it calls: the token the
/// door's text names, the helper's file, and the helper function whose
/// text says the fault. Where the helper answers through a helper of
/// its own file, that pair is named in `NAMED` as well: nothing in the
/// check reads the code otherwise.
const SHARED: [(&str, &str, &str); 7] = [
    // The body-size gate every JSON door reads its body through: the
    // 413 past the cap and the 400 of a body that cannot be read.
    ("read_body(", WEB, "read_body_up_to"),
    // The wizard's API, which both gated families reach by calling it.
    // Each gate answers in this file itself or through `refused`, the
    // GitHub refusal, and the secret checks, all named in `NAMED`.
    ("wizard_api::serve", WIZ, "serve"),
    ("wizard_api::token", WIZ, "token"),
    ("wizard_api::who", WIZ, "who"),
    ("wizard_api::triage", WIZ, "triage"),
    ("wizard_api::point_refused", WIZ, "point_refused"),
    ("wizard_api::secret_refused", WIZ, "secret_refused"),
];

/// The pairs a file answers rather than its owning function: the answer
/// sits in a same-file helper the owner calls, so no function text of
/// the owner can hold the literal. The file-wide `says` answers a pair
/// only as listed here, and the list is the whole of its permission:
/// the per-function check of `answers` stays the rule. A pair the list
/// does not carry, with no function or named helper answering, fails
/// the test: that is the document naming a fault no code answers.
const NAMED: [(&str, &str, u16); 36] = [
    // The Obeya factory: every door passes the read-gate and the seats'
    // answers first, and those answer here with the tower's names.
    (OBEYA, "obeya_factory", 403),
    (OBEYA, "obeya_factory", 409),
    (OBEYA, "obeya_factory", 502),
    (OBEYA, "obeya_factory", 503),
    (OBEYA, "obeya_factory", 504),
    // The chat's answers share this file: the sender's door answers
    // through `post_message` and its helpers, the press through the
    // operator and the answer helpers, the ticket views through `ticket_view`.
    (WEB, "chat_data", 401),
    (WEB, "chat_data", 403),
    (WEB, "chat_data", 404),
    (WEB, "chat_data", 429),
    // The sign-in's table answers through its arms in this file.
    (WEB, "auth_router", 404),
    (WEB, "auth_router", 503),
    // The host bridge's door answers through the bridge's helpers here.
    (WEB, "factory_site", 404),
    // Obeya's seat doors answer through the same helpers as the
    // factory's, and the seats' own: the press, the answers, the console.
    (WEB, "obeya_route", 403),
    (WEB, "obeya_route", 404),
    (WEB, "obeya_route", 409),
    (WEB, "obeya_route", 502),
    (WEB, "obeya_route", 503),
    // The wizard's doors answer through the press and answer helpers
    // here, and the mint's ceiling an hour answers its 429 here.
    (WEB, "wizard_route", 403),
    (WEB, "wizard_route", 409),
    (WEB, "wizard_route", 502),
    (WEB, "wizard_route", 503),
    (WEB, "wizard_route", 429),
    // The wizard's API owns the family's answers: the doors it
    // dispatches answer 400, 409 and 500 in this file, and the
    // standing reads, the presses and the secret checks answer the rest
    // through `refused`, `refused_for_secret` and `secret_refused`.
    (WIZ, "serve", 400),
    (WIZ, "serve", 401),
    (WIZ, "serve", 403),
    (WIZ, "serve", 404),
    (WIZ, "serve", 409),
    (WIZ, "serve", 422),
    (WIZ, "serve", 500),
    (WIZ, "serve", 502),
    (WIZ, "serve", 503),
    // The wizard's gates, reached by name through `SHARED`: each answers
    // the 422 through the standing read's refusal, `refused`, in this file.
    (WIZ, "triage", 422),
    (WIZ, "who", 422),
    (WIZ, "token", 422),
    (WIZ, "point_refused", 422),
    (WIZ, "secret_refused", 422),
];

/// Does the file answer the fault for its owning function: in the
/// function's own text, or, where `NAMED` carries the pair, in the
/// file's text where a same-file helper holds the answer.
fn answers(text: &str, file: &str, func: &str, n: u16) -> bool {
    answers_named(text, file, func, n, &NAMED)
}

/// `answers` over a named list, so the red fixture below can hold the
/// list open and closed. The file-wide `says` fires on the named pair
/// alone: a fault standing elsewhere in the file answers nothing.
fn answers_named(text: &str, file: &str, func: &str, n: u16, named: &[(&str, &str, u16)]) -> bool {
    fn_text(text, func).is_some_and(|body| says(body, file, n))
        || named.contains(&(file, func, n)) && says(text, file, n)
}

/// The per-function check bites: a fault written in one function's text
/// answers that function alone, and the file-wide reading, the second
/// leg of `answers`, fires only on a pair the list carries. The
/// synthetic file stands where the real ones stand: `keeper` writes the
/// fault, `other` writes nothing of its own.
#[test]
fn a_fault_said_in_one_function_does_not_answer_for_another() {
    let text = "fn keeper() {\n    StatusCode::FORBIDDEN\n}\nfn other() {\n    ok()\n}";
    assert!(
        fn_text(text, "keeper").is_some_and(|b| says(b, "f.rs", 403)),
        "the fault stands in the keeper's text",
    );
    assert!(
        !fn_text(text, "other").is_some_and(|b| says(b, "f.rs", 403)),
        "the fault does not answer for the function that does not write it",
    );
    assert!(says(text, "f.rs", 403), "the file says the fault somewhere");
    assert!(
        !answers_named(text, "f.rs", "other", 403, &[]),
        "the file-wide reading stays silent until the pair is named",
    );
    assert!(
        !answers_named(text, "f.rs", "other", 403, &[("f.rs", "keeper", 403)]),
        "naming another function's pair does not answer for this one",
    );
    assert!(
        answers_named(text, "f.rs", "other", 403, &[("f.rs", "other", 403)]),
        "the named pair, and only it, answers file-wide",
    );
}

/// The faults this test does not read because one hop stands in the
/// way: the wizard's and Obeya's POST doors answer 413 in the gate of
/// `web.rs` that reads their body, a hop the route reader cannot follow
/// (#2197), and no text in the reader's vocabulary can name it without
/// becoming a second owner of the route knowledge. Each pair is proven
/// at the interface instead, by `the_wizard_post_doors_answer_413_over_the_body_cap`
/// in `crates/workshop/tests/it/wizard_api.rs` and
/// `the_obeya_post_doors_answer_413_over_the_body_cap` in
/// `crates/workshop/tests/it/obeya_routes.rs`, which post a body of the
/// cap and one byte to the running App. Listed by route and number:
/// every other fault of these doors still answers in the code here.
const AT_INTERFACE: [(&str, u16); 16] = [
    ("POST /wizard/change", 413),
    ("POST /wizard/file", 413),
    ("POST /wizard/withdraw", 413),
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
/// answers it: mapped through the table, the literal stands in the
/// function's own text, or in its file where `NAMED` carries the pair,
/// or in a named helper of `SHARED` the door reaches by calling it.
#[test]
fn the_documented_faults_answer_in_the_code() {
    let ops = doc_ops(&doc_text());
    let owners = route_owners();
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut file_of = |file: &str| {
        texts
            .entry(file.to_owned())
            .or_insert_with(|| std::fs::read_to_string(root().join(file)).unwrap())
            .clone()
    };
    let mut checked = 0;
    for (route, op) in &ops {
        let Some(own) = owners.get(route) else {
            continue; // the routes no gated family answers
        };
        for n in op.statuses.iter().filter(|n| **n >= 400) {
            if AT_INTERFACE.contains(&(route.as_str(), *n)) {
                continue; // proven at the interface, named above
            }
            let found = own.iter().any(|(file, func)| {
                let text = file_of(file);
                // A door may borrow a fault's answer from a helper it
                // calls: where its text names the token, the named
                // helper's own answer stands for the door's.
                answers(&text, file, func, *n)
                    || SHARED.iter().any(|(token, helper, called)| {
                        text.contains(token)
                            && answers(&file_of(helper), helper, called, *n)
                    })
            });
            assert!(
                found,
                "{route} documents {n}, which the answering code does not say",
            );
            checked += 1;
        }
    }
    assert!(checked > 40, "the faults checked: {checked}");
}
