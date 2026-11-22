//! The label names are tehas's: `queue::ticket::label` names each once, as
//! the vendored `labels.tsv` lists them, and nothing else in the crates'
//! sources spells one out. Industry's own labels, `queue::ticket::industry`,
//! are held apart from that list and spelled out nowhere else either.

use std::fs;
use std::path::{Path, PathBuf};

use queue::ticket::industry;
use queue::ticket::label::{self, ALL};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The names in the first column of the vendored `labels.tsv`, in order.
fn vendored() -> Vec<String> {
    let path = root().join("vendor/tehas/host/labels.tsv");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split('\t').next().unwrap_or("").to_owned())
        .collect()
}

/// The vendored names less [`label::DROPPED_UPSTREAM`]: industry drops a
/// label first, and the file keeps it until the next tehas release is
/// vendored.
fn tsv() -> Vec<String> {
    vendored()
        .into_iter()
        .filter(|l| !label::DROPPED_UPSTREAM.contains(&l.as_str()))
        .collect()
}

#[test]
fn a_label_dropped_upstream_is_still_in_the_vendored_list() {
    let vendored = vendored();
    for l in label::DROPPED_UPSTREAM {
        assert!(
            vendored.iter().any(|v| v == l),
            "{l} is gone from labels.tsv: remove it from label::DROPPED_UPSTREAM"
        );
        assert!(!ALL.contains(&l), "{l} is in label::ALL");
    }
}

#[test]
fn every_label_is_the_vendored_list_in_its_order() {
    let named: Vec<&str> = ALL.to_vec();
    assert_eq!(named, tsv(), "label::ALL differs from labels.tsv");
}

#[test]
fn industry_labels_are_apart_from_the_vendored_list() {
    let tsv = tsv();
    for l in industry::ALL {
        assert!(!ALL.contains(&l), "{l} is in label::ALL");
        assert!(!tsv.iter().any(|t| t == l), "{l} is in labels.tsv");
    }
}

#[test]
fn the_cross_project_hold_needs_both_labels() {
    let held = |ls: &[&str]| industry::held(|l| ls.contains(&l));
    assert!(held(&[industry::IMPROVEMENT, industry::CROSS_PROJECT]));
    assert!(held(&[
        label::READY,
        industry::IMPROVEMENT,
        industry::CROSS_PROJECT
    ]));
    assert!(!held(&[industry::IMPROVEMENT, label::READY]));
    assert!(!held(&[industry::CROSS_PROJECT, label::READY]));
    assert!(!held(&[]));
}

#[test]
fn derived_lists_name_only_known_labels() {
    for l in label::FLOWS.iter().chain(&label::CYCLE) {
        assert!(ALL.contains(l), "{l} is not in label::ALL");
    }
}

#[test]
fn a_lone_blocked_starts_and_one_in_a_flow_does_not() {
    let starts = |ls: &[&str]| label::starts(|l| ls.contains(&l));
    assert!(starts(&[label::READY]));
    assert!(starts(&[label::BLOCKED]));
    assert!(starts(&[label::READY, label::BLOCKED, label::PLAN]));
    for f in label::FLOWS {
        assert!(!starts(&[label::BLOCKED, f]), "{f}");
    }
    assert!(!starts(&[]));
    assert!(!starts(&[label::PLAN]));
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// A label written as its own string literal outside `ticket.rs` is a
/// second place to change when tehas renames it. `epic` is left out: it is
/// a plain word and a JSON key as well. Tests, and the `testing` crate's
/// helpers, may spell labels out, since they check what tehas writes.
#[test]
fn no_source_spells_a_label_out() {
    let ticket = root()
        .join("crates/queue/src/ticket.rs")
        .canonicalize()
        .unwrap();
    let mut files = Vec::new();
    for c in fs::read_dir(root().join("crates")).unwrap() {
        let c = c.unwrap().path();
        // The tests' own helpers, whose fake GitHub answers as tehas labels.
        if c.ends_with("testing") {
            continue;
        }
        let src = c.join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    assert!(!files.is_empty());
    let mut found = Vec::new();
    for f in files {
        if f.canonicalize().unwrap() == ticket {
            continue;
        }
        let text = fs::read_to_string(&f).unwrap();
        for l in ALL
            .iter()
            .chain(&industry::ALL)
            .filter(|l| **l != label::EPIC)
        {
            let quoted = format!("\"{l}\"");
            let escaped = format!("\\\"{l}\\\"");
            if text.contains(&quoted) || text.contains(&escaped) {
                found.push(format!("{}: {l}", f.display()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "use queue::ticket::label:\n{}",
        found.join("\n")
    );
}

/// A text names a label by its const, and the label is filled in when the
/// text is built; the rest of the text stays as it is.
#[test]
fn fill_puts_each_label_where_its_const_is_named() {
    const TEXT: &str = queue::fill!("`{label::READY}`, {label::NEEDS_PERSON}; {project} <label>");
    assert_eq!(
        TEXT,
        "`tehas:ready`, needs-human-attention; {project} <label>"
    );
    assert_eq!(
        queue::fill!("{label::REFINED}{label::REFINE}"),
        "tehas:refinedtehas:refine"
    );
    assert_eq!(queue::fill!("no label here"), "no label here");
    assert_eq!(queue::fill!(""), "");
}
