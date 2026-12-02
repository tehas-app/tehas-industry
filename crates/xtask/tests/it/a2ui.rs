//! The chat catalog and the copied A2UI v1.0 schemas, the documents of
//! issue #2099 and the UI layer spec §7.3. The reader and the edge check
//! read them, so these tests hold their shape: `api/a2ui/` is what its
//! MANIFEST hashes, `api/chat-catalog.schema.json` is a catalog of the
//! copied definition, its table of acts and opens is the helper spec's
//! (§3 of tehas-obeya docs/specs/2026-11-22-helper-assistant.md), and the
//! streams built from the table validate through the real validator.
//! The schema is the one owner of the message's shape: the jsonschema
//! crate runs over a registry of the files on disk, offline, with no
//! default features so it can fetch nothing. The stream checker here
//! keeps only what no schema says: the graph of the stream. The reader
//! crate (the next pull request of the lane) will do the rest for real.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use xtask::{root, sha256_hex};

/// The catalog file, above the copied folder it extends.
const CATALOG: &str = "api/chat-catalog.schema.json";

/// The upstream folder, copied unchanged under its own pin line.
const A2UI: &str = "api/a2ui";

/// Where the copied documents name the surface catalog: their
/// `catalog.json` references resolve here, so the chat catalog registers
/// under this alias with its `$id` rewritten, as upstream's run_tests.py
/// aliases its test catalog.
const CATALOG_ALIAS: &str = "https://a2ui.org/specification/v1_0/catalog.json";

/// The catalog's kinds. The names are this lane's to set, as a2ui.md
/// says; the six are the chat vocabulary of the helper spec §3.
const COMPONENTS: [&str; 6] = ["Card", "Act", "Reply", "Open", "TicketDraft", "ReleasePlan"];

