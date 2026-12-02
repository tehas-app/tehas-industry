//! The chat catalog and the copied A2UI v1.0 schemas, the documents of
//! issue #2099 and the UI layer spec §7.3. The reader and the edge check
//! read them, so these tests hold their shape: `api/a2ui/` is what its
//! pin line names, `api/chat-catalog.schema.json` is a catalog of the
//! copied definition, its table of acts and opens is the helper spec's
//! (§3 of tehas-obeya docs/specs/2026-11-22-helper-assistant.md), and a
//! room stream built from the table validates on the checks here while
//! an invented one does not. The checks are the small shape of what the
//! reader crate (the next pull request of the lane) will do for real.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use xtask::root;

/// The catalog file, above the copied folder it extends.
const CATALOG: &str = "api/chat-catalog.schema.json";

/// The upstream folder, copied unchanged under its own pin line.
const A2UI: &str = "api/a2ui";

/// The twelve files of the upstream `specification/v1_0/json/` folder.
const UPSTREAM_FILES: [&str; 12] = [
    "agent_capabilities.json",
    "agent_to_renderer.json",
    "agent_to_renderer_list.json",
    "agent_to_renderer_list_wrapper.json",
    "catalog_definition.json",
    "common_types.json",
    "renderer_capabilities.json",
    "renderer_data_model.json",
    "renderer_to_agent.json",
    "renderer_to_agent_list.json",
    "renderer_to_agent_list_wrapper.json",
    "sample.json",
];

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

#[test]
fn the_copied_folder_is_what_its_pin_line_names() {
    for name in UPSTREAM_FILES {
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

/// The stream checks: the small shape of the reader. Errors of the
/// stream, empty when every message is one the catalog answers.
fn stream_errors(c: &Value, messages: &[Value]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut ids: BTreeSet<String> = BTreeSet::new();
    let mut roots = 0;
    let common = ["id", "@catalogId", "@accessibility", "@metadata"];
    for message in messages {
        let keys: BTreeSet<&str> = message
            .as_object()
            .expect("message")
            .keys()
            .map(String::as_str)
            .collect();
        let kind = match keys.iter().copied().find(|k| *k != "version") {
            Some(
                kind @ ("createSurface" | "updateComponents" | "updateDataModel" | "deleteSurface"),
            ) => {
                assert_eq!(message["version"], json!("1.0"), "a v1.0 stream");
                kind
            }
            Some(other) => {
                errors.push(format!("unknown envelope {other}"));
                continue;
            }
            None => {
                errors.push("a message names no envelope".to_owned());
                continue;
            }
        };
        for component in message[kind]["components"]
            .as_array()
            .unwrap_or(&Vec::new())
        {
            let object = component.as_object().expect("component");
            let id = object["id"].as_str().unwrap_or_default().to_owned();
            let name = object["component"].as_str().unwrap_or_default();
            if !c["components"].as_object().unwrap().contains_key(name) {
                errors.push(format!("component {name} is not in the catalog, dropped"));
                continue;
            }
            if !ids.insert(id.clone()) {
                errors.push(format!("component id {id} is sent twice"));
            }
            if id == "root" {
                roots += 1;
                let parents = c["components"][name]["allowedParents"]
                    .as_array()
                    .expect("allowedParents");
                if !parents.iter().any(|p| p == "Surface") {
                    errors.push(format!("{name} cannot be the root of a surface"));
                }
            }
            for key in object.keys() {
                let declared = c["components"][name]["properties"].get(key).is_some()
                    || common.contains(&key.as_str());
                if !declared {
                    errors.push(format!("{name} has no property {key}"));
                }
            }
            if let Some(children) = object.get("children") {
                let named: Vec<String> = match children {
                    Value::Array(items) => items
                        .iter()
                        .map(|c| c.as_str().unwrap_or_default().to_owned())
                        .collect(),
                    Value::Object(object) => {
                        vec![
                            object["componentId"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned(),
                        ]
                    }
                    _ => {
                        errors.push(format!("{name} has no shape of children"));
                        Vec::new()
                    }
                };
                for wanted in named {
                    if !stream_names_ids(messages, &wanted) {
                        errors.push(format!("child {wanted} is no component of the stream"));
                    }
                }
            }
            check_function_calls(c, component, &mut errors);
            match name {
                "Act" => check_act(c, component, &mut errors),
                "Open" => check_open(c, component, &mut errors),
                "Reply" => {
                    if !object.contains_key("label") {
                        errors.push("a Reply carries no words".to_owned());
                    }
                }
                "TicketDraft" => {
                    for key in ["title", "body"] {
                        if !object.contains_key(key) {
                            errors.push(format!("a TicketDraft has no {key}"));
                        }
                    }
                }
                "ReleasePlan" => {
                    for key in ["title", "entries"] {
                        if !object.contains_key(key) {
                            errors.push(format!("a ReleasePlan has no {key}"));
                        }
                    }
                }
                _ => {}
            }
        }
        // A reply set never traps: three chips at most in one answer.
        let replies = message[kind]["components"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter(|p| p["component"] == json!("Reply"))
                    .count()
            })
            .unwrap_or(0);
        if replies > 3 {
            errors.push(format!("a reply set holds {replies}, three at most"));
        }
    }
    if roots != 1 {
        errors.push(format!("the stream has {roots} roots, one is needed"));
    }
    errors
}

/// True when some message of the whole stream sends this component id.
fn stream_names_ids(messages: &[Value], wanted: &str) -> bool {
    messages.iter().any(|message| {
        ["createSurface", "updateComponents"]
            .iter()
            .any(|envelope| {
                message[*envelope]["components"]
                    .as_array()
                    .unwrap_or(&Vec::new())
                    .iter()
                    .any(|component| component["id"] == json!(wanted))
            })
    })
}

/// Every function call names a function of the catalog and carries only
/// its declared arguments.
fn check_function_calls(c: &Value, value: &Value, errors: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            if let Some(name) = object.get("@call").and_then(Value::as_str) {
                if !c["functions"].as_object().unwrap().contains_key(name) {
                    errors.push(format!("function {name} is not in the catalog"));
                } else if let Some(args) = object.get("args").and_then(Value::as_object) {
                    for key in args.keys() {
                        if c["functions"][name]["properties"]["args"]["properties"]
                            .get(key)
                            .is_none()
                        {
                            errors.push(format!("function {name} has no argument {key}"));
                        }
                    }
                }
            }
            for nested in object.values() {
                check_function_calls(c, nested, errors);
            }
        }
        Value::Array(items) => {
            for nested in items {
                check_function_calls(c, nested, errors);
            }
        }
        _ => {}
    }
}

