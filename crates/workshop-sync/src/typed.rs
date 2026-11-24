//! The one place workshop-sync turns today's GitHub reads, serde_json
//! values from its GraphQL and REST answers, into the typed inputs the
//! queue core takes: marks for labels, tehas-ports' markers for a comment's
//! text, the hold's comments, and the "blocked by" links. The words are the
//! adapter's (`github_client::legacy`); this only walks the answer.
//!
//! A stand-in for one lane (plan, I4, slice 6): slice 18 reads the queue as
//! `Board::open_work`, whose WorkItem carries marks and markers already,
//! and deletes this module.

use std::collections::BTreeSet;

use github_client::legacy;
use queue::blocked::{Link, Linked, Note};
use queue::ticket::{self, Source, Step};
use serde_json::Value;
use tehas_ports::{Mark, MarkName, Marker};

fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

/// The marks of a node's labels, in their order.
pub(crate) fn marks(labels: &BTreeSet<&str>) -> Vec<Mark> {
    legacy::marks(labels.iter().copied())
}

/// Whether `label` is one of tehas's own, by the adapter's words, and not a
/// project's.
pub(crate) fn is_tehas(label: &str) -> bool {
    !matches!(legacy::mark_of(label), Mark::Project(_) | Mark::Unknown)
}

/// Who changed `label`, by its mark.
pub(crate) fn source_of(label: &str, actor: Option<&str>, app: &str) -> Source {
    ticket::source_of(&legacy::mark_of(label), actor, app)
}

/// The blocked markers of each comment of a node, oldest first, by any
/// account.
pub(crate) fn comment_markers(issue: &Value) -> Vec<Vec<Marker>> {
    nodes(&issue["comments"])
        .map(|c| legacy::blocked(c["body"].as_str().unwrap_or("")))
        .collect()
}

/// The blocked markers of a node's body.
pub(crate) fn body_markers(issue: &Value) -> Vec<Marker> {
    legacy::blocked(issue["body"].as_str().unwrap_or(""))
}

/// Each comment of a node as a hold reads it: its author, its editor and
/// its blocked markers.
pub(crate) fn notes(issue: &Value) -> Vec<Note> {
    let login = |v: &Value| v["login"].as_str().map(str::to_owned);
    nodes(&issue["comments"])
        .map(|c| Note {
            author: login(&c["author"]),
            edited: !c["editor"].is_null(),
            editor: login(&c["editor"]),
            markers: legacy::blocked(c["body"].as_str().unwrap_or("")),
        })
        .collect()
}

/// A node's links, read with `blockedBy { totalCount nodes { number state
/// repository { nameWithOwner } } }`. A missing list, or one cut short of
/// its count, is not whole.
pub(crate) fn linked(issue: &Value) -> Linked {
    let list = &issue["blockedBy"];
    let whole = match (list["totalCount"].as_u64(), list["nodes"].as_array()) {
        (Some(total), Some(read)) => total <= read.len() as u64,
        _ => false,
    };
    Linked {
        links: links(issue),
        whole,
    }
}

/// Every link a node's read gave, whole or not.
pub(crate) fn links(issue: &Value) -> Vec<Link> {
    nodes(&issue["blockedBy"])
        .map(|b| Link {
            number: b["number"].as_u64(),
            open: legacy::is_open(&b["state"]),
            repo: b["repository"]["nameWithOwner"].as_str().map(str::to_owned),
        })
        .collect()
}

/// A comment's text as a hold reads it: its hold marker, if it opens with
/// one, and its text after the marker's line.
pub(crate) fn hold_text(text: &str) -> (Vec<Marker>, String) {
    match MarkName::new(ticket::HOLD) {
        Ok(name) => legacy::read(text, &[&name]),
        Err(_) => (Vec::new(), text.to_owned()),
    }
}

/// The comment a step posts, its markers written in as the adapter writes
/// them. None when one of them cannot be written.
pub(crate) fn comment(step: &Step) -> Option<String> {
    legacy::write(&step.comment, &step.markers)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1.0.x hold comment, as an install wrote it, still holds: the
    /// adapter's words read its marker, and the queue's rule reads the hold.
    #[test]
    fn a_one_zero_hold_comment_still_holds() {
        let (body, marker) = ticket::hold("janit", "later", &[4, 5]);
        let mut step = ticket::act(
            &ticket::Ticket::Queued,
            &ticket::Action::Log { text: "x".into() },
            "janit",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        step.comment = body;
        step.markers = vec![marker];
        let text = comment(&step).unwrap_or_default();
        let (markers, body) = hold_text(&text);
        let said = [ticket::Said {
            at: 1,
            author: "janit",
            markers: &markers,
            body: &body,
        }];
        let h = ticket::hold_live(&said, None).unwrap_or_else(|| panic!("{text}"));
        assert_eq!((h.by.as_str(), h.reason.as_str()), ("janit", "later"));
        assert_eq!(h.waited_on, [4, 5]);
    }

    #[test]
    fn labels_read_as_marks() {
        let labels = BTreeSet::from([ticket::label::READY, "area: docs"]);
        let m = marks(&labels);
        assert_eq!(m.len(), 2);
        assert!(m.contains(&Mark::Act(tehas_ports::Act::Approve)));
        assert!(is_tehas(ticket::label::READY));
        assert!(!is_tehas("area: docs"));
    }
}
