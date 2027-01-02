//! The API stability test, in three rules (#2263). `api/surface-2.0.txt`
//! is the list industry 2.0 released, never written again; every name on
//! it is in the code or has its line in `api/surface-2.1-departures.txt`,
//! which names, by hand, each 2.0 name 2.1 removes and the issue that
//! removes it, or in `api/surface-2.3-departures.txt`, which names each
//! name of 2.2's list 2.3 removes (#3127), and every name of that list is
//! in the code or there; a name that stands without effect until 3.0 has
//! its line in `api/frozen-2.x.txt` and stays on the list; no departure is in the code; and the list of the line this
//! tree is on, `api/surface-2.3.txt` here, is what `cargo xtask surface`
//! writes. The test also fails when a name on
//! the surface is also in `retired.names`, and when an entry of the
//! generator's `NOT_PUBLIC` matches nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use xtask::surface::{
    FILE_2_1, FILE_2_2, FILE_2_3, FILE_2_4, FROZEN_2_X, NOT_PUBLIC, Surface, Why, file, frozen,
    generate, glob, names, released_minor, text, usage_commands, with_frozen,
};
use xtask::{root, sha256_hex};

use super::retired;

/// The list industry 2.0 released, kept as that release has it.
const FROZEN: &str = "api/surface-2.0.txt";

/// The SHA-256 of `api/surface-2.0.txt` as industry v2.0.2, the latest
/// 2.0.x release, has it. The file is never written again: a line taken out
/// or added by hand changes the hash, and a 2.0 name leaves only by its
/// line in the departures file.
const FROZEN_SHA256: &str = "10dc30746434540a37d04475ebd05093634545ea27d306ccd456f93a50bb57d8";

/// The 2.0 names 2.1 removes, each with its issue, written by hand.
const DEPARTURES: &str = "api/surface-2.1-departures.txt";

/// The names of 2.2's list 2.3 removes, each with its issue, written by
/// hand (#3127).
const DEPARTURES_2_3: &str = "api/surface-2.3-departures.txt";

/// Each departures file with the list whose names it takes out.
const LEFT: [(&str, &str); 2] = [(DEPARTURES, FROZEN), (DEPARTURES_2_3, FILE_2_2)];

/// The surface the code has, read once for every test here.
fn found() -> &'static Surface {
    static FOUND: OnceLock<Surface> = OnceLock::new();
    FOUND.get_or_init(|| generate(&root()).unwrap_or_else(|e| panic!("cargo xtask surface: {e}")))
}

/// The released minor of this tree, read once for every test here.
fn line() -> &'static String {
    static LINE: OnceLock<String> = OnceLock::new();
    LINE.get_or_init(|| {
        released_minor(&root()).unwrap_or_else(|e| panic!("cargo xtask surface: {e}"))
    })
}

/// The list of the line this tree is on, the file the tool writes.
fn listed_file() -> &'static str {
    static LISTED: OnceLock<&'static str> = OnceLock::new();
    LISTED.get_or_init(|| {
        file(line())
            .unwrap_or_else(|| panic!("the tool has no surface list for industry {}", line()))
    })
}

fn read(file: &str) -> String {
    std::fs::read_to_string(root().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn listed() -> String {
    read(listed_file())
}

/// A departures file's lines, each name with its issue: `<name>`, a tab,
/// `#<number>`. Lines that are empty or start with `#` are its words.
fn departures(file: &str, text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, issue)) = line.split_once('\t') else {
            return Err(format!("{file}:{}: no tab: {line:?}", n + 1));
        };
        let number = issue.strip_prefix('#').unwrap_or("");
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("{file}:{}: {issue:?} is no issue", n + 1));
        }
        if out.insert(name.to_owned(), issue.to_owned()).is_some() {
            return Err(format!("{file}:{}: {name} twice", n + 1));
        }
    }
    Ok(out)
}

fn departed(file: &str) -> BTreeMap<String, String> {
    departures(file, &read(file)).unwrap_or_else(|e| panic!("{e}"))
}

/// The names of `list` that are neither in the code nor in one of the
/// departures files `files`.
fn gone(list: &str, files: &[&str]) -> Vec<String> {
    let departed: BTreeSet<String> = files.iter().flat_map(|f| departed(f).into_keys()).collect();
    names(&read(list))
        .difference(&found().names)
        .filter(|n| !departed.contains(*n))
        .cloned()
        .collect()
}

/// The 2.0 list is the one 2.0 released, byte for byte: rule 1 holds
/// against it only while nobody edits it.
#[test]
fn the_2_0_list_is_as_released() {
    let bytes = std::fs::read(root().join(FROZEN)).unwrap_or_else(|e| panic!("{FROZEN}: {e}"));
    assert!(
        sha256_hex(&bytes) == FROZEN_SHA256,
        "{FROZEN} is not the list industry 2.0 released: it is never written \
         again; a 2.0 name 2.1 removes goes in {DEPARTURES} with its issue"
    );
}

/// Rule 1: every name 2.0 released is in the code, or 2.1 or 2.3 removes
/// it by a line in its departures file. Nothing else leaves the list.
#[test]
fn no_public_name_is_gone() {
    let gone = gone(FROZEN, &[DEPARTURES, DEPARTURES_2_3]);
    assert!(
        gone.is_empty(),
        "public names of 2.0 gone from the code, a breaking change:\n{}\n\
         A name whose code goes stands without effect until 3.0, by its line in \
         {FROZEN_2_X}. It leaves only in the next major release, or by its \
         line in {DEPARTURES_2_3} with the issue that removes it, as \
         docs/contract.md says; such a removal runs cargo xtask surface and \
         adds the name to retired.names",
        gone.join("\n")
    );
}

/// Rule 1 over 2.2's list: a name 2.2 has is in the code, or 2.3 removes
/// it by its line. A name 2.1 or 2.2 added is on no other list.
#[test]
fn no_public_name_of_2_2_is_gone() {
    let gone = gone(FILE_2_2, &[DEPARTURES_2_3]);
    assert!(
        gone.is_empty(),
        "public names of 2.2 gone from the code, with no line in \
         {DEPARTURES_2_3}:\n{}",
        gone.join("\n")
    );
}