/// The catalog's functions: formatting only, plus the one gesture.
const FUNCTIONS: [&str; 4] = [
    "formatDate",
    "formatNumber",
    "formatRelativeTime",
    "openUrl",
];

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn read_json(rel: &str) -> Value {
    serde_json::from_str(&read(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn catalog() -> Value {
    read_json(CATALOG)
}

/// The folder's files and their hashes, as the MANIFEST names them: the
/// manifest is the one owner of what the folder holds.
fn manifest() -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    for line in read(&format!("{A2UI}/MANIFEST")).lines() {
        if let Some(rest) = line.strip_prefix("file ") {
            let (hash, name) = rest.split_once(' ').expect("file <sha256> <name>");
            entries.insert(name.to_owned(), hash.to_owned());
        }
    }
    entries
}

/// One row of the catalog's table of acts, as its branches say it.
#[derive(Debug, PartialEq)]
struct ActRow {
    /// The fixed label, or None when the branch gives a rule instead.
    label: Option<String>,
    label_pattern: Option<String>,
    /// The act's own label is bound to the data model: the answer act,
    /// whose words are the factory's.
    label_is_path: bool,
    context: BTreeSet<String>,
    context_required: BTreeSet<String>,
    note_required: bool,
}

/// The act branches of the catalog: name to row, keyed by each branch's
/// `if` on the event's name.
fn act_table(catalog: &Value) -> BTreeMap<String, ActRow> {
    let mut table = BTreeMap::new();
    let branches = catalog["components"]["Act"]["allOf"]
        .as_array()
        .expect("Act branches");
    for branch in branches {
        if branch.get("$ref").is_some() {
            // the one copied ComponentCommon part, not a branch
            continue;
        }
        let event =
            &branch["if"]["properties"]["action"]["properties"]["event"]["properties"]["name"];
        let name = event["const"]
            .as_str()
            .expect("branch names an act")
            .to_owned();
        let label = &branch["then"]["properties"]["label"];
        let ev_then = &branch["then"]["properties"]["action"]["properties"]["event"];
        let context = ev_then
            .get("properties")
            .and_then(|p| p.get("context"))
            .map(|c| {
                let keys = c["properties"]
                    .as_object()
                    .expect("context properties")
                    .keys()
                    .cloned()
                    .collect();
                let required = c["required"]
                    .as_array()
                    .expect("context required")
                    .iter()
                    .map(|r| r.as_str().expect("required name").to_owned())
                    .collect();
                (keys, required)
            })
            .unwrap_or_default();
        let note_required = branch["then"]["required"]
            .as_array()
            .map(|r| r.iter().any(|n| n == "note"))
            .unwrap_or(false);
        table.insert(
            name,
            ActRow {
                label: label
                    .get("const")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                label_pattern: label
                    .get("pattern")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                label_is_path: label.get("properties").is_some_and(|p| {
                    p.get("@path").is_some() && p.as_object().is_none_or(|o| o.len() == 1)
                }),
                context: context.0,
                context_required: context.1,
                note_required,
            },
        );
    }
    table
}

/// The registry of this lane's documents: the copied schemas under their
/// own `$id`s, and the chat catalog under the alias the copied documents
/// name it by. The jsonschema dev-dependency carries no default
/// features, so it has no HTTP stack at all, and `.offline()` fails
/// closed if a reference ever asks for the network: every document the
/// tests validate against is one read from disk into this registry.
fn registry() -> jsonschema::Registry<'static> {
    let mut docs: Vec<(String, Value)> = Vec::new();
    for name in manifest().keys() {
        // sample.json is upstream's example document, not a schema: its
        // one reference names a path the folder does not hold, so it
        // takes no part in validation. The manifest test still pins it.
        if name == "sample.json" {
            continue;
        }
        if !name.ends_with(".json") {
            continue;
        }
        let rel = format!("{A2UI}/{name}");
        let doc = read_json(&rel);
        let uri = doc["$id"]
            .as_str()
            .unwrap_or_else(|| panic!("{rel} has no $id"))
            .to_owned();
        docs.push((uri, doc));
    }
    let mut aliased = catalog();
    aliased["$id"] = json!(CATALOG_ALIAS);
    docs.push((CATALOG_ALIAS.to_owned(), aliased));
    jsonschema::Registry::new()
        .extend(docs)
        .expect("the registry holds its documents")
        .prepare()
        .expect("the registry prepares")
}

/// The validator of one schema document, over the registry.
fn validator(rel: &str, registry: &jsonschema::Registry<'_>) -> jsonschema::Validator {
    jsonschema::options()
        .with_registry(registry)
        .offline()
        .build(&read_json(rel))
        .unwrap_or_else(|e| panic!("{rel}: cannot compile: {e}"))
}

/// The errors of the stream's messages against the copied envelope
/// schema, in text form: the schema is the one owner of what a message
/// may hold.
fn envelope_errors(registry: &jsonschema::Registry<'_>, messages: &[Value]) -> Vec<String> {
    let validator = validator(&format!("{A2UI}/agent_to_renderer.json"), registry);
    messages
        .iter()
        .flat_map(|message| {
            validator
                .iter_errors(message)
                .map(|e| format!("{}: {e}", e.instance_path()))
                .collect::<Vec<String>>()
        })
        .collect()
}

/// The components the stream sends: both list-bearing envelopes, in the
/// order the stream sends them.
fn stream_ids(messages: &[Value]) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for message in messages {
        for kind in ["createSurface", "updateComponents"] {
            if let Some(list) = message[kind]["components"].as_array() {
                for component in list {
                    if let Some(id) = component["id"].as_str() {
                        ids.insert(id.to_owned());
                    }
                }
            }
        }
    }
    ids
}

