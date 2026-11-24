//! The label names are tehas's: `queue::ticket::label` names each once,
//! and nothing else in the crates' sources spells one out. Industry's own
//! labels, `queue::ticket::industry`, are spelled out nowhere else either.
//! The rules read marks; the adapter's tests hold each label here to the
//! vendored table's word for its mark (github-client's `tests/it/legacy.rs`).

use std::fs;
use std::path::{Path, PathBuf};

use queue::ticket::industry;
use queue::ticket::label;
use tehas_ports::{Act, Mark, MarkName, State, laws};

/// Every label const of `queue::ticket::label`.
const ALL: [&str; 20] = [
    label::READY,
    label::RUNNING,
    label::AWAITING_MERGE,
    label::SHIPPED,
    label::PAUSE,
    label::NEEDS_PERSON,
    label::QUESTION,
    label::PLAN,
    label::REFINE,
    label::PLANNING,
    label::REPLACED,
    label::REFINED,
    label::ESCALATED,
    label::LEAN,
    label::CLASSIC,
    label::BLOCKED,
    label::REFRESHING,
    label::EPIC,
    label::FINISH,
    label::IMPROVEMENT,
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn the_cross_project_hold_needs_both_marks() {
    let proposal = Mark::State(State::Proposal);
    let cross = industry::mark(industry::CROSS_PROJECT);
    let ready = Mark::Act(Act::Approve);
    let held = |ms: &[Mark]| industry::held(|m| ms.contains(m));
    assert!(held(&[proposal.clone(), cross.clone()]));
    assert!(held(&[ready.clone(), proposal.clone(), cross.clone()]));
    assert!(!held(&[proposal, ready.clone()]));
    assert!(!held(&[cross, ready]));
    assert!(!held(&[]));
}

#[test]
fn industry_labels_are_project_marks() {
    for l in industry::ALL
        .iter()
        .chain(&[
            industry::CONCIERGE,
            industry::OM,
            industry::FROM_MILLWRIGHT,
            industry::UNTRIAGED,
            industry::SECURITY,
        ])
        .copied()
        .chain([
            industry::om("p1").as_str(),
            industry::component("web").as_str(),
            industry::severity("high").as_str(),
        ])
    {
        assert_eq!(
            industry::mark(l),
            Mark::Project(MarkName::new(l).unwrap()),
            "{l}"
        );
    }
    assert_eq!(industry::mark(""), Mark::Unknown);
}

#[test]
fn derived_lists_name_only_factory_marks() {
    let marks = laws::marks::factory_marks();
    for m in label::FLOWS
        .iter()
        .chain(&label::CYCLE)
        .chain(&queue::ticket::FACTORY_MARKS)
    {
        assert!(marks.contains(m), "{m:?} is not a factory mark");
    }
}

#[test]
fn a_lone_blocked_starts_and_one_in_a_flow_does_not() {
    let starts = |ms: &[Mark]| label::starts(|m| ms.contains(m));
    let ready = Mark::Act(Act::Approve);
    let blocked = Mark::Act(Act::Block);
    let plan = Mark::Act(Act::Plan);
    assert!(starts(std::slice::from_ref(&ready)));
    assert!(starts(std::slice::from_ref(&blocked)));
    assert!(starts(&[ready, blocked.clone(), plan.clone()]));
    for f in label::FLOWS {
        assert!(!starts(&[blocked.clone(), f.clone()]), "{f:?}");
    }
    assert!(!starts(&[]));
    assert!(!starts(&[plan]));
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