/// Rule 2: a departure is gone from the code. A name listed as removed and
/// still found is a departure that did not happen, or one that came back.
#[test]
fn no_departure_is_in_the_code() {
    for (file, _) in LEFT {
        let back: Vec<String> = departed(file)
            .into_keys()
            .filter(|n| found().names.contains(n))
            .collect();
        assert!(
            back.is_empty(),
            "names in {file} that the code still has: {back:?}"
        );
    }
}

/// Each departure is a name of the list its file takes from: the file cannot list a name that
/// was never public, which would hide a removal of nothing.
#[test]
fn each_departure_is_a_released_name() {
    for (file, list) in LEFT {
        let held = names(&read(list));
        let stray: Vec<String> = departed(file)
            .into_keys()
            .filter(|n| !held.contains(n))
            .collect();
        assert!(
            stray.is_empty(),
            "names in {file} that {list} does not hold: {stray:?}"
        );
    }
}

/// The names 2.4 leaves without effect, each on 2.3's list and each with
/// words that say so. A line taken out makes the name one that is gone.
#[test]
fn each_name_without_effect_is_a_released_name_with_its_words() {
    let held = names(&read(FILE_2_3));
    let without = frozen(&read(FROZEN_2_X)).unwrap();
    for (name, words) in &without {
        assert!(held.contains(name), "{FROZEN_2_X}: {name} was never public");
        assert!(
            words.contains("from 2.") && words.ends_with("the name goes in 3.0"),
            "{FROZEN_2_X}: {name} says not since when and until when: {words:?}"
        );
    }
    let gone: Vec<&String> = held.difference(&found().names).collect();
    assert!(
        gone.is_empty(),
        "names of {FILE_2_3} that neither the code nor {FROZEN_2_X} has: {gone:?}"
    );
}

/// The form of the file of names without effect: no words, a name twice and
/// a name the code still has are refused.
#[test]
fn a_name_without_effect_needs_its_words_and_leaves_the_code() {
    let mut all: BTreeSet<String> = ["command industry x".to_owned()].into();
    with_frozen(&mut all, "# words\n\nflag industry x --y\tdoes nothing\n").unwrap();
    assert!(all.contains("flag industry x --y"));
    for bad in [
        "flag industry x --z\n",
        "flag industry x --z\t\n",
        "\tdoes nothing\n",
        "flag industry x --z\ta\nflag industry x --z\tb\n",
        "command industry x\tdoes nothing\n",
    ] {
        assert!(with_frozen(&mut all, bad).is_err(), "{bad:?} taken");
    }
}

/// The departures file's own form: a line with no tab, an issue that is
/// not `#<number>`, or a name written twice is refused, not skipped.
#[test]
fn a_departure_line_needs_its_tab_and_its_issue() {
    assert_eq!(
        departures(DEPARTURES, "# words\n\nsection industry.toml [x]\t#12\n")
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        [("section industry.toml [x]".to_owned(), "#12".to_owned())]
    );
    for bad in [
        "section industry.toml [x] #12\n",
        "section industry.toml [x]\t12\n",
        "section industry.toml [x]\t#\n",
        "section industry.toml [x]\t#1\nsection industry.toml [x]\t#2\n",
    ] {
        assert!(departures(DEPARTURES, bad).is_err(), "{bad:?} taken");
    }
}

/// Rule 3, below: the line's list is what the generator writes.
#[test]
fn the_list_is_what_the_generator_writes() {
    assert!(
        listed() == text(line(), &found().names),
        "{} is stale: run cargo xtask surface",
        listed_file()
    );
}

/// The line the tree names decides the file the tool writes, and each
/// released line keeps its own list: a tree on a line with none stops
/// rather than write a list no law reads.
#[test]
fn the_tree_names_the_list_the_tool_writes() {
    assert_eq!(line(), "2.4", "this tree is on the 2.4 line");
    assert_eq!(listed_file(), FILE_2_4);
    assert_eq!(file("2.1"), Some(FILE_2_1));
    assert_eq!(file("2.2"), Some(FILE_2_2));
    assert_eq!(file("2.3"), Some(FILE_2_3));
    assert_eq!(file("2.4"), Some(FILE_2_4));
    assert_eq!(file("3.0"), None, "no list for a line it does not know");
}

/// A manifest that names no version, or one that is malformed, stops the
/// tool rather than have it write a list the tree did not name.
#[test]
fn a_manifest_without_a_version_stops_the_tool() {
    for (body, want) in [
        (
            "[package]\nname = \"industry\"\nversion = \"2.1.0\"\n",
            Ok("2.1"),
        ),
        (
            "[package]\nname = \"industry\"\nversion = \"2.2.0-alpha.8\"\n",
            Ok("2.2"),
        ),
        (
            "[package]\nname = \"industry\"\nversion = \"10.3.1-rc.2\"\n",
            Ok("10.3"),
        ),
        ("[package]\nname = \"industry\"\n", Err(())),
        ("[package]\nversion = \"2.2\"\n", Err(())),
        ("[package]\nversion = \"x.y.z\"\n", Err(())),
    ] {
        let dir = testing::TestDir::new("xtask-surface-minor");
        std::fs::create_dir_all(dir.join("crates/industry")).unwrap();
        std::fs::write(dir.join("crates/industry/Cargo.toml"), body).unwrap();
        let got = released_minor(&dir);
        match want {
            Ok(minor) => assert_eq!(got.unwrap(), minor, "{body:?}"),
            Err(()) => assert!(got.is_err(), "{body:?} taken"),
        }
    }
}

/// The header describes the line the file lists, and keeps naming the
/// tool that writes the file and the law that checks it.
#[test]
fn the_header_names_its_line_its_tool_and_its_law() {
    let one: BTreeSet<String> = ["command industry".to_owned()].into_iter().collect();
    let made = text("2.2", &one);
    assert!(
        made.starts_with("# The public surface of industry 2.2: one name per line"),
        "{made}"
    );
    assert!(
        made.contains("cargo xtask surface"),
        "the tool is not named: {made}"
    );
    assert!(
        made.contains("api/surface-2.1-departures.txt"),
        "the law is not named: {made}"
    );
    assert!(made.ends_with("command industry\n"), "{made}");
    assert!(!made.contains(DEPARTURES_2_3), "2.2 has none: {made}");
    assert!(text("2.3", &one).contains(DEPARTURES_2_3));
    // The 2.1 line's header is unchanged: its file stands as 2.1 wrote it.
    let first = read(FILE_2_1).lines().next().unwrap_or_default().to_owned();
    assert_eq!(
        first,
        "# The public surface of industry 2.1: one name per line, its kind first."
    );
}