/// The stream checks: only what a schema cannot say, the graph of the
/// stream. The stream holds one root at least, so an answer draws
/// something; the copied protocol asks one of the lists of a stream for
/// a root, not every message, so an update may come without one; a
/// root's kind may stand on a Surface; every child a component the
/// stream sends; no id twice in one message, while a later update may
/// resend an id and change that component, which the same protocol
/// allows; three replies at most, so an answer never traps the person.
/// The shape of each message is the schema's, checked above.
fn stream_errors(c: &Value, messages: &[Value]) -> Vec<String> {
    let mut errors = Vec::new();
    let ids = stream_ids(messages);
    let mut roots = 0;
    for message in messages {
        let mut replies = 0;
        let mut sent: BTreeSet<String> = BTreeSet::new();
        for kind in ["createSurface", "updateComponents"] {
            let Some(list) = message[kind]["components"].as_array() else {
                continue;
            };
            for component in list {
                let Some(object) = component.as_object() else {
                    errors.push("a component is not an object".to_owned());
                    continue;
                };
                let id = object
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if !sent.insert(id.clone()) {
                    errors.push(format!("component id {id} is sent twice"));
                }
                let name = object
                    .get("component")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if id == "root" {
                    roots += 1;
                    // allowedParents is the catalog's own word, said in
                    // a keyword no JSON Schema check reads.
                    if let Some(parents) = c["components"][name]["allowedParents"].as_array()
                        && !parents.iter().any(|p| p == "Surface")
                    {
                        errors.push(format!("{name} cannot be the root of a surface"));
                    }
                }
                if name == "Reply" {
                    replies += 1;
                }
                let named: Vec<String> = match object.get("children") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|child| child.as_str().unwrap_or_default().to_owned())
                        .collect(),
                    Some(Value::Object(template)) => template
                        .get("componentId")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .into_iter()
                        .collect(),
                    Some(_) => {
                        errors.push(format!("component {id} has no shape of children"));
                        Vec::new()
                    }
                    None => Vec::new(),
                };
                for wanted in named {
                    if !ids.contains(&wanted) {
                        errors.push(format!("child {wanted} is no component of the stream"));
                    }
                }
            }
        }
        if replies > 3 {
            errors.push(format!("a reply set holds {replies}, three at most"));
        }
    }
    if roots == 0 {
        errors.push(format!("the stream has {roots} roots, one is needed"));
    }
    errors
}

/// A stream that validates and stands: the schema says yes to every
/// message, and the graph of the stream is sound.
fn assert_valid(label: &str, stream: &[Value]) {
    let registry = registry();
    let errors = envelope_errors(&registry, stream);
    assert!(
        errors.is_empty(),
        "{label} does not validate:\n{}",
        errors.join("\n")
    );
    let graph = stream_errors(&catalog(), stream);
    assert!(
        graph.is_empty(),
        "{label} breaks the stream:\n{}",
        graph.join("\n")
    );
}

#[test]
fn the_copied_folder_is_what_its_pin_line_names() {
    let want = manifest();
    assert!(!want.is_empty(), "the manifest names files");
    let have: BTreeSet<String> = std::fs::read_dir(root().join(A2UI))
        .expect("read api/a2ui")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let beside: BTreeSet<&str> = ["MANIFEST", "README.md"].into_iter().collect();
    let extra: Vec<&String> = have
        .iter()
        .filter(|name| !want.contains_key(*name) && !beside.contains(name.as_str()))
        .collect();
    assert!(
        extra.is_empty(),
        "files the manifest does not name: {extra:?}"
    );
    let missing: Vec<&String> = want.keys().filter(|name| !have.contains(*name)).collect();
    assert!(
        missing.is_empty(),
        "the manifest names files the folder lacks: {missing:?}"
    );
    for (name, hash) in &want {
        let data =
            std::fs::read(root().join(A2UI).join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            &sha256_hex(&data),
            hash,
            "{name} is not what the manifest hashes"
        );
    }
    for name in want.keys().filter(|name| name.ends_with(".json")) {
        let rel = format!("{A2UI}/{name}");
        let doc = read_json(&rel);
        let id = doc["$id"].as_str().unwrap_or_default();
        assert!(
            id.starts_with("https://a2ui.org/specification/v1_0/"),
            "{rel} $id: {id}"
        );
    }
    let readme = read(&format!("{A2UI}/README.md"));
    assert!(
        readme.contains("9319cedd44ba9b0739afc5d2cf65460c9abe63b4"),
        "pin line"
    );
    let manifest_text = read(&format!("{A2UI}/MANIFEST"));
    assert!(
        manifest_text.contains("9319cedd44ba9b0739afc5d2cf65460c9abe63b4"),
        "the manifest names the same commit as the readme"
    );
    assert!(readme.contains("Apache-2.0"), "licence line");
    assert!(readme.contains("a2ui-project/a2ui"), "upstream line");
    let licence = read(&format!("{A2UI}/LICENSE"));
    assert!(licence.contains("Apache License"), "licence text");
}

