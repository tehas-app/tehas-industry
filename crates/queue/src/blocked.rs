//! The one reading of what blocks an issue (issue #823): what a
//! `tehas:blocked` marker names, what an epic's comments give as its parts,
//! what holds a blocked issue, and its native "blocked by" links. Every part
//! of industry that reads a marker or a link reads it here: the queue, the
//! ticket page and its history, the fields and the millwright's epic chain.
//! One difference stays: the chain reads the newest marker by any account,
//! since it does not know the accounts tehas counts, where the queue reads
//! only theirs ([`held_by`]).
//!
//! tehas owns the hold: its dispatcher holds an issue on its marker
//! (`blocked_ok`) and on its links (`links_ok`), and a factory run on its own
//! keeps both (owner, 2026-11-12, #1001, X-6). What is read here mirrors
//! them only so industry never ranks, orders or offers Start for an issue
//! the factory would hold.
//!
//! Pure (AGENTS.md rule 4): the caller reads the issue from GitHub.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::Unnamed;
use crate::ticket::label::BLOCKED;

/// What follows `tehas:blocked` in a marker, before its list.
const BY: &str = " by=";
/// The HTML comment a marker may be written in. It is not required.
const WRAP: &str = "<!-- ";
const WRAP_END: &str = " -->";
/// tehas reads up to 20 numbers from a marker.
const MARKER_MAX: usize = 20;

/// The nodes of a GraphQL connection, none when it is missing.
fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

/// What a text says with its blocked marker.
#[derive(Debug, PartialEq, Eq)]
pub enum Marker {
    /// It carries no marker.
    None,
    /// The numbers of its marker.
    On(Vec<u64>),
    /// It carries a marker whose list does not read. This is not the same
    /// as no marker: someone meant to name blockers, and nobody can see them.
    Unreadable,
}

/// Which markers a reader takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    /// Only wrapped ones, as the dispatcher's `blockers` does for a hold.
    Wrapped,
    /// Bare ones too, for an epic's parts.
    Any,
}

/// The one reading of a blocked marker, for an epic's parts and for a
/// hold alike. The rules:
///
/// - The marker is `tehas:blocked by=` and a list of numbers and commas
///   right after it. A bare mention followed by no number or comma is prose
///   naming the marker, not one.
/// - When the marker opens with `<!-- `, ` -->` must follow the list. A
///   bare list must end the text or be followed by white space. A hold reads
///   only wrapped markers, as the dispatcher does (`Reads::Wrapped`); an
///   epic's parts read bare ones too (`Reads::Any`).
/// - A wrapped `<!-- tehas:blocked` is always a marker, even with no
///   ` by=` or no list after it: the dispatcher counts it as one.
/// - Each number is 1 to 9 digits with no leading zero, and no part is
///   empty. `012` is refused rather than read as 12: it is how a
///   hand-edited marker looks when it has gone wrong.
/// - A list longer than `MARKER_MAX` is refused as a whole, never cut:
///   cutting it hides a blocker.
/// - A marker that breaks a rule is skipped, as the dispatcher skips it.
///   The first wrapped marker that reads counts, else the first bare one
///   that reads. When there are markers and none of them reads, the text is
///   `Unreadable`.
pub fn marker(body: &str, reads: Reads) -> Marker {
    let mut seen = false;
    let mut bare = None;
    let mut from = 0;
    while let Some(i) = body[from..].find(BLOCKED) {
        let at = from + i;
        from = at + BLOCKED.len();
        let wrapped = body[..at].ends_with(WRAP);
        if !wrapped && reads == Reads::Wrapped {
            continue;
        }
        let rest = body[from..].strip_prefix(BY).unwrap_or("");
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b',')
            .count();
        if len == 0 && !wrapped {
            continue;
        }
        seen = true;
        let after = &rest[len..];
        let ends = if wrapped {
            after.starts_with(WRAP_END)
        } else {
            after.chars().next().is_none_or(char::is_whitespace)
        };
        let parts: Vec<&str> = rest[..len].split(',').collect();
        let ok = len > 0
            && ends
            && parts.len() <= MARKER_MAX
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.len() <= 9 && !p.starts_with('0'));
        if !ok {
            continue;
        }
        let numbers: Vec<u64> = parts.iter().filter_map(|p| p.parse().ok()).collect();
        if wrapped {
            return Marker::On(numbers);
        }
        bare.get_or_insert(numbers);
    }
    match bare {
        Some(numbers) => Marker::On(numbers),
        None if seen => Marker::Unreadable,
        None => Marker::None,
    }
}