#[test]
fn each_name_left_out_is_one_the_code_has() {
    assert!(
        found().unused.is_empty(),
        "NOT_PUBLIC entries that match no name; take them out: {:?}",
        found().unused
    );
}

#[test]
fn no_name_is_both_public_and_retired() {
    let list =
        retired::parse(&std::fs::read_to_string(root().join("retired.names")).unwrap()).unwrap();
    let both: Vec<String> = found()
        .names
        .iter()
        .flat_map(|n| {
            list.iter()
                .filter(|r| r.pattern.matches(n))
                .map(move |r| format!("{n} (retired by {}: {})", r.by, r.pattern.text()))
        })
        .collect();
    assert!(
        both.is_empty(),
        "names on the surface and in retired.names:\n{}",
        both.join("\n")
    );
}

#[test]
fn the_list_holds_every_kind() {
    let kinds: BTreeSet<&str> = found()
        .names
        .iter()
        .filter_map(|n| n.split(' ').next())
        .collect();
    for k in [
        "bridge-menu-item",
        "command",
        "exit",
        "factory-api",
        "feature-word",
        "field",
        "file",
        "flag",
        "gateway-content-type",
        "gateway-header",
        "gateway-passthrough",
        "gateway-route",
        "gateway-status",
        "header",
        "label",
        "marker",
        "marker-action",
        "milestone-adjective",
        "milestone-animal",
        "milestone-title",
        "release-tracker",
        "route",
        "secret",
        "section",
        "sends",
        "setting",
        "value",
    ] {
        assert!(kinds.contains(k), "no {k} on the surface");
    }
}

/// The `gateway-passthrough` line stands only while a relayed sample pins
/// it: a samples directory with none left stops the generator, and one
/// puts the line back.
#[test]
fn the_pass_through_needs_a_relayed_sample() {
    let code = xtask::surface::Code::load(
        &root(),
        &[
            xtask::surface::PROXY,
            xtask::surface::PROXY_RELAY,
            "crates/gateway/src/limit.rs",
        ],
    )
    .unwrap();
    let dir = testing::TestDir::new("xtask-surface-passthrough");
    let samples = dir.join(xtask::surface::GATEWAY_SAMPLES);
    std::fs::create_dir_all(&samples).unwrap();
    std::fs::write(samples.join("README.md"), "# samples\n").unwrap();

    let err = xtask::surface::gateway(&code, &dir, &mut BTreeSet::new()).unwrap_err();
    assert!(err.contains("no relayed sample"), "{err}");

    std::fs::write(samples.join("gateway.503.relayed.json"), "{}\n").unwrap();
    let mut all = BTreeSet::new();
    xtask::surface::gateway(&code, &dir, &mut all).unwrap();
    assert!(
        all.contains("gateway-passthrough model-status"),
        "{all:?} holds no pass-through line"
    );
}

/// The surface `gateway` gives for an `h_forward` with this body, over
/// a table with both #2091 layers wired.
fn authorization_surface(body: &str) -> BTreeSet<String> {
    route_surface(body, WIRED)
}

/// The table as the gateway writes it (#2091): the bound's layer, then
/// the gate's last so it reads first, each added over the arm as a
/// `route_layer` method call, then the problem-shape fallback.
const WIRED: &str = "let _ = Router::new()\n        .route_layer(middleware::from_fn(limit::layer))\n        \
                    .route_layer(middleware::from_fn_with_state(gw, h_gate));\n    ";

/// The surface `gateway` gives for this caller check over a
/// `static_router` with this body.
fn route_surface(body: &str, router: &str) -> BTreeSet<String> {
    let dir = testing::TestDir::new("xtask-surface-authorization");
    let proxy = dir.join(xtask::surface::PROXY);
    std::fs::create_dir_all(proxy.parent().unwrap()).unwrap();
    let samples = dir.join(xtask::surface::GATEWAY_SAMPLES);
    std::fs::create_dir_all(&samples).unwrap();
    std::fs::write(samples.join("gateway.503.relayed.json"), "{}\n").unwrap();
    // The route's answers stay in `h_forward`; the caller-key check sits
    // in `route_of`, the gate's read of #2091, and carries the variants.
    std::fs::write(
        &proxy,
        format!(
            r#"fn split(path: &str) -> Option<(&str, &str)> {{
    let _ = "v1/";
    None
}}
fn refuse() {{
    let _ = "application/json";
}}
fn static_router() {{
    {router}refuse_problem();
}}
async fn h_forward(gw: Gateway, req: Request) -> Response {{
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {{
        return refuse(StatusCode::OK, "ok");
    }}
    refuse(StatusCode::BAD_REQUEST, "none")
}}
fn route_of(gw: Gateway, path: &str, headers: &HeaderMap) -> Response {{
{body}}}"#
        ),
    )
    .unwrap();
    let relay = dir.join(xtask::surface::PROXY_RELAY);
    std::fs::create_dir_all(relay.parent().unwrap()).unwrap();
    std::fs::write(
        relay,
        "// the relay fixture: no status the gateway does not answer\n",
    )
    .unwrap();
    let limit = dir.join("crates/gateway/src/limit.rs");
    std::fs::create_dir_all(limit.parent().unwrap()).unwrap();
    std::fs::write(
        limit,
        "// the limit fixture: no status the gateway does not answer\n",
    )
    .unwrap();
    let code = xtask::surface::Code::load(
        &dir,
        &[
            xtask::surface::PROXY,
            xtask::surface::PROXY_RELAY,
            "crates/gateway/src/limit.rs",
        ],
    )
    .unwrap();
    let mut all = BTreeSet::new();
    xtask::surface::gateway(&code, &dir, &mut all).unwrap();
    assert!(
        all.contains("gateway-passthrough model-status"),
        "{all:?} holds no pass-through line"
    );
    all
}

