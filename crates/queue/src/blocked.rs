//! The one reading of a `tehas:blocked` marker (issue #823): what a text
//! names, what an epic's comments give as its parts, and what holds a
//! blocked issue. Every part of industry that reads a marker reads it here,
//! so the queue, the ticket page and the millwright cannot disagree on
//! whether a ticket may start.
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
                    .is_some_and(|a| markers.iter().any(|m| settings::same_login(m, a)))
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
        (Some(e), Some(a)) => settings::same_login(e, a),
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
}