#[test]
fn the_catalog_is_a_catalog_of_the_copied_definition() {
    let c = catalog();
    assert_eq!(c["protocolVersion"], json!("1.0"));
    assert_eq!(c["catalogId"], c["$id"], "one identifier for the catalog");
    let kinds: BTreeSet<String> = c["components"]
        .as_object()
        .expect("components")
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        kinds,
        COMPONENTS
            .iter()
            .map(|k| k.to_string())
            .collect::<BTreeSet<_>>()
    );
    let functions: BTreeSet<String> = c["functions"]
        .as_object()
        .expect("functions")
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        functions,
        FUNCTIONS
            .iter()
            .map(|k| k.to_string())
            .collect::<BTreeSet<_>>()
    );
    assert!(c["$defs"]["anyComponent"].is_object(), "anyComponent");
    assert!(c["$defs"]["anyFunction"].is_object(), "anyFunction");
    // No kind may take the reserved container name, and every function
    // is a FunctionCallValidationSchema naming itself.
    assert!(
        c["components"].get("Surface").is_none(),
        "Surface is reserved"
    );
    for (name, f) in c["functions"].as_object().unwrap() {
        assert_eq!(
            f["properties"]["@call"]["const"],
            json!(name),
            "{name} @call"
        );
        assert!(f["returnType"].is_string(), "{name} returnType");
        assert_eq!(f["allowedCallers"], json!("rendererOnly"), "{name} callers");
    }
    // a2ui rule 5: the one gesture, and only it.
    assert_eq!(
        c["functions"]["openUrl"]["requiresUserActivation"],
        json!(true)
    );
    for name in ["formatDate", "formatNumber", "formatRelativeTime"] {
        assert!(
            c["functions"][name].get("requiresUserActivation").is_none(),
            "{name} is formatting, not a gesture"
        );
    }
    // And the definition of a catalog says yes to the document itself.
    let registry = registry();
    let definition = validator(&format!("{A2UI}/catalog_definition.json"), &registry);
    let errors: Vec<String> = definition
        .iter_errors(&c)
        .map(|e| format!("{}: {e}", e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "the catalog is not a catalog definition:\n{}",
        errors.join("\n")
    );
}