// The `gateway-header authorization` line stands on the caller-key
// check, not on names: `site::bearer` reads the key and `config.caller`
// looks the caller up, the lookup hung off the read's own `and_then` in
// the scrutinee of one match whose failure arm returns the check's 401
// answer, and every arm that yields the caller does so under a guard
// comparing the bound caller's pool with the request pool's name; the
// handler uses the caller. The pool's server-key call shares the name
// `bearer`; a lookup on another receiver is not the pool's; a lookup
// not tied to the read never asks about the read key, nor does one
// whose closure drops the key it was handed; a lookup whose result goes
// nowhere guards nothing; a refusal that is not the check's own answer
// answers nothing; any unguarded accepting arm accepts another pool's
// key, and a guard on other names than the bound caller and the request
// pool guards nothing; a refusal that only a nested `if` returns answers
// the branch, not the arm, and where the gate binds `pool` it binds it
// once, its initializer the pools lookup, for a shadowed or foreign
// `pool` leaves the guard comparing fields of a value the source cannot
// name. Each absent case below keeps the names and drops one tie of the
// check.

/// The pool's server-key call alone: `bearer` is called and no caller
/// is looked up, so the header is not on the surface.
#[test]
fn the_authorization_entry_goes_without_a_caller_lookup() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
        for server in &servers {
            let Ok(key) = bearer(server) else {
                return refuse(StatusCode::BAD_GATEWAY, "no token");
            };
            let _ = key;
        }
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} on a handler with no caller lookup: {all:?}"
    );
}

/// The check as the proxy writes it: the key read and the lookup
/// together, the refusal the check gives, and the result used.
/// The caller check as the surface accepts it: the key read, the lookup
/// hung off its `and_then`, the guarded arm and the check's own 401.
const CALLER_CHECK: &str = r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#;

#[test]
fn the_authorization_entry_needs_the_caller_check() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(CALLER_CHECK);
    assert!(
        all.contains(entry),
        "{entry} missing with the caller check: {all:?}"
    );
}

// The line stands on the table's wiring too (#2208): with the caller
// check whole, a table that no longer puts one of the #2091 layers over
// the arm leaves the check to the handler alone, and the line goes.

/// The gate's layer off the table: `h_gate` stays a name the handler
/// calls, but the gate no longer reads the call.
#[test]
fn the_authorization_entry_goes_without_the_gate_layer_on_the_table() {
    let entry = "gateway-header authorization";
    let all = route_surface(
        CALLER_CHECK,
        "let _ = Router::new().route_layer(middleware::from_fn(limit::layer));\n    ",
    );
    assert!(
        !all.contains(entry),
        "{entry} with the gate off the table: {all:?}"
    );
}

/// The bound's layer off the table: the same proof the other way.
#[test]
fn the_authorization_entry_goes_without_the_limit_layer_on_the_table() {
    let entry = "gateway-header authorization";
    let all = route_surface(
        CALLER_CHECK,
        "let _ = Router::new().route_layer(middleware::from_fn_with_state(gw, h_gate));\n    ",
    );
    assert!(
        !all.contains(entry),
        "{entry} with the bound off the table: {all:?}"
    );
}

/// Both names are there and neither is on the route: the bound's layer
/// rides a `.layer` argument and the gate's name is a handler, so they
/// meet the check only in the receiver chain of the last `route_layer`
/// call, which adds no layer over the arm (#2219).
#[test]
fn the_authorization_entry_goes_for_layers_named_off_the_route() {
    let entry = "gateway-header authorization";
    let all = route_surface(
        CALLER_CHECK,
        "let _ = Router::new()\n        .layer(middleware::from_fn(limit::layer))\n        \
         .route(\"/x\", axum::routing::get(h_gate))\n        \
         .route_layer(middleware::from_fn(plain));\n    ",
    );
    assert!(
        !all.contains(entry),
        "{entry} with both layers off the route: {all:?}"
    );
}

/// The server-key call `bearer` stands in for the key read: the name
/// is there, the reader's `site::bearer` is not.
#[test]
fn the_authorization_entry_goes_without_the_site_bearer_read() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match token(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            for server in &servers {
                let Ok(key) = bearer(server) else {
                    return refuse(StatusCode::BAD_GATEWAY, "no token");
                };
                let _ = key;
            }
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} with no site::bearer read: {all:?}"
    );
}

/// The lookup on a receiver that is not the pool config: the key is
/// read and a call named `caller` happens, but not on the config.
#[test]
fn the_authorization_entry_goes_with_the_lookup_off_the_config() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| db.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} with the lookup off the config: {all:?}"
    );
}

/// A lookup whose result goes nowhere and a refusal on its own: the
/// names are all spoken and nothing guards the forward.
#[test]
fn the_authorization_entry_goes_with_the_result_dropped() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let _ = site::bearer(req.headers()).and_then(|k| gw.config.caller(k));
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} on a dropped lookup result: {all:?}"
    );
}

/// The check is there and the forward goes, so its answer is gone:
/// a refusal on another status and words is not the check's answer.
#[test]
fn the_authorization_entry_goes_without_the_check_s_answer() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::FORBIDDEN, "key not for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} with the 401 answer gone: {all:?}"
    );
}

/// The lookup is the check's and the answer is too, but no bearer
/// read of the request headers is part of it.
#[test]
fn the_authorization_entry_goes_without_a_bearer_read() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match query_key(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(!all.contains(entry), "{entry} with no bearer read: {all:?}");
}

/// The read, the lookup and the answer are the check's, but the arm
/// that yields the caller has no pool guard: another pool's key would
/// be accepted, so the header must not stand on this handler.
#[test]
fn the_authorization_entry_goes_without_the_pool_guard() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} with the accepting arm's pool guard gone: {all:?}"
    );
}

/// The lookup is not tied to the key read: the caller is looked up
/// from a constant key and `.and`-ed onto the read, so the read key
/// never reaches the lookup and another caller would be accepted.
#[test]
fn the_authorization_entry_goes_with_the_lookup_off_the_key() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and(gw.config.caller("k"))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} with the lookup off the key read: {all:?}"
    );
}

