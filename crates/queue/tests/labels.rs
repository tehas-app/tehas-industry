//! The label names are tehas's: `queue::ticket::label` names each once, as
//! the vendored `labels.tsv` lists them, and nothing else in the crates'
//! sources spells one out.

use std::fs;
use std::path::{Path, PathBuf};

use queue::ticket::label::{self, ALL};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The names in the first column of the vendored `labels.tsv`, in order.
fn tsv() -> Vec<String> {
    let path = root().join("vendor/tehas/host/labels.tsv");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split('\t').next().unwrap_or("").to_owned())
        .collect()
}

#[test]
fn every_label_is_the_vendored_list_in_its_order() {
    let named: Vec<&str> = ALL.to_vec();
    assert_eq!(named, tsv(), "label::ALL differs from labels.tsv");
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
    assert!(starts(&[label::BLOCKED, label::URGENT]));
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
        for l in ALL.iter().filter(|l| **l != label::EPIC) {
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