/// What the newest comment with a marker that `counts` says.
pub fn last_marker(issue: &Value, counts: impl Fn(&Value) -> bool) -> Marker {
    nodes(&issue["comments"])
        .filter(|c| counts(c))
        .map(|c| marker(c["body"].as_str().unwrap_or(""), Reads::Any))
        .filter(|m| *m != Marker::None)
        .last()
        .unwrap_or(Marker::None)
}

/// Every issue a blocked marker on `issue` names: each marker of each of its
/// comments read, by any account, and of its body, wrapped or bare, sorted.
/// What the field writer keeps a link the App wrote for (spec
/// `docs/specs/2026-11-05-ticket-state.md`, "Relationships"). It reads far
/// more than a hold does, an old marker too, so a link is kept rather than
/// retracted while anything still names its blocker. None when any marker
/// does not read: someone meant to name blockers, and nobody can see which
/// (AGENTS.md rule 2).
pub fn named(issue: &Value) -> Option<Vec<u64>> {
    let texts = nodes(&issue["comments"])
        .map(|c| c["body"].as_str().unwrap_or(""))
        .chain(std::iter::once(issue["body"].as_str().unwrap_or("")));
    let mut on = BTreeSet::new();
    for text in texts {
        for one in each_marker(text) {
            match marker(one, Reads::Any) {
                Marker::None => {}
                Marker::On(numbers) => on.extend(numbers),
                Marker::Unreadable => return None,
            }
        }
    }
    Some(on.into_iter().collect())
}

/// `text` cut into one piece for each `tehas:blocked` in it, each with its
/// opening `<!-- ` when it has one and up to the next, so [`marker`] reads
/// each on its own rather than the first that reads.
fn each_marker(text: &str) -> Vec<&str> {
    let starts: Vec<usize> = text
        .match_indices(BLOCKED)
        .map(|(at, _)| {
            if text[..at].ends_with(WRAP) {
                at - WRAP.len()
            } else {
                at
            }
        })
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(i, &from)| &text[from..starts.get(i + 1).copied().unwrap_or(text.len())])
        .collect()
}

/// What a hold reads of a blocked issue.
#[derive(Debug, PartialEq, Eq)]
pub enum Held {
    /// The blockers its counted marker names.
    On(Vec<u64>),
    /// Its counted marker does not read.
    Unreadable,
    /// It has no counted marker, for this reason.
    Unnamed(Unnamed),
}

/// What holds a blocked issue, as the dispatcher's `blocked_ok` reads it.
/// It takes the newest comment by one of `markers` that contains
/// `<!-- tehas:blocked`, as the dispatcher picks it, so a comment with only
/// a bare marker never holds and a newer wrapped marker that does not read
/// never falls back to an older one. In that comment it reads only wrapped
/// markers and takes the first that reads, as the dispatcher's `blockers`
/// does. When someone else edited that comment it counts for nothing
/// (`Edited`); a comment none of whose wrapped markers reads is
/// `Unreadable`. The dispatcher does not read the body: it is looked at only
/// to say where a marker went (`InBody`), never to hold.
pub fn held_by(issue: &Value, markers: &BTreeSet<String>) -> Held {
    fn login(v: &Value) -> Option<&str> {
        v["login"].as_str()
    }
    // What the dispatcher's `blocked_ok` looks for to count a comment as a
    // hold: a wrapped marker.
    let counted = format!("{WRAP}{BLOCKED}");
    let Some(newest) = nodes(&issue["comments"])
        .filter(|c| {
            c["body"].as_str().is_some_and(|b| b.contains(&counted))
                && login(&c["author"])
                    .is_some_and(|a| markers.iter().any(|m| crate::login::same_login(m, a)))
        })
        .last()
    else {
        return Held::Unnamed(
            match marker(issue["body"].as_str().unwrap_or(""), Reads::Wrapped) {
                Marker::None => Unnamed::NoMarker,
                Marker::On(_) | Marker::Unreadable => Unnamed::InBody,
            },
        );
    };
    let by_author = match (login(&newest["editor"]), login(&newest["author"])) {
        (Some(e), Some(a)) => crate::login::same_login(e, a),
        (e, a) => e == a,
    };
    if !newest["editor"].is_null() && !by_author {
        return Held::Unnamed(Unnamed::Edited);
    }
    // The comment carries `<!-- tehas:blocked`, which is always a marker, so
    // no reading here is `None`; were it, nothing would read all the same.
    match marker(newest["body"].as_str().unwrap_or(""), Reads::Wrapped) {
        Marker::On(on) => Held::On(on),
        Marker::None | Marker::Unreadable => Held::Unreadable,
    }
}