/// One guarded accepting arm is not enough: a second arm without the
/// guard accepts another pool's key before the refusal is reached, so
/// the header must not stand on this handler.
#[test]
fn the_authorization_entry_goes_with_an_unguarded_accepting_arm_too() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                Some(c) => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} with an unguarded accepting arm beside the guarded one: {all:?}"
    );
}

/// The closure takes the read's key but drops it: the lookup runs on a
/// constant, so the read key never reaches the caller and another
/// caller would be accepted.
#[test]
fn the_authorization_entry_goes_when_the_closure_drops_the_key() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|_k| gw.config.caller("x"))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the closure drops the key: {all:?}"
    );
}

/// The guard compares some other value's pool, not the caller bound by
/// the arm: the accepted caller itself goes unchecked.
#[test]
fn the_authorization_entry_goes_when_the_pool_side_is_not_the_bound_caller() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if other.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool side is not the bound caller: {all:?}"
    );
}

/// The guard compares the caller's pool with some other value's name,
/// not the request pool's: the request's pool goes unchecked.
#[test]
fn the_authorization_entry_goes_when_the_name_side_is_not_the_request_pool() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == other.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the name side is not the request pool: {all:?}"
    );
}

/// An accepting arm that returns the check's refusal only inside an `if`
/// still accepts another pool's key on every path that skips the `if`:
/// the arm is not the check's refusal arm, so it needs the guard too. A
/// reader that searches the whole arm body for the refusal lets it stand
/// unguarded.
#[test]
fn the_authorization_entry_goes_when_the_refusal_is_hidden_in_an_if() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                Some(c) => {
                    if req.has_marker() {
                        return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                    }
                    c.clone()
                }
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when an unguarded accepting arm hides the refusal in an if: {all:?}"
    );
}

/// The guard compares the caller's pool with `pool.name`, so whatever
/// `route_of` binds to `pool` decides what the guard means. A `pool`
/// bound by a plain `let` from another value makes the comparison
/// unknowable: the guarded arm may accept another pool's key. The
/// cheaper pin the reader can make is the binding itself: one binding of
/// `pool` in the gate, its initializer the pools lookup.
#[test]
fn the_authorization_entry_goes_when_the_pool_is_a_plain_let() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let pool = gw.label();
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool is a plain let from another value: {all:?}"
    );
}

/// A second binding shadows the lookup's `pool`: past it the guard
/// compares against a different value, so the caller check above no
/// longer stands on the guard. A shadowed `pool` is as unknowable as one
/// bound from another value.
#[test]
fn the_authorization_entry_goes_when_the_pool_is_bound_twice() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    let pool = gw.fallback();
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool is bound twice: {all:?}"
    );
}

/// The proxy's own gate shape: the guard's `pool` is the one binding
/// the pools lookup gives, the refusal is the arm's own top-level
/// answer, and the check stands.
#[test]
fn the_authorization_entry_stands_with_the_pool_bound_once_by_the_pools_lookup() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        all.contains(entry),
        "{entry} missing with the pool bound once by the pools lookup: {all:?}"
    );
}

/// A `mut pool` reassigned after the lookup replaces the guarded value:
/// the reassignment is not a binding, so a reader that only counts
/// bindings still sees one pool and lets a foreign pool keep the header
/// line (#2221).
#[test]
fn the_authorization_entry_goes_when_the_pool_is_reassigned_after_the_lookup() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(mut pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    pool = gw.fallback();
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool is reassigned after the lookup: {all:?}"
    );
}

/// A `.get` on any receiver ending in `pools` is not the pools lookup:
/// `gw.other_cfg.pools` is another map, so the guard's request-pool side
/// compares a value the gate never read from its own pools (#2221).
#[test]
fn the_authorization_entry_goes_when_the_pool_is_read_from_another_pools() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(pool) = gw.other_cfg.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool is read from another pools: {all:?}"
    );
}

/// A `.get` with a constant key is not the lookup by the name the
/// request gave: `pools.get("default")` answers for a pool the caller
/// never named, so the guard stands on the wrong pool (#2221).
#[test]
fn the_authorization_entry_goes_when_the_pools_lookup_key_is_not_the_named_pool() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(pool) = gw.config.pools.get("default") else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pools lookup key is not the named pool: {all:?}"
    );
}

/// A reassignment through a parenthesized place, `(pool) = x`, replaces
/// what the one binding looked up just as a plain one does. The place is
/// still the name `pool`, only wrapped (#2228).
#[test]
fn the_authorization_entry_goes_when_the_pool_is_assigned_in_parentheses() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(mut pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    (pool) = gw.fallback();
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool is assigned in parentheses: {all:?}"
    );
}

/// A call that writes through a mutable borrow replaces what the one
/// binding looked up: `mem::replace(&mut pool, x)` puts another value in
/// `pool`, so the guard stands on a name the source no longer reads from
/// the pools map (#2228).
#[test]
fn the_authorization_entry_goes_when_the_pool_is_replaced_by_a_call() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(mut pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    mem::replace(&mut pool, gw.fallback());
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool is replaced by a call: {all:?}"
    );
}

/// `mem::swap(&mut pool, &mut other)` writes through a mutable borrow of
/// the same name, so it replaces the binding like an assignment (#2228).
#[test]
fn the_authorization_entry_goes_when_the_pool_is_swapped_by_a_call() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(mut pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    let mut other = gw.fallback();
    mem::swap(&mut pool, &mut other);
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool is swapped by a call: {all:?}"
    );
}

/// `mem::swap` writes either place, so the pool in the SECOND argument
/// is written just as in the first (#2236).
#[test]
fn the_authorization_entry_goes_when_the_pool_is_swapped_in_second_place() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(mut pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    let mut other = gw.fallback();
    mem::swap(&mut other, &mut pool);
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when the pool is swapped in second place: {all:?}"
    );
}

