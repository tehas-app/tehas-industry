//! The adapter's reading of today's GitHub text (`github_client::legacy`):
//! 1.0's blocked marker rules, 1.0's hold comment as a project marker, and
//! labels as marks. A hold comment, a label and a marker an install wrote
//! before still read.

use std::num::NonZeroU64;

use github_client::legacy::{blocked, is_open, label_of, mark_of, marks, read, write};
use queue::ticket::{industry, label};
use tehas_ports::{Act, Choice, Mark, MarkName, Marker, MarkerKind, Ref, State, TicketKey, laws};

fn on(ns: &[u64]) -> Marker {
    Marker::Blocked {
        by: ns
            .iter()
            .map(|n| Ref::Here(TicketKey::Number(NonZeroU64::new(*n).unwrap())))
            .collect(),
    }
}

fn bare(read: Option<Marker>) -> Marker {
    Marker::Bare {
        kind: MarkerKind::Blocked,
        read: read.map(Box::new),
    }
}

const UNREADABLE: Marker = Marker::Unreadable {
    kind: MarkerKind::Blocked,
};

#[test]
fn blocked_markers_read_by_one_rule_set() {
    assert_eq!(blocked("<!-- tehas:blocked by=12,34 -->"), [on(&[12, 34])]);
    assert_eq!(
        blocked("tehas:blocked by=12,34"),
        [bare(Some(on(&[12, 34])))]
    );
    assert_eq!(
        blocked("Waits. tehas:blocked by=12,34\nmore"),
        [bare(Some(on(&[12, 34])))]
    );
    assert!(blocked("no marker").is_empty());
    assert!(blocked("the `tehas:blocked by=` marker").is_empty());
    let twenty: Vec<String> = (1..=20).map(|n| n.to_string()).collect();
    let all: Vec<u64> = (1..=20).collect();
    assert_eq!(
        blocked(&format!("<!-- tehas:blocked by={} -->", twenty.join(","))),
        [on(&all)]
    );
    assert_eq!(
        blocked("tehas:blocked by=999999999"),
        [bare(Some(on(&[999_999_999])))]
    );
    for bad in [
        "<!-- tehas:blocked by=2 and 3 -->",
        "<!-- tehas:blocked by=2",
        "<!-- tehas:blocked by=#12 -->",
        "<!-- tehas:blocked by= 12 -->",
        "<!-- tehas:blocked -->",
        "<!-- tehas:blocked by=012 -->",
        "<!-- tehas:blocked by=1,,2 -->",
        "<!-- tehas:blocked by=1234567890 -->",
        "the `<!-- tehas:blocked by=` marker",
    ] {
        assert_eq!(blocked(bad), [UNREADABLE], "{bad}");
    }
    for bad in [
        "tehas:blocked by=,",
        "tehas:blocked by=012",
        "tehas:blocked by=1,02",
        "tehas:blocked by=1,,2",
        "tehas:blocked by=1,",
        "tehas:blocked by=1234567890",
        "tehas:blocked by=12.",
        "tehas:blocked by=12abc",
        "tehas:blocked by=1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21",
    ] {
        assert_eq!(blocked(bad), [bare(None)], "{bad}");
    }
    assert_eq!(
        blocked("tehas:blocked by=5 <!-- tehas:blocked by=05 --> <!-- tehas:blocked by=6 -->"),
        [bare(Some(on(&[5]))), UNREADABLE, on(&[6])]
    );
}

fn hold() -> MarkName {
    MarkName::new("industry:hold").unwrap()
}

/// A 1.0.x hold comment reads as the project marker `industry:hold`, its
/// fields as written, and the rest of the comment as its body.
#[test]
fn a_one_zero_hold_comment_reads_as_a_project_marker() {
    let (m, body) = read(
        "<!-- industry:hold by=janit waited_on=1,2 -->\nHeld by janit: later It waited on #1 and #2.\n\nAdd `tehas:ready` again to release it.",
        &[&hold()],
    );
    assert_eq!(
        m,
        [Marker::Project {
            name: hold(),
            key: None,
            fields: vec![
                ("by".into(), "janit".into()),
                ("waited_on".into(), "1,2".into())
            ],
        }]
    );
    assert!(body.starts_with("Held by janit: later"), "{body}");
    // The same comment as GitHub's web editor keeps it, with CRLF endings.
    let (crlf, body) = read(
        "<!-- industry:hold by=janit waited_on=1,2 -->\r\nHeld by janit: later\r\n",
        &[&hold()],
    );
    assert_eq!(crlf, m);
    assert!(body.starts_with("Held by janit: later"), "{body}");
    let unreadable = Marker::Unreadable {
        kind: MarkerKind::Project(hold()),
    };
    for text in [
        "\n<!-- industry:hold by=janit -->\nHeld by janit: later",
        "> <!-- industry:hold by=janit -->\n> Held by janit: later",
        "<!-- industry:hold by=janit",
        "<!-- industry:hold by janit -->",
    ] {
        assert_eq!(
            read(text, &[&hold()]).0,
            std::slice::from_ref(&unreadable),
            "{text:?}"
        );
    }
    for text in [
        "Held by janit: later",
        "",
        "We talked about `<!-- industry:hold by=janit -->` here.",
        "first\n<!-- industry:hold by=janit -->\nHeld by janit: later",
    ] {
        assert!(read(text, &[&hold()]).0.is_empty(), "{text:?}");
    }
}