/// What an issue's native "blocked by" links hold it on, as the
/// dispatcher's `links_ok` reads them: any link to an open issue holds,
/// whatever the labels.
#[derive(Debug, PartialEq, Eq)]
pub enum Links {
    /// No link to an open issue.
    None,
    /// Open blockers in the issue's own repository, sorted.
    On(Vec<u64>),
    /// Open blockers in other repositories, which the queue cannot name, and
    /// those in its own (sorted, maybe none).
    Elsewhere { on: Vec<u64>, other: usize },
    /// The links did not all read: tehas may hold the issue on one nobody
    /// can see, so it is held.
    Unreadable,
}

impl Links {
    /// The open blockers of the repository it names, sorted, and whether a
    /// link it cannot name holds the issue too: what every reader of a hold
    /// takes from the links, so the queue and the millwright split them the
    /// same way.
    pub fn split(self) -> (Vec<u64>, bool) {
        match self {
            Links::None => (Vec::new(), false),
            Links::On(on) => (on, false),
            Links::Elsewhere { on, .. } => (on, true),
            Links::Unreadable => (Vec::new(), true),
        }
    }
}

/// The links of `issue`, a node read with `blockedBy { totalCount nodes {
/// number state repository { nameWithOwner } } }`, against `repo`, the
/// factory's `owner/name`. A missing list, one cut short (`totalCount` above
/// the nodes read) or a node without its number, state or repository is
/// `Unreadable`, never no links (AGENTS.md rule 2).
pub fn links(issue: &Value, repo: &str) -> Links {
    let list = &issue["blockedBy"];
    let (Some(total), Some(read)) = (list["totalCount"].as_u64(), list["nodes"].as_array()) else {
        return Links::Unreadable;
    };
    if total > read.len() as u64 {
        return Links::Unreadable;
    }
    let mut on = BTreeSet::new();
    let mut other = 0;
    for b in read {
        let (Some(n), Some(state), Some(from)) = (
            b["number"].as_u64(),
            b["state"].as_str(),
            b["repository"]["nameWithOwner"].as_str(),
        ) else {
            return Links::Unreadable;
        };
        if state != "OPEN" {
            continue;
        }
        if from.eq_ignore_ascii_case(repo) {
            on.insert(n);
        } else {
            other += 1;
        }
    }
    let on: Vec<u64> = on.into_iter().collect();
    match (on.is_empty(), other) {
        (true, 0) => Links::None,
        (false, 0) => Links::On(on),
        (_, other) => Links::Elsewhere { on, other },
    }
}