#[test]
fn the_table_of_acts_is_the_helper_spec_table() {
    // The words are the helper spec's §3, fixed here so a silent edit of
    // the catalog is a test failure. The table of acts, never the model:
    let table = act_table(&catalog());
    let names: BTreeSet<&str> = table.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "start",
            "hold",
            "release",
            "top",
            "retry",
            "plan",
            "refine",
            "move",
            "answer",
            "reply",
            "ask_again",
            "take_proposals",
            "add",
            "change"
        ]
        .into_iter()
        .collect::<BTreeSet<_>>(),
        "the fourteen acts"
    );
    let fixed = |name: &str, label: &str| {
        let row = &table[name];
        assert_eq!(row.label.as_deref(), Some(label), "{name} label");
        assert!(!row.note_required, "{name} shows no line");
        assert!(row.context.is_empty(), "{name} carries nothing");
    };
    fixed("start", "Approve");
    fixed("release", "Lift the hold");
    fixed("top", "Move to the front");
    fixed("retry", "Try again");
    fixed("plan", "Ask for a blueprint");
    fixed("refine", "Refine");
    // Carries, and the line shown beside it.
    let row = &table["hold"];
    assert_eq!(row.label.as_deref(), Some("Hold"));
    assert!(row.note_required, "the reason as a line above the button");
    assert_eq!(row.context, ["reason".to_owned()].into_iter().collect());
    assert_eq!(
        row.context_required,
        ["reason".to_owned()].into_iter().collect()
    );
    // The release's name is in the label, from the pattern and no more.
    let row = &table["move"];
    assert_eq!(row.label_pattern.as_deref(), Some("^Move to .+$"));
    assert_eq!(
        row.context_required,
        ["release".to_owned()].into_iter().collect()
    );
    // The option the factory gave, never words the model wrote: the
    // label must be a path into the data model.
    let row = &table["answer"];
    assert!(row.label_is_path, "answer labels come from the factory");
    assert!(row.note_required, "the question shown beside it");
    assert_eq!(
        row.context_required,
        ["choice".to_owned()].into_iter().collect()
    );
    for (name, label, carried) in [
        ("reply", "Send to the planner", "words"),
        ("ask_again", "Ask the planner again", "words"),
        ("take_proposals", "Take the planner's proposals", "words"),
        ("add", "Add to the ticket", "point"),
        ("change", "Change the ticket", "text"),
    ] {
        let row = &table[name];
        assert_eq!(row.label.as_deref(), Some(label), "{name} label");
        assert!(row.note_required, "{name} shows its line");
        assert_eq!(
            row.context_required,
            [carried.to_owned()].into_iter().collect(),
            "{name} carries"
        );
    }
}

/// The catalog's table of opens: target, fixed label, and the one target
/// whose label names a number.
#[test]
fn the_table_of_opens_is_the_helper_spec_table() {
    let c = catalog();
    let branches = c["components"]["Open"]["allOf"]
        .as_array()
        .expect("Open branches");
    let mut seen: BTreeMap<String, Option<String>> = BTreeMap::new();
    for branch in branches {
        if branch.get("$ref").is_some() {
            // the one copied ComponentCommon part, not a branch
            continue;
        }
        let target = branch["if"]["properties"]["target"]["const"]
            .as_str()
            .expect("branch names a target")
            .to_owned();
        let label = branch["then"]["properties"]["label"]
            .get("const")
            .and_then(Value::as_str)
            .map(str::to_owned);
        seen.insert(target, label);
    }
    assert_eq!(
        seen,
        [
            (
                "pullRequest".to_owned(),
                Some("Open the pull request".to_owned())
            ),
            ("preview".to_owned(), Some("Open the preview".to_owned())),
            (
                "closeDialog".to_owned(),
                Some("Close the ticket...".to_owned())
            ),
            (
                "wizardSplit".to_owned(),
                Some("Split it in the wizard".to_owned())
            ),
            // The number is in the label by pattern, so None here.
            ("chat".to_owned(), None),
        ]
        .into_iter()
        .collect()
    );
    let chat = branches
        .iter()
        .find(|b| b["if"]["properties"]["target"]["const"] == json!("chat"))
        .expect("chat branch");
    assert_eq!(
        chat["then"]["properties"]["label"]["pattern"],
        json!("^Open #\\d+$")
    );
    assert_eq!(
        chat["then"]["required"],
        json!(["issue"]),
        "the chat names its number"
    );
}

/// The room answer of the UI layer spec §7.2 sketch, in fixture form:
/// the text, one act, one open and a reply set, drawn from data only.
fn room_stream() -> Vec<Value> {
    vec![
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "answer-7",
                "catalogId": catalog()["catalogId"],
                "components": [
                    {"id": "root", "component": "Card",
                     "text": {"@path": "/answer"},
                     "children": ["hold-1", "pr-1", "r-1", "r-2", "r-3"]},
                    {"id": "hold-1", "component": "Act", "label": "Hold",
                     "note": {"@path": "/reason"},
                     "action": {"event": {"name": "hold",
                                          "context": {"reason": {"@path": "/reason"}}}}},
                    {"id": "pr-1", "component": "Open", "target": "pullRequest",
                     "label": "Open the pull request"},
                    {"id": "r-1", "component": "Reply", "label": {"@path": "/reply-1"}},
                    {"id": "r-2", "component": "Reply", "label": {"@path": "/reply-2"}},
                    {"id": "r-3", "component": "Reply", "label": "Something else"}
                ],
                "dataModel": {"answer": "The pull request is open and green.",
                              "reply-1": "Merge it", "reply-2": "Hold it for tonight"}
            }
        }),
        json!({
            "version": "1.0",
            "updateDataModel": {"surfaceId": "answer-7",
                                "path": "/reason",
                                "value": "The night build has not finished."}
        }),
        json!({
            "version": "1.0",
            "updateComponents": {
                "surfaceId": "answer-7",
                "components": [
                    {"id": "when-1", "component": "Card",
                     "text": {"@call": "formatRelativeTime",
                              "args": {"value": "2026-12-02T07:51:00Z"}}}
                ]
            }
        }),
    ]
}

