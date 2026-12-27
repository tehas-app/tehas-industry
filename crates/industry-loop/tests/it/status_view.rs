//! The view `industry status --json` prints, held to its schema and sample in
//! `api/`: the samples are valid, the view of a snapshot made from the sample
//! is the sample, and a reader refuses a version it does not know. That the
//! command prints it is status_view_command.rs, in industry.

use industry_loop::status::{API, SkillRepo, Snapshot, View};
use serde_json::Value;
use testing::check;

const SCHEMA: &str = include_str!("../../../../api/status.schema.json");
const SAMPLE: &str = include_str!("../../../../api/status.sample.json");
const RECORDS: &str = include_str!("../../../../api/status.records.json");
const VIEW_LISTS_SCHEMA: &str = include_str!("../../../../api/view-list.schema.json");

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("JSON")
}

fn valid(v: &Value) {
    let errors = check(&json(SCHEMA), v);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The sample less what the loop does not keep: the version, which the
/// view adds, the skills repositories, which come from the host's record,
/// and the view lists and the annexes, which the command reads from the
/// poll's file and the settings when it prints the view.
fn snapshot_of_sample() -> (Snapshot, Vec<SkillRepo>, Vec<wire::view_list::Entry>) {
    let mut v = json(SAMPLE);
    let o = v.as_object_mut().unwrap();
    o.remove("api");
    o.remove("apis");
    let repos = serde_json::from_value(o.remove("skill_repos").unwrap()).unwrap();
    let lists = serde_json::from_value(o.remove("view_lists").unwrap()).unwrap();
    o.remove("annexes");
    (serde_json::from_value(v).expect("a snapshot"), repos, lists)
}

/// A later industry may serve an API this one does not know: its status
/// reads all the same, and is valid by this schema.
#[test]
fn a_status_may_name_an_api_this_industry_does_not_know() {
    let mut v = json(SAMPLE);
    v["apis"]["later"] = "4.2".into();
    valid(&v);
    let read: View = serde_json::from_value(v).expect("the view reads");
    assert_eq!(read.apis["later"], "4.2");
    assert_eq!(read.apis["obeya"], json(SAMPLE)["apis"]["obeya"]);
}

#[test]
fn the_samples_are_valid() {
    valid(&json(SAMPLE));
    valid(&json(RECORDS));
    assert_eq!(json(SAMPLE)["api"], API);
}

/// The check is not one that passes everything: a field the schema does
/// not name, another version and a missing field each fail it.
#[test]
fn the_schema_refuses_what_is_not_the_view() {
    let schema = json(SCHEMA);
    let mut extra = json(SAMPLE);
    extra["pools"][0]["factories"][0]["new"] = Value::Bool(true);
    let mut one = json(SAMPLE);
    one["api"] = 1.into();
    let mut lacks = json(SAMPLE);
    lacks["pools"][0]["factories"][1]
        .as_object_mut()
        .unwrap()
        .remove("why");
    let mut no_lists = json(SAMPLE);
    no_lists.as_object_mut().unwrap().remove("view_lists");
    let mut closed = json(SAMPLE);
    closed["view_lists"][0]["new"] = Value::Bool(true);
    let mut no_annexes = json(SAMPLE);
    no_annexes.as_object_mut().unwrap().remove("annexes");
    let mut annex_extra = json(SAMPLE);
    annex_extra["annexes"][0]["new"] = Value::Bool(true);
    let mut annex_lacks = json(SAMPLE);
    annex_lacks["annexes"][0]
        .as_object_mut()
        .unwrap()
        .remove("reachable");
    // The embedded plugins (#2527 A3) are part of the shape: an annex
    // without them, and a plugin with a field of its own, are refused.
    let mut annex_no_plugins = json(SAMPLE);
    annex_no_plugins["annexes"][0]
        .as_object_mut()
        .unwrap()
        .remove("plugins");
    let mut plugin_extra = json(SAMPLE);
    plugin_extra["annexes"][0]["plugins"][0]["new"] = Value::Bool(true);
    let mut annex_no_fault = json(SAMPLE);
    annex_no_fault["annexes"][0]
        .as_object_mut()
        .unwrap()
        .remove("plugins_fault");
    let mut no_digest = json(SAMPLE);
    no_digest["annexes"][0]["plugins"][0]
        .as_object_mut()
        .unwrap()
        .remove("digest");
    for (what, v) in [
        ("extra", extra),
        ("one", one),
        ("lacks", lacks),
        ("no view lists", no_lists),
        ("a new entry field", closed),
        ("no annexes", no_annexes),
        ("a new annex field", annex_extra),
        ("an annex without reachable", annex_lacks),
        ("an annex without plugins", annex_no_plugins.clone()),
        ("an annex without plugins_fault", annex_no_fault.clone()),
        ("a new plugin field", plugin_extra),
        ("a plugin without its digest", no_digest),
    ] {
        assert!(!check(&schema, &v).is_empty(), "{what} passed");
    }
    // The Rust reader insists on both as the schema does: an annex without
    // its plugins, or without its plugins fault, is no view (#2527 A3).
    for (what, v) in [
        ("an annex without plugins", annex_no_plugins),
        ("an annex without plugins_fault", annex_no_fault),
    ] {
        assert!(
            serde_json::from_value::<View>(v).is_err(),
            "the reader took {what}"
        );
    }
}

/// Every field of the sample goes through the loop's snapshot and comes
/// out of the view as it went in, the view lists as the command sets them
/// at its edge, and the view prints nothing the sample lacks.
#[test]
fn the_view_of_the_sample_s_snapshot_is_the_sample() {
    let (snapshot, repos, lists) = snapshot_of_sample();
    let mut view = View::new(snapshot, repos);
    view.view_lists = lists;
    let mut printed = serde_json::to_value(&view).unwrap();
    // The annexes are the command's to set, as the lists are: the view
    // starts with none, and keeps the sample's whole when it reads them.
    assert_eq!(printed["annexes"], serde_json::json!([]));
    printed["annexes"] = json(SAMPLE)["annexes"].clone();
    assert_eq!(printed, json(SAMPLE));
    let read: View = serde_json::from_value(json(SAMPLE)).expect("the sample reads");
    assert_eq!(
        serde_json::to_value(&read).unwrap(),
        json(SAMPLE),
        "the view did not keep the sample whole"
    );
}

/// A reader of the view, the workshop's or the millwright's, reads the
/// sample, and refuses another version or none rather than guess.
#[test]
fn a_reader_takes_only_its_version() {
    let read = |v: Value| serde_json::from_value::<View>(v);
    assert!(read(json(SAMPLE)).is_ok());
    // Version 1 was industry 1.x's, with the disk guard's frozen cycles.
    for other in [1, 3] {
        let mut v = json(SAMPLE);
        v["api"] = other.into();
        let e = read(v).unwrap_err().to_string();
        assert!(e.contains(&format!("status api {other}")), "{e}");
    }
    let mut none = json(SAMPLE);
    none.as_object_mut().unwrap().remove("api");
    assert!(read(none).is_err(), "no api, no view");
}

/// The schema's list of event names is a copy of `Name::ALL`: the two
/// cannot part unseen.
#[test]
fn the_schema_names_every_event_and_no_other() {
    let names: Vec<&str> = wire::events::Name::ALL
        .iter()
        .copied()
        .map(wire::events::Name::as_str)
        .collect();
    let schema = json(SCHEMA);
    let listed: Vec<&str> = schema["$defs"]["event"]["properties"]["event"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(listed, names);
}

/// The status schema's view shape is a copy of the view list schema's, so
/// the poll's entries always say the views a part's list can hold: the
/// two copies cannot part unseen.
#[test]
fn the_two_schemas_hold_one_view_shape() {
    let status = json(SCHEMA);
    let lists = json(VIEW_LISTS_SCHEMA);
    for def in ["view", "place", "source"] {
        assert_eq!(
            status["$defs"][def], lists["$defs"][def],
            "the {def} parted"
        );
    }
}

/// The text status says the parts' view lists too: one line per entry,
/// the views it keeps, the second of the last good read, and the fault
/// while it lasts. An empty list is nothing said: a workshop that kept
/// no lists prints no heading.
#[test]
fn the_text_status_says_the_view_lists() {
    let (snapshot, repos, _) = snapshot_of_sample();
    let mut view = View::new(snapshot, repos);
    let kept =
        serde_json::from_value::<wire::view_list::Entry>(json(SAMPLE)["view_lists"][0].clone())
            .expect("the sample entry reads");
    let (part, n) = (kept.part.clone(), kept.views.len());
    view.view_lists = vec![kept, wire::view_list::unreadable()];
    let text = industry_loop::status::render(&view, view.at, None);
    assert!(text.contains("view lists:"), "{text}");
    let held = if n == 1 {
        "1 view".to_owned()
    } else {
        format!("{n} views")
    };
    assert!(
        text.contains(&format!("  {part}: {held}, last read ")),
        "{text}"
    );
    assert!(
        text.contains("  workshop: no views, unreadable"),
        "the fault entry said nothing: {text}"
    );
    view.view_lists = Vec::new();
    let text = industry_loop::status::render(&view, view.at, None);
    assert!(!text.contains("view lists:"), "an empty list spoke: {text}");
}

/// The text status lists each annex (#2272): the factories it is on for,
/// its release, whether it answered and the age of its view list, one
/// line each under one heading, read from the view as `--json` prints
/// it. No annexes say nothing.
#[test]
fn the_text_status_lists_each_annex() {
    let mut v = json(SAMPLE);
    let at = v["at"].as_i64().expect("the sample says its turn");
    v["annexes"] = serde_json::json!([
        {"name": "obeya", "factories": ["acme-web", "acme-api"], "release": "v1.1.0",
         "reachable": true, "view_list_at": at - 90, "fault": null,
         "plugins": [], "plugins_fault": null},
        {"name": "yard", "factories": [], "release": null,
         "reachable": false, "view_list_at": null, "fault": "timeout",
         "plugins": [], "plugins_fault": null},
        {"name": "shop", "factories": ["acme-web"], "release": "v2.0.0",
         "reachable": true, "view_list_at": at - 30, "fault": "status 500",
         "plugins": [], "plugins_fault": null},
        {"name": "dock", "factories": ["acme-api"], "release": null,
         "reachable": null, "view_list_at": null, "fault": null,
         "plugins": [], "plugins_fault": null}
    ]);
    let view: View = serde_json::from_value(v).expect("the view reads");
    let text = industry_loop::status::render(&view, at, None);
    for line in [
        "annexes:",
        "  obeya: on for acme-web, acme-api; release v1.1.0; reachable; view list 1m old",
        "  yard: on for no factory; no release run here; not reachable: timeout; no view list read",
        "  shop: on for acme-web; release v2.0.0; reachable, its last ask status 500; view list 30s old",
        "  dock: on for acme-api; no release run here; reachable not known; no view list read",
    ] {
        assert!(text.lines().any(|l| l == line), "{line:?} not in:\n{text}");
    }
    let mut v = json(SAMPLE);
    v["annexes"] = serde_json::json!([]);
    let view: View = serde_json::from_value(v).expect("the view reads");
    let text = industry_loop::status::render(&view, at, None);
    assert!(!text.contains("annexes:"), "no annexes spoke: {text}");
}

/// The records sample read from its bytes as the loop left them: the
/// snapshot the loop keeps types itself from the bytes up, the usage
/// block is the records' own and not the snapshot's way, and every kept
/// field comes out as it went in (#2189).
#[test]
fn the_records_bytes_read_up_to_a_snapshot() {
    let snapshot: Snapshot =
        serde_json::from_slice(RECORDS.as_bytes()).expect("the records bytes read as a snapshot");
    let mut kept = json(RECORDS);
    let o = kept.as_object_mut().unwrap();
    for outside in [
        "api",
        "apis",
        "skill_repos",
        "view_lists",
        "annexes",
        "usage",
    ] {
        assert!(o.remove(outside).is_some(), "the records carry {outside}");
    }
    assert_eq!(serde_json::to_value(&snapshot).unwrap(), kept);
}

/// One adapter row as the factory of the sample would name it: the four
/// reads the view can carry (#2506), each with every field written.
fn adapter_json(read: &str, state: Option<&str>, why: Option<&str>) -> Value {
    serde_json::json!({
        "read": read,
        "tag": (read == "row").then_some("v0.9.0"),
        "commit": (read == "row").then_some("0123456789abcdef0123456789abcdef01234567"),
        "asset_sha256": (read == "row").then_some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
        "component_sha256": (read == "row").then_some("fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"),
        "state": state,
        "why": why,
    })
}

/// The text status names each factory's adapter row (#2506): the row with
/// its tag, pin and state; no row, said as none; and a read that failed,
/// with the reason. A factory not asked yet says nothing, as an old
/// snapshot does: the status never guesses a row.
#[test]
fn the_text_status_names_each_factory_s_adapter_row() {
    let at = json(SAMPLE)["at"]
        .as_i64()
        .expect("the sample says its turn");

    let mut v = json(SAMPLE);
    v["pools"][0]["factories"][0]["adapter"] = adapter_json("row", Some("ready"), None);
    v["pools"][0]["factories"][1]["adapter"] = adapter_json("none", None, None);
    let view: View = serde_json::from_value(v).expect("the view reads");
    let text = industry_loop::status::render(&view, at, None);
    for line in ["adapter v0.9.0 at 0123456789ab, ready", "no adapter row"] {
        assert!(
            text.lines().any(|l| l.trim() == line),
            "{line:?} not in:\n{text}"
        );
    }

    let mut v = json(SAMPLE);
    v["pools"][0]["factories"][0]["adapter"] =
        adapter_json("unreadable", None, Some("tehas plugin: exit 78"));
    let view: View = serde_json::from_value(v).expect("the view reads");
    let text = industry_loop::status::render(&view, at, None);
    assert!(
        text.lines()
            .any(|l| l.trim() == "adapter not read: tehas plugin: exit 78"),
        "the refused read said nothing:\n{text}"
    );

    // Not asked, and an old snapshot that holds no field at all: nothing
    // is said of an adapter.
    for what in ["not_asked", "missing"] {
        let mut v = json(SAMPLE);
        for f in v["pools"][0]["factories"].as_array_mut().unwrap() {
            if what == "not_asked" {
                f["adapter"] = adapter_json("not_asked", None, None);
            } else {
                f.as_object_mut().unwrap().remove("adapter");
            }
        }
        let view: View = serde_json::from_value(v).expect("the view reads");
        let text = industry_loop::status::render(&view, at, None);
        assert!(
            !text.contains("adapter"),
            "{what} spoke of an adapter:\n{text}"
        );
    }
}

/// The adapter row of the factory's view is closed as the annex row's: a
/// field of its own, a field left out, a read of no word and a state the
/// two are not are each refused, by the schema and by the reader alike
/// (#2506).
#[test]
fn the_schema_refuses_an_adapter_row_with_an_unknown_field() {
    let schema = json(SCHEMA);
    let cases = [
        ("an extra field", {
            let mut row = adapter_json("row", Some("ready"), None);
            row["enabled"] = Value::Bool(true);
            row
        }),
        ("a field left out", {
            let mut row = adapter_json("row", Some("ready"), None);
            row.as_object_mut().unwrap().remove("why");
            row
        }),
        ("an unknown read", {
            let mut row = adapter_json("row", Some("ready"), None);
            row["read"] = "maybe".into();
            row
        }),
        (
            "an unknown state",
            adapter_json("row", Some("booting"), None),
        ),
    ];
    for (what, row) in cases {
        let mut v = json(SAMPLE);
        v["pools"][0]["factories"][0]["adapter"] = row.clone();
        assert!(!check(&schema, &v).is_empty(), "{what} passed the schema");
        assert!(
            serde_json::from_value::<View>(v).is_err(),
            "the reader took {what}"
        );
    }
    // The row that is the shape reads through both.
    let mut v = json(SAMPLE);
    v["pools"][0]["factories"][0]["adapter"] = adapter_json("row", Some("refused"), None);
    valid(&v);
    assert!(serde_json::from_value::<View>(v).is_ok());
}

/// The text status prints each annex's embedded plugins after its release
/// (#2527 A3): the names the kept set gave, in its order, each marked
/// when it has been delivered. An annex with none says no plugins words:
/// nothing to say.
#[test]
fn the_text_status_prints_the_embedded_plugins() {
    let mut v = json(SAMPLE);
    let at = v["at"].as_i64().expect("the sample says its turn");
    v["annexes"] = serde_json::json!([
        {"name": "obeya", "factories": ["acme-web"], "release": "v1.1.0",
         "reachable": true, "view_list_at": at - 30, "fault": null,
         "plugins": [{"name": "room", "digest": "a", "delivered": false},
                     {"name": "board", "digest": "b", "delivered": true}],
         "plugins_fault": null},
        {"name": "yard", "factories": [], "release": null,
         "reachable": null, "view_list_at": null, "fault": null, "plugins": [],
         "plugins_fault": null},
        {"name": "shed", "factories": [], "release": "v2.0.0",
         "reachable": null, "view_list_at": null, "fault": null, "plugins": [],
         "plugins_fault": "vouched.json: does not read as a vouched set"}
    ]);
    let view: View = serde_json::from_value(v).expect("the view reads");
    let text = industry_loop::status::render(&view, at, None);
    for line in [
        "  obeya: on for acme-web; release v1.1.0; plugins room, board (delivered); reachable; view list 30s old",
        "  yard: on for no factory; no release run here; reachable not known; no view list read",
        "  shed: on for no factory; release v2.0.0; plugins not known, the kept vouched set does not read: vouched.json: does not read as a vouched set; reachable not known; no view list read",
    ] {
        assert!(text.lines().any(|l| l == line), "{line:?} not in:\n{text}");
    }
}

/// A door the workshop keeps shut is said last on the annex's line, with
/// why (#3225), and `--json` has the key only then.
#[test]
fn the_text_status_says_a_door_that_is_shut() {
    let mut v = json(SAMPLE);
    let at = v["at"].as_i64().expect("the sample says its turn");
    v["annexes"] = serde_json::json!([
        {"name": "yard", "factories": [], "release": null,
         "reachable": null, "view_list_at": null, "fault": null, "plugins": [],
         "plugins_fault": null, "door_fault": "its key is not there"}
    ]);
    valid(&v);
    let mut view: View = serde_json::from_value(v).expect("the view reads");
    let text = industry_loop::status::render(&view, at, None);
    let line = "  yard: on for no factory; no release run here; reachable not known; no view list read; door shut: its key is not there";
    assert!(text.lines().any(|l| l == line), "{line:?} not in:\n{text}");
    view.annexes[0].door_fault = None;
    let open = serde_json::to_value(&view.annexes[0]).unwrap();
    assert!(open.get("door_fault").is_none(), "{open}");
}