fn check_act(c: &Value, component: &Value, errors: &mut Vec<String>) {
    let event = &component["action"]["event"];
    let Some(name) = event["name"].as_str() else {
        errors.push("an Act carries no act name".to_owned());
        return;
    };
    let table = act_table(c);
    let Some(row) = table.get(name) else {
        errors.push(format!("act {name} is not in the table of acts"));
        return;
    };
    if component
        .get("action")
        .and_then(Value::as_object)
        .is_none_or(|a| a.len() != 1)
    {
        errors.push(format!("act {name} is not one event"));
    }
    let label = &component["label"];
    if let Some(fixed) = &row.label {
        if label != &json!(fixed) {
            errors.push(format!("act {name} says {label}, the table says {fixed}"));
        }
    } else if row.label_is_path {
        let path_only = label
            .as_object()
            .is_some_and(|o| o.len() == 1 && o.contains_key("@path"));
        if !path_only {
            errors.push(format!("act {name} must bind its label to the data model"));
        }
    } else if let Some(pattern) = &row.label_pattern {
        // One shape only: "^" words ".+$", the release's name after it.
        let prefix = pattern.trim_start_matches('^').trim_end_matches(".+$");
        let word = label.as_str().unwrap_or_default();
        if !pattern.starts_with('^') || !word.starts_with(prefix) || word.len() <= prefix.len() {
            errors.push(format!("act {name} says {label}, not the release's name"));
        }
    }
    let context = event.get("context");
    let given: BTreeSet<String> = context
        .and_then(Value::as_object)
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    if !row.context.is_superset(&given) {
        errors.push(format!(
            "act {name} carries keys the table does not: {given:?}"
        ));
    }
    if !row.context_required.is_subset(&given) {
        errors.push(format!(
            "act {name} does not carry {:?}",
            row.context_required
        ));
    }
    if row.note_required != component.get("note").is_some() {
        errors.push(format!("act {name} shows the line wrong"));
    }
}