/// A ticket draft with its two acts and a point each. Drafts show what
/// will be written.
fn draft_stream() -> Vec<Value> {
    vec![
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "answer-8",
                "catalogId": catalog()["catalogId"],
                "components": [
                    {"id": "root", "component": "Card", "children": ["draft", "add-1", "change-1"]},
                    {"id": "draft", "component": "TicketDraft",
                     "title": {"@path": "/draft/title"}, "body": {"@path": "/draft/body"}},
                    {"id": "add-1", "component": "Act", "label": "Add to the ticket",
                     "note": {"@path": "/point"},
                     "action": {"event": {"name": "add",
                                          "context": {"point": {"@path": "/point"}}}}},
                    {"id": "change-1", "component": "Act", "label": "Change the ticket",
                     "note": {"@path": "/change"},
                     "action": {"event": {"name": "change",
                                          "context": {"text": {"@path": "/change"}}}}}
                ]
            }
        }),
        json!({
            "version": "1.0",
            "updateDataModel": {"surfaceId": "answer-8", "path": "/point", "value": "One line."}
        }),
    ]
}

/// A release plan with its one move.
fn plan_stream() -> Vec<Value> {
    vec![json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "answer-9",
            "catalogId": catalog()["catalogId"],
            "components": [
                {"id": "root", "component": "Card", "children": ["plan", "move-1"]},
                {"id": "plan", "component": "ReleasePlan",
                 "title": {"@path": "/release"}, "entries": {"@path": "/entries"}},
                {"id": "move-1", "component": "Act", "label": "Move to 0.9",
                 "action": {"event": {"name": "move",
                                      "context": {"release": {"@path": "/release"}}}}}
            ]
        }
    })]
}

/// A stream with no root at all: the schema says nothing, the graph does.
fn orphan_stream() -> Vec<Value> {
    vec![json!({
        "version": "1.0",
        "createSurface": {"surfaceId": "o", "components": [
            {"id": "a", "component": "Act", "label": "Approve",
             "action": {"event": {"name": "start"}}}]}
    })]
}

#[test]
fn a_room_answer_drawn_from_the_table_validates() {
    assert_valid("the room answer", &room_stream());
}

#[test]
fn the_other_card_shapes_validate() {
    assert_valid("the ticket draft", &draft_stream());
    assert_valid("the release plan", &plan_stream());
}

#[test]
fn an_update_may_resend_a_component_by_id() {
    // The copied protocol lets updateComponents be sent many times to
    // change the tree, so a later message may repeat an id. Only the
    // same message may not name an id twice. The update carries hold-1
    // alone, note moved to another line: the copied protocol asks one of
    // the lists of a stream for a root, not every message, and the
    // createSurface above already sent one.
    let mut stream = room_stream();
    stream.push(json!({
        "version": "1.0",
        "updateComponents": {
            "surfaceId": "answer-7",
            "components": [
                {"id": "hold-1", "component": "Act", "label": "Hold",
                 "note": {"@path": "/morning"},
                 "action": {"event": {"name": "hold",
                                      "context": {"reason": {"@path": "/morning"}}}}}
            ]
        }
    }));
    assert_valid("the resend", &stream);
}