/// The mirror case: `mem::replace(&mut other, pool)` writes another
/// place and only READS pool, so the pin must keep the line (#2236).
#[test]
fn the_authorization_entry_stands_when_the_replace_target_is_another() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(mut pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    let mut other = gw.fallback();
    mem::replace(&mut other, pool);
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        all.contains(entry),
        "{entry} missing when replace only reads the pool: {all:?}"
    );
}

/// An arm whose body carries a value-bearing labelled `break` before
/// its top-level refusal forwards a caller out of the arm: the refusal
/// is not the arm's own answer on that path, so the arm is an accepting
/// arm without the guard. A reader that only looks for the return lets
/// it stand (#2221).
#[test]
fn the_authorization_entry_goes_when_the_refusal_arm_forwards_first() {
    let entry = "gateway-header authorization";
    let all = authorization_surface(
        r#"    let Some(pool) = gw.config.pools.get(pool_name) else {
        return refuse(StatusCode::NOT_FOUND, "no such pool");
    };
    let method = req.method().clone();
    let rest = "models";
    if method == Method::GET && rest == "models" {
            let caller = match site::bearer(req.headers())
                .and_then(|k| gw.config.caller(k))
            {
                Some(c) if c.pool == pool.name => c.clone(),
                Some(c) => 'l: {
                    if req.has_marker() {
                        break 'l c.clone();
                    }
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                },
                _ => {
                    return refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool");
                }
            };
            gw.record(&caller, "models");
        return refuse(StatusCode::OK, "ok");
    }
    refuse(StatusCode::UNAUTHORIZED, "no valid key for this pool")
"#,
    );
    assert!(
        !all.contains(entry),
        "{entry} when a refusal arm forwards through a labelled break: {all:?}"
    );
}

#[test]
fn a_usage_text_names_its_commands_and_flags() {
    let text = "usage: tool loop --repo DIR [--once]
       tool factory drain|stop <project> --repo DIR [--reason TEXT]
       tool pool set <name> --repo DIR
                [--tokens-per-day N | --no-budget]
       tool init [--preseed FILE] | --dump
       tool fleet unlock [--force] INDUSTRY | status INDUSTRY

  loop     the description, with --not-a-flag
";
    let found = usage_commands("tool", text);
    let flags = |c: &str| -> Vec<&str> { found[c].iter().map(String::as_str).collect() };
    assert_eq!(
        found.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "tool factory",
            "tool factory drain",
            "tool factory stop",
            "tool fleet",
            "tool fleet status",
            "tool fleet unlock",
            "tool init",
            "tool loop",
            "tool pool",
            "tool pool set",
        ]
    );
    assert_eq!(flags("tool loop"), ["--once", "--repo"]);
    assert_eq!(flags("tool factory stop"), ["--reason", "--repo"]);
    assert_eq!(
        flags("tool pool set"),
        ["--no-budget", "--repo", "--tokens-per-day"]
    );
    assert_eq!(flags("tool init"), ["--dump", "--preseed"]);
    assert_eq!(flags("tool fleet unlock"), ["--force"]);
    assert!(flags("tool fleet status").is_empty());
    assert!(flags("tool factory").is_empty());
}

#[test]
fn a_star_matches_any_text() {
    assert!(glob(
        "*[foreman*",
        "section industry.toml [foreman.senders.<name>]"
    ));
    assert!(glob(
        "setting industry.toml [disk] pause_*",
        "setting industry.toml [disk] pause_undo"
    ));
    assert!(!glob(
        "setting industry.toml [disk] pause_*",
        "setting industry.toml [disk] hold_undo"
    ));
    assert!(glob("secret A", "secret A"));
    assert!(!glob("secret A", "secret AB"));
    assert!(glob("a*b*c", "a-b-c"));
    assert!(!glob("a*b*c", "a-c-b"));
    assert!(!glob("ab*ba", "aba"));
}