/// Every issue of `repo` that `issue` is linked as blocked by, open or
/// closed: what the field writer must not link again. A link with no
/// repository read counts as one of `repo`, so a write is skipped rather
/// than doubled.
pub fn link_numbers(issue: &Value, repo: &str) -> Vec<u64> {
    let mut on: Vec<u64> = nodes(&issue["blockedBy"])
        .filter(|b| {
            b["repository"]["nameWithOwner"]
                .as_str()
                .is_none_or(|r| r.eq_ignore_ascii_case(repo))
        })
        .filter_map(|b| b["number"].as_u64())
        .collect();
    on.sort_unstable();
    on.dedup();
    on
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_read_by_one_rule_set() {
        let on = Marker::On(vec![12, 34]);
        assert_eq!(marker("<!-- tehas:blocked by=12,34 -->", Reads::Any), on);
        assert_eq!(marker("tehas:blocked by=12,34", Reads::Any), on);
        assert_eq!(
            marker("Waits. tehas:blocked by=12,34\nmore", Reads::Any),
            on
        );
        assert_eq!(
            marker(
                "the `tehas:blocked by=` marker, then tehas:blocked by=12,34",
                Reads::Any
            ),
            on
        );
        assert_eq!(marker("no marker", Reads::Any), Marker::None);
        assert_eq!(
            marker("the `tehas:blocked by=` marker", Reads::Any),
            Marker::None
        );
        let twenty: Vec<String> = (1..=20).map(|n| n.to_string()).collect();
        assert_eq!(
            marker(
                &format!("tehas:blocked by={}", twenty.join(",")),
                Reads::Any
            ),
            Marker::On((1..=20).collect())
        );
        assert_eq!(
            marker("tehas:blocked by=999999999", Reads::Any),
            Marker::On(vec![999_999_999])
        );
        for bad in [
            "tehas:blocked by=,",
            "tehas:blocked by=012",
            "tehas:blocked by=1,02",
            "tehas:blocked by=1,,2",
            "tehas:blocked by=1,",
            "tehas:blocked by=1234567890",
            "tehas:blocked by=12.",
            "tehas:blocked by=12abc",
            "<!-- tehas:blocked by=2 and 3 -->",
            "<!-- tehas:blocked by=2",
            "<!-- tehas:blocked by=#12 -->",
            "<!-- tehas:blocked by= 12 -->",
            "<!-- tehas:blocked -->",
            "the `<!-- tehas:blocked by=` marker",
            "tehas:blocked by=1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21",
        ] {
            assert_eq!(marker(bad, Reads::Any), Marker::Unreadable, "{bad}");
        }
        // A hold reads only wrapped markers, and skips one that does not read.
        assert_eq!(
            marker("tehas:blocked by=12,34", Reads::Wrapped),
            Marker::None
        );
        assert_eq!(
            marker(
                "tehas:blocked by=5 <!-- tehas:blocked by=05 --> <!-- tehas:blocked by=6 -->",
                Reads::Wrapped
            ),
            Marker::On(vec![6])
        );
        assert_eq!(
            marker(
                "tehas:blocked by=5 <!-- tehas:blocked by=05 -->",
                Reads::Wrapped
            ),
            Marker::Unreadable
        );
        // For an epic, the first wrapped marker that reads comes before a
        // bare one, and a bare one that reads before none.
        assert_eq!(
            marker("tehas:blocked by=5 <!-- tehas:blocked by=6 -->", Reads::Any),
            Marker::On(vec![6])
        );
        assert_eq!(
            marker(
                "tehas:blocked by=5 <!-- tehas:blocked by=06 -->",
                Reads::Any
            ),
            Marker::On(vec![5])
        );
    }

    fn linked(total: u64, nodes: Value) -> Value {
        serde_json::json!({"blockedBy": {"totalCount": total, "nodes": nodes}})
    }

    fn link(n: u64, state: &str, repo: &str) -> Value {
        serde_json::json!({"number": n, "state": state, "repository": {"nameWithOwner": repo}})
    }

    #[test]
    fn links_read_as_the_dispatcher_holds_on_them() {
        let repo = "acme/web";
        assert_eq!(links(&linked(0, serde_json::json!([])), repo), Links::None);
        let one = linked(1, serde_json::json!([link(5, "OPEN", repo)]));
        assert_eq!(links(&one, repo), Links::On(vec![5]));
        let closed = linked(1, serde_json::json!([link(5, "CLOSED", repo)]));
        assert_eq!(links(&closed, repo), Links::None);
        let elsewhere = linked(
            2,
            serde_json::json!([link(5, "OPEN", "acme/api"), link(9, "OPEN", "Acme/Web")]),
        );
        assert_eq!(
            links(&elsewhere, repo),
            Links::Elsewhere {
                on: vec![9],
                other: 1
            }
        );
        let twice = linked(
            2,
            serde_json::json!([link(9, "OPEN", repo), link(3, "OPEN", repo)]),
        );
        assert_eq!(links(&twice, repo), Links::On(vec![3, 9]));
    }

    #[test]
    fn links_split_into_named_and_held_on_something_unnamed() {
        assert_eq!(Links::None.split(), (vec![], false));
        assert_eq!(Links::On(vec![5]).split(), (vec![5], false));
        let elsewhere = Links::Elsewhere {
            on: vec![5],
            other: 1,
        };
        assert_eq!(elsewhere.split(), (vec![5], true));
        assert_eq!(Links::Unreadable.split(), (vec![], true));
    }

    #[test]
    fn links_that_do_not_all_read_hold() {
        let repo = "acme/web";
        assert_eq!(links(&serde_json::json!({}), repo), Links::Unreadable);
        let cut = linked(51, serde_json::json!([link(5, "CLOSED", repo)]));
        assert_eq!(links(&cut, repo), Links::Unreadable);
        let no_state = linked(
            1,
            serde_json::json!([{"number": 5, "repository": {"nameWithOwner": repo}}]),
        );
        assert_eq!(links(&no_state, repo), Links::Unreadable);
        let no_count = serde_json::json!({"blockedBy": {"nodes": []}});
        assert_eq!(links(&no_count, repo), Links::Unreadable);
    }

    #[test]
    fn every_link_of_the_repository_counts_against_a_second_write() {
        let repo = "acme/web";
        let i = linked(
            3,
            serde_json::json!([
                link(9, "CLOSED", repo),
                link(2, "OPEN", repo),
                link(4, "OPEN", "acme/api")
            ]),
        );
        assert_eq!(link_numbers(&i, repo), [2, 9]);
        assert!(link_numbers(&serde_json::json!({}), repo).is_empty());
    }
}