#[test]
fn an_update_may_come_without_a_root() {
    // A partial update that only adds one new part needs no root of its
    // own: the protocol words the root as a demand on the lists of a
    // stream, and the rooted createSurface stands.
    let mut stream = room_stream();
    stream.push(json!({
        "version": "1.0",
        "updateComponents": {
            "surfaceId": "answer-7",
            "components": [
                {"id": "late-1", "component": "Card", "text": "A word late."}
            ]
        }
    }));
    assert_valid("the rootless update", &stream);
}

#[test]
fn the_common_properties_come_from_the_copied_definition() {
    // The four common properties are the copied ComponentCommon's, once:
    // every kind takes them by reference and stays closed to all else,
    // so no kind re-copies them and no extra word slips in.
    let c = catalog();
    let common =
        json!("https://a2ui.org/specification/v1_0/common_types.json#/$defs/ComponentCommon");
    for (name, kind) in c["components"].as_object().unwrap() {
        assert!(
            kind["allOf"]
                .as_array()
                .unwrap()
                .iter()
                .any(|part| part["$ref"] == common),
            "{name} must reference the copied ComponentCommon"
        );
    }
    let stream = vec![json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "common-1",
            "catalogId": catalog()["catalogId"],
            "components": [
                {"id": "root", "component": "Card", "text": "Plain words.",
                 "@catalogId": "chat", "@accessibility": {"label": "the answer"},
                 "@metadata": {"extensions": {"tehas_note": "x"}}}
            ]
        }
    })];
    assert_valid("the common properties", &stream);
}

#[test]
fn every_row_of_both_tables_validates() {
    // One act per row of the table of acts, one open per target, one
    // call per function: the whole vocabulary of the catalog validates,
    // each row built from what the table itself says.
    let c = catalog();
    let mut components = vec![json!({"id": "root", "component": "Card"})];
    let mut children: Vec<Value> = Vec::new();
    for (name, row) in act_table(&c) {
        let id = format!("act-{name}");
        children.push(json!(id.clone()));
        let label = if let Some(fixed) = &row.label {
            json!(fixed)
        } else if row.label_is_path {
            json!({"@path": "/carried"})
        } else {
            // The one pattern row: a release name after the words.
            json!("Move to 0.9")
        };
        let mut act = json!({"id": id, "component": "Act", "label": label,
                             "action": {"event": {"name": name}}});
        let carried = &row.context;
        if !carried.is_empty() {
            let mut context = json!({});
            for key in carried {
                context[key] = json!("a carried word");
            }
            act["action"]["event"]["context"] = context;
        }
        if row.note_required {
            act["note"] = json!("The line shown beside the button.");
        }
        components.push(act);
    }
    for open in [
        json!({"id": "open-pr", "component": "Open", "target": "pullRequest",
               "label": "Open the pull request"}),
        json!({"id": "open-preview", "component": "Open", "target": "preview",
               "label": "Open the preview"}),
        json!({"id": "open-close", "component": "Open", "target": "closeDialog",
               "label": "Close the ticket..."}),
        json!({"id": "open-split", "component": "Open", "target": "wizardSplit",
               "label": "Split it in the wizard"}),
        json!({"id": "open-chat", "component": "Open", "target": "chat",
               "label": "Open #7", "issue": 7}),
    ] {
        children.push(json!(open["id"].as_str().unwrap()));
        components.push(open);
    }
    let calls = [
        ("call-date", "formatDate", json!({"value": "a word"})),
        ("call-number", "formatNumber", json!({"value": 42})),
        ("call-rel", "formatRelativeTime", json!({"value": "a word"})),
        (
            "call-url",
            "openUrl",
            json!({"url": "https://example.invalid/a"}),
        ),
    ];
    for (id, name, args) in calls {
        children.push(json!(id));
        components.push(json!({"id": id, "component": "Card",
                               "text": {"@call": name, "args": args}}));
    }
    components[0]["children"] = json!(children);
    let stream = vec![json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "answer-10",
            "catalogId": catalog()["catalogId"],
            "components": components
        }
    })];
    assert_valid("the whole table", &stream);
}