#[test]
fn a_template_is_filled_from_consts_and_names() {
    use xtask::surface::fill;
    let consts = [("MARK".to_owned(), "<!-- x".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(
        fill(
            "{MARK} by={by} on={} -->",
            &consts,
            &[("by", "<login>"), ("", "<n>")]
        )
        .unwrap(),
        "<!-- x by=<login> on=<n> -->"
    );
    assert_eq!(fill("{{}} {}", &consts, &[("", "v")]).unwrap(), "{} v");
    assert!(fill("{nobody}", &consts, &[]).is_err());
}

#[test]
fn routes_are_read_from_each_shape_a_handler_writes() {
    let dir = testing::TestDir::new("xtask-surface");
    std::fs::write(
        dir.join("web.rs"),
        r#"
fn serve(method: &Method, path: &str, parts: &[&str], get: bool) {
    if method == Method::POST && path == "/x/take" {}
    match (method, path) {
        (&Method::GET, "/x/who") => {}
        (&Method::POST, "/x/a" | "/x/b") => {}
        _ => {}
    }
    match (method, parts) {
        (&Method::GET, ["ticket", n, "entry", id]) => {}
        (_, ["api", f, rest]) => {}
        _ => {}
    }
    match parts {
        ["f", project] if get => {}
        _ => {}
    }
    let cluster = path == "cluster";
}
"#,
    )
    .unwrap();
    let code = xtask::surface::Code::load(&dir, &["web.rs"]).unwrap();
    let found = xtask::surface::routes(&code, "web.rs", "serve", "/p/").unwrap();
    assert_eq!(
        found.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "ANY /p/api/<factory>/<rest>",
            "ANY /p/cluster",
            "GET /p/f/<project>",
            "GET /p/ticket/<n>/entry/<id>",
            "GET /x/who",
            "POST /x/a",
            "POST /x/b",
            "POST /x/take",
        ]
    );
}

/// The error of reading `body`, a one-function file, as its routes.
fn route_read_err(body: &str) -> String {
    let dir = testing::TestDir::new("xtask-surface-unreadable");
    std::fs::write(dir.join("web.rs"), body).unwrap();
    let code = xtask::surface::Code::load(&dir, &["web.rs"]).unwrap();
    xtask::surface::routes(&code, "web.rs", "serve", "/")
        .err()
        .unwrap_or_else(|| panic!("read what it must not: {body}"))
}

/// A `.route` registration the reader cannot read stops it with the file
/// and the line named, rather than dropping its route without a word.
#[test]
fn an_unreadable_route_registration_stops_the_reader_naming_the_line() {
    for (src, why) in [
        (
            "fn serve() {\n    router.route(other::P, get(h));\n}\n",
            "its path is not a literal or a const of this file naming it",
        ),
        (
            "fn serve() {\n    router.route(NOT_A_PATH, get(h));\n}\n",
            "its path is not a literal or a const of this file naming it",
        ),
        (
            "fn serve() {\n    router.route(\"/x\", get(h).post(h2));\n}\n",
            "its handler is not get(), post() or any()",
        ),
        (
            "fn serve() {\n    router.route(\"/x\", other(h));\n}\n",
            "its handler is not get(), post() or any()",
        ),
        (
            "fn serve() {\n    router.route(\"/x\");\n}\n",
            "its arguments are not the path and the handler",
        ),
    ] {
        let err = route_read_err(src);
        assert_eq!(
            err,
            format!("web.rs:2: serve cannot read .route: {why}"),
            "{src}"
        );
    }
    for what in ["nest", "route_service"] {
        let src = format!("fn serve() {{\n    router.{what}(\"/x\", inner);\n}}\n");
        let err = route_read_err(&src);
        assert_eq!(
            err,
            format!("web.rs:2: serve cannot read .{what}: it registers routes this cannot read"),
            "{src}"
        );
    }
}

/// Registrations a route table makes are read: the literal and the const
/// of the same file, the `get` and `post` and `any` wrappers, and each
/// matchit `{name}` as the placeholder a binding gets. A chain reads
/// every registration in it, and a trailing `.fallback(handler)` or
/// `.head(handler)` on a wrapper reads as that wrapper's method: they
/// answer the path's other methods and its HEAD with the fallback,
/// which the registration does not (#2090).
#[test]
fn route_table_registrations_are_read() {
    let dir = testing::TestDir::new("xtask-surface-table");
    std::fs::write(
        dir.join("web.rs"),
        "const P_LANDING: &str = \"/landing/{n}\";\n\
         fn serve() {\n\
         \x20   let r = router.route(\"/health\", get(h))\n\
         \x20       .route(P_LANDING, any(h2))\n\
         \x20       .route(\"/take\", post(h3))\n\
         \x20       .route(\"/signin\", get(h4).fallback(h5))\n\
         \x20       .route(\"/frame\", get(h4).head(h6).fallback(h5));\n\
         }\n",
    )
    .unwrap();
    let code = xtask::surface::Code::load(&dir, &["web.rs"]).unwrap();
    let found = xtask::surface::routes(&code, "web.rs", "serve", "/").unwrap();
    assert_eq!(
        found.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "ANY /landing/<n>",
            "GET /frame",
            "GET /health",
            "GET /signin",
            "POST /take",
        ]
    );
}

#[test]
fn a_factory_api_module_it_does_not_read_stops_it() {
    use xtask::surface::{MODULES, lines};
    let dir = testing::TestDir::new("xtask-surface-api");
    std::fs::create_dir_all(dir.join("crates/factory-api/src")).unwrap();
    let files: Vec<&str> = MODULES.iter().map(|(f, _)| *f).collect();
    let write = |lib: &str| {
        for f in &files {
            std::fs::write(dir.join(f), "pub const A: u8 = 1;\n").unwrap();
        }
        std::fs::write(dir.join(files[0]), lib).unwrap();
        xtask::surface::Code::load(&dir, &files).unwrap()
    };
    let read = "pub mod disk;\npub mod mcp;\npub mod settings_rules;\npub const A: u8 = 1;\n";
    assert!(lines(&write(read)).is_ok());
    for unread in ["pub mod extra;\n", "pub use disk::A as B;\n"] {
        let err = lines(&write(&format!("{read}{unread}"))).unwrap_err();
        assert!(err.contains("not read"), "{unread}: {err}");
    }
}

/// A key 2.0 ignores is a field of settings' type `Gone`, which the
/// generator leaves out as it leaves out a field serde skips: such a key is
/// no setting of 2.x, as 1.0 kept its ignored keys off the surface.
#[test]
fn a_key_2_0_ignores_is_not_on_the_surface() {
    let lib = std::fs::read_to_string(root().join("crates/settings/src/lib.rs")).unwrap();
    for (field, line) in [
        (
            "gone_pause_above: Gone",
            "setting industry.toml [disk] pause_above",
        ),
        (
            "gone_host_label: Gone",
            "setting industry.toml [workshop] host_label",
        ),
        ("gone_mcp: Gone", "section industry.toml [mcp]"),
        ("gone_app: Gone", "setting industry.toml app"),
        (
            "gone_retract_links: Gone",
            "setting factory.toml [workshop] retract_links",
        ),
    ] {
        assert!(lib.contains(field), "{field} is gone from the settings");
        assert!(!found().names.contains(line), "{line} is on the surface");
    }
    assert!(
        found()
            .names
            .contains("setting industry.toml [disk] prune_above")
    );
}

/// The factory-api argument builders, the shell quoter and the three free
/// mcp readers are internal, not public (IND-G9 PR C): only industry's own
/// crates use them, and they ship together. The names stay `pub` in the
/// code, so no retired.names entry; `each_name_left_out_is_one_the_code_has`
/// is what fails when an entry matches no generated name. `refresh_pr_args`
/// stays on the surface: the end-to-end repository's refresh seam runs its words against a real
/// tehas.
#[test]
fn host_step_builders_are_internal_not_public() {
    assert!(
        found().names.contains("factory-api fn refresh_pr_args"),
        "refresh_pr_args must stay on the surface",
    );
}

/// The words `[release] roll` takes are listed from settings' `Roll`
/// itself, so a word gone from the enum is gone from the list too.
#[test]
fn the_roll_values_are_on_the_surface() {
    for v in ["off", "prepare"] {
        let line = format!("value factory.toml [release] roll {v}");
        assert!(
            found().names.contains(&line),
            "{line} is not on the surface"
        );
    }
}

