//! What the adapter reads and writes of today's GitHub text, for the callers
//! that still hold the raw reads (plan, I4, slice 6): a label as its mark, a
//! mark as its label, the blocked markers and a project's own markers in a
//! comment's text, and an issue's state word. The queue core takes the
//! typed values; how GitHub writes them stays here, in the adapter.
//!
//! It goes when its last caller reads through the ports: the workshop's
//! queue read at slice 18, the millwright's holds and facts at slice 14,
//! its chain at slice 16, the ticket wizard at slice 20b and the concierge
//! at slice 21. The text rules are
//! 1.0's, so a hold comment, a label and a marker an install wrote before
//! still read the same.

use std::num::NonZeroU64;

use serde_json::Value;
use tehas_ports::{Mark, MarkName, Marker, MarkerKind, Ref, TicketKey};

use crate::ports::words;

/// The HTML comment a marker is written in.
const WRAP: &str = "<!-- ";
const WRAP_END: &str = " -->";
/// What follows the word in a blocked marker, before its list.
const BY: &str = " by=";
/// The most numbers a blocked marker names.
const BLOCKED_MAX: usize = 20;

/// The mark a label is: tehas's by the vendored table, else a project's own
/// by its name. `Mark::Unknown`, which authorises nothing, for a name no
/// mark can have.
pub fn mark_of(label: &str) -> Mark {
    words::mark_of(label).unwrap_or(Mark::Unknown)
}

/// The marks of `labels`, in their order.
pub fn marks<'a>(labels: impl IntoIterator<Item = &'a str>) -> Vec<Mark> {
    labels.into_iter().map(mark_of).collect()
}

/// A mark's label on GitHub; `""` for a mark no label is.
pub fn label_of(mark: &Mark) -> String {
    words::mark_name(mark)
}

/// Whether an issue's state word says it is open; None when it has none.
pub fn is_open(state: &Value) -> Option<bool> {
    state.as_str().map(|s| s == "OPEN")
}

/// A comment's text as the queue reads it: its markers, in the order they
/// stand, and its body without the project marker line. `projects` names
/// the project markers to read; each is the comment's first line.
pub fn read(text: &str, projects: &[&MarkName]) -> (Vec<Marker>, String) {
    let mut markers = Vec::new();
    let mut body = text;
    for name in projects {
        if let Some((marker, rest)) = project(text, name) {
            markers.push(marker);
            body = rest;
            break;
        }
    }
    markers.extend(blocked(text));
    (markers, body.to_owned())
}

/// The blocked markers of `text`, in order, by 1.0's rules:
///
/// - The marker is `tehas:blocked by=` and a list of numbers and commas
///   right after it. A bare one followed by no number or comma is prose
///   naming the marker, not one.
/// - Wrapped in `<!-- `, ` -->` must follow the list; else the list must
///   end the text or be followed by white space.
/// - A wrapped `<!-- tehas:blocked` is always a marker, even with no
///   ` by=` or no list after it: the dispatcher counts it as one.
/// - Each number is 1 to 9 digits with no leading zero, no part is empty,
///   and a list over 20 is refused whole, never cut.
///
/// A wrapped one that reads is `Marker::Blocked`, one that does not is
/// `Unreadable`; a bare one is `Bare`, its list read when it reads.
pub fn blocked(text: &str) -> Vec<Marker> {
    // The marker's word, from the vendored markers' table, which a test
    // holds to a row for every kind. Without the row no text can be read
    // as free of the marker, so each reads as one that does not read
    // (rule 2): no link is retracted on a guess.
    let Some(row) = words::marker_row_of(&MarkerKind::Blocked) else {
        return vec![Marker::Unreadable {
            kind: MarkerKind::Blocked,
        }];
    };
    let word = row.word;
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        from = at + word.len();
        let wrapped = text[..at].ends_with(WRAP);
        let rest = text[from..].strip_prefix(BY).unwrap_or("");
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b',')
            .count();
        if len == 0 && !wrapped {
            continue;
        }
        let after = &rest[len..];
        let ends = if wrapped {
            after.starts_with(WRAP_END)
        } else {
            after.chars().next().is_none_or(char::is_whitespace)
        };
        let by = numbers(&rest[..len]).filter(|_| ends);
        let read = by.map(|by| Marker::Blocked { by });
        out.push(match (wrapped, read) {
            (true, Some(m)) => m,
            (true, None) => Marker::Unreadable {
                kind: MarkerKind::Blocked,
            },
            (false, read) => Marker::Bare {
                kind: MarkerKind::Blocked,
                read: read.map(Box::new),
            },
        });
    }
    out
}

/// A blocked marker's list, or None when it does not read.
fn numbers(list: &str) -> Option<Vec<Ref<TicketKey>>> {
    let parts: Vec<&str> = list.split(',').collect();
    if list.is_empty() || parts.len() > BLOCKED_MAX {
        return None;
    }
    parts
        .iter()
        .map(|p| {
            let ok = !p.is_empty() && p.len() <= 9 && !p.starts_with('0');
            let n = p.parse::<u64>().ok().filter(|_| ok)?;
            Some(Ref::Here(TicketKey::Number(NonZeroU64::new(n)?)))
        })
        .collect()
}

/// A project marker that opens `text`, and the text after its line. It is
/// one when the first line that is not blank, with any quote marks (`>`) and
/// spaces before it taken off, begins `<!-- <name>`: such a comment was
/// meant as one, so it is `Unreadable` of its kind unless that line is the
/// first, ends in `-->` and holds only `field=value` words.
fn project<'t>(text: &'t str, name: &MarkName) -> Option<(Marker, &'t str)> {
    let open = format!("{WRAP}{}", name.as_str());
    let meant = text
        .lines()
        .map(|l| l.trim_start_matches(|c: char| c == '>' || c.is_whitespace()))
        .find(|l| !l.is_empty())
        .is_some_and(|l| l.starts_with(&open));
    if !meant {
        return None;
    }
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    // GitHub keeps a comment typed in its web editor with CRLF endings;
    // 1.0 took this line with `lines()`, which drops the `\r`.
    let first = first.strip_suffix('\r').unwrap_or(first);
    let fields = first
        .strip_prefix(&open)
        .and_then(|l| l.strip_suffix("-->"))
        .and_then(|words| {
            words
                .split_whitespace()
                .map(|w| w.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned())))
                .collect::<Option<Vec<_>>>()
        });
    let marker = match fields {
        Some(fields) => Marker::Project {
            name: name.clone(),
            key: None,
            fields,
        },
        None => Marker::Unreadable {
            kind: MarkerKind::Project(name.clone()),
        },
    };
    Some((marker, rest))
}

/// A comment's text: each project marker on a line of its own, as 1.0
/// wrote a hold, then `body`. None when a marker is not a project's own or
/// a field would not read back: a value with white space or `-->`, or a
/// name with `=`.
pub fn write(body: &str, markers: &[Marker]) -> Option<String> {
    let mut lines = Vec::new();
    for m in markers {
        let Marker::Project { name, fields, .. } = m else {
            return None;
        };
        let mut line = format!("{WRAP}{}", name.as_str());
        let plain = |s: &str| !s.contains("-->") && !s.contains(char::is_whitespace);
        for (k, v) in fields {
            if k.is_empty() || k.contains('=') || !plain(k) || !plain(v) {
                return None;
            }
            line.push_str(&format!(" {k}={v}"));
        }
        line.push_str(WRAP_END);
        lines.push(line);
    }
    lines.push(body.to_owned());
    Some(lines.join("\n"))
}