#[test]
fn invented_things_are_refused() {
    // One table of mutations of the fixtures, each with the error it must
    // meet. Schema: the validator refuses the message. Stream: the graph
    // of the stream refuses, for the shape no schema says.
    enum Expected {
        Schema,
        Stream(&'static str),
    }
    struct Refusal {
        what: &'static str,
        base: fn() -> Vec<Value>,
        mutate: fn(&mut Vec<Value>),
        expected: Expected,
    }
    let table = [
        Refusal {
            what: "a kind the catalog does not have",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][1]["component"] = json!("Calendar");
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "a label the model invented",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][1]["label"] = json!("Hold it, please");
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "a hold with no reason beside it",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][1]
                    .as_object_mut()
                    .unwrap()
                    .remove("note");
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "an act carrying what its row does not give",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][1] = json!(
                    {"id": "hold-1", "component": "Act", "label": "Approve",
                     "action": {"event": {"name": "start", "context": {"reason": "x"}}}}
                );
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "words of its own on an answer act",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][1] = json!(
                    {"id": "hold-1", "component": "Act", "label": "Merge it now",
                     "note": {"@path": "/question"},
                     "action": {"event": {"name": "answer", "context": {"choice": "yes"}}}}
                );
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "a property the kind does not have",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][2]["href"] =
                    json!("https://example.invalid");
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "a function the catalog does not know",
            base: room_stream,
            mutate: |stream| {
                stream[2]["updateComponents"]["components"][0]["text"]["@call"] =
                    json!("runShellCommand");
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "an Open to a chat that names no number",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][2] = json!(
                    {"id": "pr-1", "component": "Open", "target": "chat",
                     "label": "Open #7"}
                );
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "a move that carries no release",
            base: plan_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][2]["action"]["event"]
                    .as_object_mut()
                    .unwrap()
                    .remove("context");
            },
            expected: Expected::Schema,
        },
        Refusal {
            what: "a reply set of four, which would trap the person",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": "r-4", "component": "Reply", "label": "And one more"}));
                stream[0]["createSurface"]["components"][0]["children"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("r-4"));
            },
            expected: Expected::Stream("three at most"),
        },
        Refusal {
            what: "a stream with no root draws nothing",
            base: orphan_stream,
            mutate: |_| {},
            expected: Expected::Stream("roots"),
        },
        Refusal {
            what: "a child the stream never sends",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"][0]["children"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("gone"));
            },
            expected: Expected::Stream("no component of the stream"),
        },
        Refusal {
            what: "an id sent twice",
            base: room_stream,
            mutate: |stream| {
                stream[0]["createSurface"]["components"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": "r-1", "component": "Reply", "label": "Again"}));
            },
            expected: Expected::Stream("sent twice"),
        },
    ];
    let registry = registry();
    let c = catalog();
    for case in table {
        let mut stream = (case.base)();
        (case.mutate)(&mut stream);
        match case.expected {
            Expected::Schema => {
                let errors = envelope_errors(&registry, &stream);
                assert!(!errors.is_empty(), "{}: the schema said yes", case.what);
            }
            Expected::Stream(want) => {
                let errors = stream_errors(&c, &stream);
                assert!(
                    errors.iter().any(|e| e.contains(want)),
                    "{}: no {want:?} in {errors:?}",
                    case.what
                );
            }
        }
    }
}

/// The factory's catalog document, bytes through the reader's own
/// parser: the same bytes the workshop checks the stream against parse
/// in a2ui, and the reader reports the id the document gives itself
/// (#2189).
#[test]
fn the_reader_parses_the_factory_s_catalog_document() {
    let text = read(CATALOG);
    let catalog = a2ui::Catalog::parse(&text).expect("a2ui parses the factory's catalog");
    assert_eq!(
        catalog.catalog_id(),
        read_json(CATALOG)["catalogId"].as_str(),
        "the reader's catalog reports the document's own id",
    );
}