/// Machine setup is building, not public (IND-B75): the `[backend]`
/// settings of industry.toml and the `[machine]` settings of factory.toml
/// leave the surface so machine setup can move to tehas-infra before 3.0.
/// The names stay in the code, so no retired.names entry.
#[test]
fn machine_setup_is_building_not_public() {
    let surface = names(&listed());
    for line in [
        "section industry.toml [backend]",
        "setting industry.toml [backend] image",
        "setting industry.toml [backend] kind",
        "setting industry.toml [backend] platform",
        "setting industry.toml [backend] release_repo",
        "setting industry.toml [backend] user",
        "value industry.toml [backend] kind incus",
        "section factory.toml [machine]",
        "setting factory.toml [machine] packages",
        "setting factory.toml [machine] ssh_keys",
    ] {
        assert!(!surface.contains(line), "{line} is on the surface");
    }
    let machine: Vec<&(&str, Why)> = NOT_PUBLIC
        .iter()
        .filter(|(p, _)| p.contains("[backend]") || p.contains("[machine]"))
        .collect();
    assert_eq!(machine.len(), 5, "machine-setup NOT_PUBLIC entries");
    for (p, why) in machine {
        assert_eq!(*why, Why::Building, "{p} is not marked building");
    }
}

/// The gateway's adapter listener is building (#1773): its settings leave
/// the surface, each by a `NOT_PUBLIC` entry marked building, and the
/// generator reads no route of its module.
#[test]
fn the_adapter_listener_is_building_not_public() {
    let surface = names(&listed());
    for line in [
        "setting industry.toml [gateway] adapter_listen",
        "setting industry.toml [gateway] adapter_name",
        "setting industry.toml [gateway] adapter_cert",
        "setting industry.toml [gateway] adapter_cert_key",
        "setting industry.toml [gateway] adapter_cert_next",
        "setting factory.toml adapter_spki",
        "setting factory.toml adapter_client_cert",
        "setting factory.toml adapter_client_key",
        "section factory.toml [[adapter_origins]]",
        "setting factory.toml [[adapter_origins]] origin",
        "setting factory.toml [[adapter_origins]] credential",
    ] {
        assert!(!surface.contains(line), "{line} is on the surface");
        assert!(
            NOT_PUBLIC
                .iter()
                .any(|(p, why)| glob(p, line) && *why == Why::Building),
            "{line} is not left out as building"
        );
    }
    assert!(
        !surface
            .iter()
            .any(|l| l.contains("/v1/<class>") || l.contains("tehas-upstream-error")),
        "an adapter listener route or header is on the surface"
    );
    let adapter: Vec<&(&str, Why)> = NOT_PUBLIC
        .iter()
        .filter(|(p, _)| p.contains("adapter_"))
        .collect();
    assert_eq!(adapter.len(), 3, "adapter listener NOT_PUBLIC entries");
    for (p, why) in adapter {
        assert_eq!(*why, Why::Building, "{p} is not marked building");
    }
}

/// The shaping read is building with the plugin skills it is shaped from
/// (IND-B73): the struct and its three fields leave the surface. The name
/// stays in the code, so no retired.names entry.
#[test]
fn shaping_is_building_not_public() {
    let surface = names(&listed());
    for line in [
        "factory-api struct Shaping",
        "factory-api field Shaping::labels",
        "factory-api field Shaping::section",
        "factory-api field Shaping::skills",
    ] {
        assert!(!surface.contains(line), "{line} is on the surface");
    }
    let shaping: Vec<&(&str, Why)> = NOT_PUBLIC
        .iter()
        .filter(|(p, _)| p.contains("Shaping"))
        .collect();
    assert_eq!(shaping.len(), 2, "Shaping NOT_PUBLIC entries");
    for (p, why) in shaping {
        assert_eq!(*why, Why::Building, "{p} is not marked building");
    }
}

/// The plugin words' own list and the kit's words are building with the
/// plugins (#1760): their names leave the surface, and the words'
/// feature-word lines stay.
#[test]
fn the_plugin_words_are_building_not_public() {
    let surface = names(&listed());
    for line in [
        "factory-api const PLUGIN_FLEET",
        "factory-api const PLUGIN_LIST",
        "factory-api const PLUGIN_WORDS",
        "factory-api fn kit_words",
    ] {
        assert!(!surface.contains(line), "{line} is on the surface");
    }
    for line in ["feature-word plugin-fleet", "feature-word plugin-list"] {
        assert!(surface.contains(line), "{line} is not on the surface");
    }
    let plugin: Vec<&(&str, Why)> = NOT_PUBLIC
        .iter()
        .filter(|(p, _)| p.contains("PLUGIN_") || p.contains("kit_words"))
        .collect();
    assert_eq!(plugin.len(), 4, "plugin words NOT_PUBLIC entries");
    for (p, why) in plugin {
        assert_eq!(*why, Why::Building, "{p} is not marked building");
    }
}

/// The adapter upstream's word is building with the upstream (#1773): its
/// name leaves the surface, and it has no feature-word line, as it is in
/// none of the lists the surface reads its words from.
#[test]
fn the_adapter_upstream_word_is_building_not_public() {
    let surface = names(&listed());
    assert!(
        !surface.contains("factory-api const ADAPTER_UPSTREAM"),
        "the word's name is on the surface"
    );
    assert!(
        !surface.contains("feature-word adapter-upstream"),
        "the word has a feature-word line"
    );
    let entry: Vec<&(&str, Why)> = NOT_PUBLIC
        .iter()
        .filter(|(p, _)| *p == "factory-api const ADAPTER_UPSTREAM")
        .collect();
    assert_eq!(entry.len(), 1, "the word's NOT_PUBLIC entry");
    assert_eq!(entry[0].1, Why::Building);
}

/// The relay of an annex's framed views reads and sends three headers of
/// its own (#2586): each is a `header` line of the surface, read from the
/// Interface's list, and the two an annex sees from the annex module too, so a
/// rename trips the surface check.
#[test]
fn the_relays_headers_are_on_the_surface() {
    let surface = xtask::surface::generate(&root()).expect("the surface reads");
    for name in [
        "header x-industry-relay",
        "header x-industry-method",
        "header x-industry-framed",
    ] {
        assert!(surface.names.iter().any(|n| n == name), "{name}");
    }
}