fn check_open(c: &Value, component: &Value, errors: &mut Vec<String>) {
    let Some(target) = component["target"].as_str() else {
        errors.push("an Open names no target".to_owned());
        return;
    };
    let branches = c["components"]["Open"]["allOf"]
        .as_array()
        .expect("Open branches");
    let Some(branch) = branches
        .iter()
        .find(|b| b["if"]["properties"]["target"]["const"] == json!(target))
    else {
        errors.push(format!("target {target} is not in the table of opens"));
        return;
    };
    let label = &component["label"];
    if let Some(fixed) = branch["then"]["properties"]["label"].get("const") {
        if label != fixed {
            errors.push(format!(
                "open {target} says {label}, the table says {fixed}"
            ));
        }
    } else {
        let word = label.as_str().unwrap_or_default();
        if !word.starts_with("Open #")
            || !word[6..].bytes().all(|b| b.is_ascii_digit())
            || word.len() <= 6
        {
            errors.push(format!("open {target} says {label}, not Open #N"));
        }
        if component.get("issue").is_none() {
            errors.push("an Open to a chat names no number".to_owned());
        }
    }
    if branch["then"].get("required").is_none() && component.get("issue").is_some() {
        errors.push(format!("open {target} names a number it does not open"));
    }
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

#[test]
fn a_room_answer_drawn_from_the_table_validates() {
    assert_eq!(
        stream_errors(&catalog(), &room_stream()),
        Vec::<String>::new()
    );
}

#[test]
fn the_other_card_shapes_validate() {
    // A ticket draft with its two acts and a point each, and a release
    // plan with its move. Drafts show what will be written.
    let draft = vec![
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
    ];
    assert_eq!(stream_errors(&catalog(), &draft), Vec::<String>::new());
    let plan = vec![json!({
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
    })];
    assert_eq!(stream_errors(&catalog(), &plan), Vec::<String>::new());
}

#[test]
fn invented_things_are_refused() {
    let c = catalog();
    // An unknown component is dropped, not drawn.
    let unknown = vec![json!({
        "version": "1.0",
        "createSurface": {"surfaceId": "x", "components": [
            {"id": "root", "component": "Calendar"}]}
    })];
    assert!(
        stream_errors(&c, &unknown)
            .iter()
            .any(|e| e.contains("not in the catalog"))
    );
    // A label the model invented is not the table's word.
    let mut words = room_stream();
    words[0]["createSurface"]["components"][1]["label"] = json!("Hold it, please");
    assert!(
        stream_errors(&c, &words)
            .iter()
            .any(|e| e.contains("the table says Hold"))
    );
    // The reason goes missing: the line beside the button is not owed.
    let mut note = room_stream();
    note[0]["createSurface"]["components"][1]
        .as_object_mut()
        .unwrap()
        .remove("note");
    assert!(
        stream_errors(&c, &note)
            .iter()
            .any(|e| e.contains("shows the line wrong"))
    );
    // An act carries only what its row says: start carries nothing.
    let start = vec![json!({
        "version": "1.0",
        "createSurface": {"surfaceId": "y", "components": [
            {"id": "root", "component": "Card", "children": ["a"]},
            {"id": "a", "component": "Act", "label": "Approve",
             "action": {"event": {"name": "start", "context": {"reason": "x"}}}}]}
    })];
    assert!(
        stream_errors(&c, &start)
            .iter()
            .any(|e| e.contains("the table does not"))
    );
    // An answer act cannot carry words of its own.
    let answer = vec![json!({
        "version": "1.0",
        "createSurface": {"surfaceId": "z", "components": [
            {"id": "root", "component": "Card", "children": ["a"]},
            {"id": "a", "component": "Act", "label": "Merge it now",
             "note": {"@path": "/question"},
             "action": {"event": {"name": "answer", "context": {"choice": "yes"}}}}]}
    })];
    assert!(
        stream_errors(&c, &answer)
            .iter()
            .any(|e| e.contains("bind its label"))
    );
    // A property the kind does not have, and a function it does not know.
    let mut extra = room_stream();
    extra[0]["createSurface"]["components"][2]["href"] = json!("https://example.invalid");
    assert!(
        stream_errors(&c, &extra)
            .iter()
            .any(|e| e.contains("no property href"))
    );
    let mut call = room_stream();
    call[2]["updateComponents"]["components"][0]["text"]["@call"] = json!("runShellCommand");
    assert!(
        stream_errors(&c, &call)
            .iter()
            .any(|e| e.contains("runShellCommand is not in the catalog"))
    );
    // A reply set of four traps the person.
    let mut four = room_stream();
    four[0]["createSurface"]["components"]
        .as_array_mut()
        .unwrap()
        .push(json!(
        {"id": "r-4", "component": "Reply", "label": "And one more"}));
    four[0]["createSurface"]["components"][0]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!("r-4"));
    assert!(
        stream_errors(&c, &four)
            .iter()
            .any(|e| e.contains("three at most"))
    );
    // Without a root the stream draws nothing.
    let orphan = vec![json!({
        "version": "1.0",
        "createSurface": {"surfaceId": "o", "components": [
            {"id": "a", "component": "Act", "label": "Approve",
             "action": {"event": {"name": "start"}}}]}
    })];
    assert!(
        stream_errors(&c, &orphan)
            .iter()
            .any(|e| e.contains("roots"))
    );
    // A child named for a component the stream never sends.
    let mut dangling = room_stream();
    dangling[0]["createSurface"]["components"][0]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!("gone"));
    assert!(
        stream_errors(&c, &dangling)
            .iter()
            .any(|e| e.contains("no component of the stream"))
    );
}
