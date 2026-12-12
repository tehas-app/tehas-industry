//! The adapter's reading and writing of its own wire text, GitHub's: a
//! label as its mark, a mark as its label, the markers of an issue's or a
//! comment's text, and a comment written with industry's project markers
//! as 1.0 wrote a hold. The rules are 1.0's, so a hold comment, a label and
//! a marker an install wrote before still read the same.
//!
//! The ports carry marks and markers typed. These are for what still holds
//! GitHub's text outside a port's read: the millwright's index of schema 1,
//! brought over to schema 2 (`markers_of`), the workshop's labels as named
//! on its pages and in its events (`mark_of`, `label_of`), and the tests
//! that write 1.x's GitHub texts and labels into tehas's fake World
//! (`write`, `read`, `blocked`), a written departure until 2.1
//! (docs/architecture.md, R2).

use std::num::NonZeroU64;

use tehas_ports::{Mark, MarkName, Marker, MarkerKind, Ref, TicketKey};

use super::{marker_text, words};

/// The HTML comment a marker is written in.
const WRAP: &str = "<!-- ";
const WRAP_END: &str = " -->";
/// What follows the word in a blocked marker, before its list.
const BY: &str = " by=";
/// The most numbers a blocked marker names.
const BLOCKED_MAX: usize = 20;

/// The adapter's reading of a label, its wire text: the mark it is,
/// tehas's by the vendored table, its name compared ignoring ASCII case
/// as the site and the port's fake compare one, else a project's own by
/// its name. `Mark::Unknown`, which authorises nothing, for a name no
/// mark can have.
pub fn mark_of(label: &str) -> Mark {
    words::mark_of(label).unwrap_or(Mark::Unknown)
}

/// The adapter's writing of a mark as its wire text: its label on GitHub;
/// `""` for a mark no label is.
pub fn label_of(mark: &Mark) -> String {
    words::mark_name(mark)
}

/// The adapter's reading of the markers in a text of item `item` (an
/// issue's or a comment's on it), its wire text: every marker, the hold
/// among them, in the order they stand, and the text without them. What the
/// ports' `Comment.markers` and `Comment.body` hold. A marker of another
/// item is none of this one's.
pub fn markers_of(text: &str, item: u64) -> (Vec<Marker>, String) {
    let read = marker_text::read(text, tehas_ports::BlueprintNo::new(item));
    (read.markers, read.text)
}

/// The adapter's reading of a comment's wire text by 1.0's rules, as the
/// queue read it: its markers, in the order they stand, and its body
/// without the project marker line. `projects` names the project markers
/// to read; each is the comment's first line.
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

/// The adapter's reading of the blocked markers in its wire text `text`,
/// in order, by 1.0's rules:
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

/// A project marker that opens `text`, and the text after its line, by
/// 1.0's rule, which the adapter's reader of markers owns
/// (`ports::marker_text::project_line`).
fn project<'t>(text: &'t str, name: &MarkName) -> Option<(Marker, &'t str)> {
    marker_text::project_line(text, name)
}

/// The adapter's writing of a comment's wire text: each project marker on
/// a line of its own, as 1.0 wrote a hold, then `body`. None when a marker is not a project's own or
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