/// A project marker is written as 1.0 wrote a hold, and reads back.
#[test]
fn a_project_marker_writes_as_it_reads() {
    let m = Marker::Project {
        name: hold(),
        key: None,
        fields: vec![
            ("by".into(), "janit".into()),
            ("waited_on".into(), "4".into()),
        ],
    };
    let text = write("Held by janit: later", std::slice::from_ref(&m)).unwrap();
    assert_eq!(
        text,
        "<!-- industry:hold by=janit waited_on=4 -->\nHeld by janit: later"
    );
    assert_eq!(
        read(&text, &[&hold()]),
        (vec![m], "Held by janit: later".to_owned())
    );
    let spaced = Marker::Project {
        name: hold(),
        key: None,
        fields: vec![("by".into(), "a b".into())],
    };
    assert_eq!(write("x", &[spaced]), None);
    assert_eq!(write("x", &[UNREADABLE]), None);
    assert_eq!(write("x", &[]).as_deref(), Some("x"));
}

/// A quoted blocked marker reads as 1.0 read it: a hold reads only the
/// wrapped form, and a quote takes nothing from it. The ports' law
/// `markers::a_quoted_marker_is_no_marker` applies to the adapter's reader
/// at slice 18, when the queue reads WorkItem's markers.
#[test]
fn a_marker_in_a_quote_reads_as_one_zero_read_it() {
    assert_eq!(blocked("> <!-- tehas:blocked by=7 -->"), [on(&[7])]);
}

#[test]
fn labels_read_as_their_marks() {
    let ready = label_of(&Mark::Act(Act::Approve));
    assert!(!ready.is_empty());
    assert_eq!(mark_of(&ready), Mark::Act(Act::Approve));
    assert_eq!(
        mark_of("cross-project"),
        Mark::Project(MarkName::new("cross-project").unwrap())
    );
    assert_eq!(mark_of("ä"), Mark::Unknown);
    assert_eq!(label_of(&Mark::Epic), "epic");
    let running = label_of(&Mark::State(State::Running));
    assert_eq!(
        marks([ready.as_str(), running.as_str()]),
        [Mark::Act(Act::Approve), Mark::State(State::Running)]
    );
    assert_eq!(is_open(&serde_json::json!("OPEN")), Some(true));
    assert_eq!(is_open(&serde_json::json!("CLOSED")), Some(false));
    assert_eq!(is_open(&serde_json::Value::Null), None);
}

/// Each of the queue's label consts, the words `queue::fill!` puts in a
/// text and the writers not yet on the ports send, is the adapter's label
/// for its mark, from the vendored table, and every factory mark has one.
/// A label tehas adds, renames or drops fails here until the const follows.
#[test]
fn the_queues_labels_are_the_adapters_words() {
    let pairs = [
        (label::READY, Mark::Act(Act::Approve)),
        (label::RUNNING, Mark::State(State::Running)),
        (label::AWAITING_MERGE, Mark::State(State::AwaitingMerge)),
        (label::SHIPPED, Mark::State(State::Shipped)),
        (label::PAUSE, Mark::Act(Act::Pause)),
        (label::NEEDS_PERSON, Mark::State(State::NeedsPerson)),
        (label::QUESTION, Mark::State(State::Question)),
        (label::PLAN, Mark::Act(Act::Plan)),
        (label::REFINE, Mark::Act(Act::Refine)),
        (label::PLANNING, Mark::State(State::Planning)),
        (label::REPLACED, Mark::State(State::Replaced)),
        (label::REFINED, Mark::State(State::Refined)),
        (label::ESCALATED, Mark::State(State::Escalated)),
        (label::LEAN, Mark::Choice(Choice::Lean)),
        (label::CLASSIC, Mark::Choice(Choice::Classic)),
        (label::BLOCKED, Mark::Act(Act::Block)),
        (label::REFRESHING, Mark::State(State::Refreshing)),
        (label::EPIC, Mark::Epic),
        (label::FINISH, Mark::Act(Act::Finish)),
        (label::IMPROVEMENT, Mark::State(State::Proposal)),
    ];
    for (l, m) in &pairs {
        assert_eq!(label_of(m), *l, "{m:?}");
        assert_eq!(&mark_of(l), m, "{l}");
    }
    let factory = laws::marks::factory_marks();
    assert_eq!(factory.len(), pairs.len());
    for m in &factory {
        assert!(pairs.iter().any(|(_, p)| p == m), "{m:?} has no const");
    }
}

/// Industry's own labels are no label of tehas's: each reads as a project's
/// own mark, the one `queue::ticket::industry::mark` makes.
#[test]
fn industry_labels_are_apart_from_the_vendored_table() {
    for l in industry::ALL.iter().chain(&[
        industry::CONCIERGE,
        industry::OM,
        industry::FROM_MILLWRIGHT,
        industry::UNTRIAGED,
        industry::SECURITY,
    ]) {
        assert_eq!(mark_of(l), industry::mark(l), "{l}");
        assert!(matches!(mark_of(l), Mark::Project(_)), "{l}");
    }
}

/// A phase label of a plugin is a project's own mark, which the queue reads
/// as a phase by its name.
#[test]
fn a_plugins_phase_label_is_a_project_mark() {
    let phase = format!("{}audit-review", label::PHASE);
    let m = marks([phase.as_str()]);
    assert_eq!(queue::ticket::label::phase(&m), Some(phase.as_str()));
}
