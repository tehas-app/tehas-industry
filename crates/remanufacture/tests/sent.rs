//! The record of what was sent, and the rule that a module is not sent
//! again until it changes.

use std::collections::BTreeMap;

use remanufacture::sent::{Record, Sent, backlog_number, is_module_path, mark, unchanged};
use remanufacture::{At, Module, Report, Rule, rank, table};

const DAY: i64 = 86_400;
const NOW: i64 = 1_800_000_000;

fn sent(tree: &str, backlog: u64) -> Sent {
    Sent {
        tree: tree.into(),
        commit: "c0ffee".into(),
        at: "tag v1.0.0".into(),
        backlog,
        time: NOW - DAY,
    }
}

fn record(entries: &[(&str, Sent)]) -> Record {
    Record {
        factory: "tehas".into(),
        modules: entries
            .iter()
            .map(|(m, s)| ((*m).to_owned(), s.clone()))
            .collect(),
    }
}

fn module(path: &str, lines: u64, idle_days: i64) -> Module {
    Module {
        path: path.into(),
        files: 1,
        lines,
        last_commit: Some(NOW - idle_days * DAY),
        recent_commits: 0,
        referenced_by: 1,
    }
}

fn trees(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(m, t)| ((*m).to_owned(), (*t).to_owned()))
        .collect()
}

#[test]
fn a_module_sent_is_not_sent_again_while_its_tree_is_the_same() {
    let r = record(&[("crates/old", sent("aaa", 12))]);
    assert_eq!(
        unchanged(&r, "crates/old", "aaa").map(|s| s.backlog),
        Some(12)
    );
}

#[test]
fn a_module_whose_tree_changed_may_be_sent_again() {
    let r = record(&[("crates/old", sent("aaa", 12))]);
    assert_eq!(unchanged(&r, "crates/old", "bbb"), None);
}

#[test]
fn a_module_never_sent_may_be_sent() {
    let r = record(&[("crates/old", sent("aaa", 12))]);
    assert_eq!(unchanged(&r, "crates/other", "aaa"), None);
    assert_eq!(unchanged(&Record::default(), "crates/old", "aaa"), None);
}

#[test]
fn mark_names_the_backlog_issue_of_each_module_sent_and_unchanged() {
    let mut ranked = rank(
        &[
            module("crates/old", 100, 300),
            module("crates/changed", 90, 300),
            module("crates/fresh", 10, 1),
        ],
        NOW,
        Rule::default(),
    );
    let r = record(&[
        ("crates/old", sent("aaa", 12)),
        ("crates/changed", sent("ccc", 13)),
    ]);
    mark(
        &mut ranked,
        &r,
        &trees(&[("crates/old", "aaa"), ("crates/changed", "ddd")]),
    );
    let got: Vec<(&str, Option<u64>)> = ranked
        .iter()
        .map(|m| (m.module.path.as_str(), m.sent))
        .collect();
    assert_eq!(
        got,
        [
            ("crates/old", Some(12)),
            ("crates/changed", None),
            ("crates/fresh", None),
        ]
    );
}

#[test]
fn a_module_with_no_tree_now_is_not_called_sent() {
    let mut ranked = rank(&[module("crates/old", 100, 300)], NOW, Rule::default());
    let r = record(&[("crates/old", sent("aaa", 12))]);
    mark(&mut ranked, &r, &BTreeMap::new());
    assert_eq!(ranked[0].sent, None);
}

#[test]
fn the_table_and_json_show_what_was_sent() {
    let mut modules = rank(
        &[module("crates/old", 100, 300), module("crates/new", 10, 2)],
        NOW,
        Rule::default(),
    );
    mark(
        &mut modules,
        &record(&[("crates/old", sent("aaa", 12))]),
        &trees(&[("crates/old", "aaa")]),
    );
    let r = Report {
        factory: "tehas".into(),
        repo: "acme/app".into(),
        at: At {
            kind: "tag",
            name: "v1.2.3".into(),
            commit: "0123456789abcdef".into(),
        },
        depth: 2,
        now: NOW,
        modules,
    };
    let t = table(&r);
    let lines: Vec<&str> = t.lines().collect();
    assert!(lines[1].ends_with("sent"), "{t}");
    assert!(
        lines[2].contains("crates/old") && lines[2].ends_with("#12"),
        "{t}"
    );
    assert!(lines[3].ends_with("remanufacture"), "{t}");
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["modules"][0]["sent"], 12);
    assert!(json["modules"][1].get("sent").is_none());
}

#[test]
fn a_backlog_number_is_a_positive_integer() {
    assert_eq!(backlog_number("12"), Some(12));
    assert_eq!(backlog_number("1"), Some(1));
    for bad in [
        "",
        "0",
        "00",
        "-1",
        "+1",
        "#12",
        "1.5",
        "12a",
        " 12",
        "99999999999999999999",
    ] {
        assert_eq!(backlog_number(bad), None, "{bad:?}");
    }
}

#[test]
fn module_paths_are_relative_directories_or_the_root() {
    for ok in [".", "src", "crates/old", "a-b/c_d"] {
        assert!(is_module_path(ok), "{ok:?}");
    }
    for bad in ["", "/src", "src/", "a//b", "./src", "a/../b", "..", "a/./b"] {
        assert!(!is_module_path(bad), "{bad:?}");
    }
}

#[test]
fn a_record_reads_back_and_refuses_fields_it_does_not_know() {
    let r = record(&[("crates/old", sent("aaa", 12))]);
    let text = serde_json::to_string(&r).unwrap();
    assert_eq!(serde_json::from_str::<Record>(&text).unwrap(), r);
    let extra = text.replacen("{", "{\"other\":1,", 1);
    assert!(serde_json::from_str::<Record>(&extra).is_err());
    assert!(serde_json::from_str::<Record>("{}").is_err());
}
