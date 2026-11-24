//! tehas's markers in a text of GitHub's, an issue's body or a comment:
//! taken out of the text and answered apart, typed, in the order they stand
//! in it. The forms are slice 1's rows (`words::marker_rows`, from tehas's
//! vendored table), and a marker is made only by tehas-ports' own
//! `Marker` Deserialize, from the row's fields: this module writes no
//! marker's words.
//!
//! Three readings, as tehas's own adapter reads them. Wrapped: the comment
//! opening, a row's word, and the text to the comment's end exactly that
//! row's form. Badly wrapped: a row's word and anything else in the
//! comment, which is `Unreadable` of that kind, kept and never dropped; our
//! prefix with a word no row has is `Unknown`. Bare: a row's word and its
//! first field with no comment around them, which stays in the text and is
//! reported as `Bare`.
//!
//! Another item's marker is no marker of this text: one whose blueprint
//! field names a blueprint other than the item read. It is not answered,
//! read or unreadable, and its words stay in the text.
//!
//! What is no marker: one on a quoted line (its first character that is no
//! white space is `>`), inside fenced code, or inside a code span of one
//! line. A cited marker is no marker: `cite` writes one as code.

use std::num::NonZeroU64;

use serde_json::json;
use tehas_ports::{BlueprintNo, KeyText, Marker, MarkerKind, Ref, TicketKey};

use super::words::{self, MarkerRow};

/// A text as the ports carry it: without our markers, and the markers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    /// The text without the markers taken out. A text that held none is
    /// the text as it came. Where one was taken out, a line left with
    /// nothing but white space goes with it, and so do the blank lines at
    /// the text's start and the white space at its end.
    pub(crate) text: String,
    /// The markers, in the order they stand in the text.
    pub(crate) markers: Vec<Marker>,
}

/// How a value of a row's field becomes a value of the marker's payload,
/// and back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Conv {
    /// A decimal number, no leading zero, at most 9 digits.
    Number,
    /// One of a field's words: the payload's variant of that name.
    Word,
    /// Text the payload's own checked type holds to its rule.
    Text,
    /// `0` or `1`.
    Flag,
    /// A field there with this one word is true, left out false.
    Present(&'static str),
    /// 1 to 20 ticket numbers, commas between.
    Numbers,
    /// A ticket's key, a number when it is one.
    Ticket,
    /// A comment's id: 1 to 19 digits, no leading zero.
    Id,
}

/// One field of a row: its name in the table, the payload's key (None
/// for a payload that is the value itself), how it converts, and whether
/// it names the blueprint the marker is of.
#[derive(Clone, Copy)]
struct Field {
    name: &'static str,
    key: Option<&'static str>,
    conv: Conv,
    item: bool,
}

const fn field(name: &'static str, key: &'static str, conv: Conv) -> Field {
    Field {
        name,
        key: Some(key),
        conv,
        item: false,
    }
}

/// The blueprint field of a row: a marker of another blueprint is no
/// marker of the item read.
const fn of_item(name: &'static str) -> Field {
    Field {
        name,
        key: Some("blueprint"),
        conv: Conv::Number,
        item: true,
    }
}

/// The payload of each kind, by the table's field names: the one place the
/// table's fields meet the ports' payloads. A row field not named here
/// makes its marker unreadable, so a field tehas adds is never misread.
fn payload(kind: &MarkerKind) -> Option<&'static [Field]> {
    const QUESTION: &[Field] = &[
        field("kind", "kind", Conv::Word),
        of_item("issue"),
        field("turn", "turn", Conv::Number),
    ];
    const BLOCKED: &[Field] = &[field("by", "by", Conv::Numbers)];
    const PARK: &[Field] = &[
        of_item("issue"),
        field("step", "step", Conv::Text),
        field("kind", "kind", Conv::Text),
        field("provider", "provider", Conv::Flag),
        field("sig", "sig", Conv::Text),
    ];
    const FINISH: &[Field] = &[
        of_item("issue"),
        field("result", "result", Conv::Word),
        field("by", "by_poll", Conv::Present("poll")),
    ];
    const LAST_ATTEMPT: &[Field] = &[field("base", "base", Conv::Text)];
    const MILLWRIGHT: &[Field] = &[of_item("issue"), field("action", "action", Conv::Word)];
    const TICKET_OF: &[Field] = &[Field {
        name: "ticket",
        key: None,
        conv: Conv::Ticket,
        item: false,
    }];
    const LINK: &[Field] = &[
        field("blueprint", "blueprint", Conv::Number),
        field("remove", "remove", Conv::Present("1")),
    ];
    const DECLINED: &[Field] = &[field("question", "question", Conv::Id)];
    Some(match kind {
        MarkerKind::Question => QUESTION,
        MarkerKind::Declined => DECLINED,
        MarkerKind::Blocked => BLOCKED,
        MarkerKind::HoldCleared => &[],
        MarkerKind::Park => PARK,
        MarkerKind::Finish => FINISH,
        MarkerKind::LastAttempt => LAST_ATTEMPT,
        MarkerKind::Millwright => MILLWRIGHT,
        MarkerKind::TicketOf => TICKET_OF,
        MarkerKind::Link => LINK,
        // A kind this copy has no payload for reads as unreadable.
        _ => return None,
    })
}

/// The block's enclosed text, in a payload's key.
const NOTE: &str = "note";

/// The comment's opening and close, and our prefix of every word, as the
/// table writes them: `<!-- `, `-->` and the word up to its `:`.
struct Wrap {
    open: &'static str,
    close: &'static str,
    ours: &'static str,
}

fn wrap() -> Option<Wrap> {
    let row = words::marker_rows().first()?;
    let at = row.open.find(row.word)?;
    let ours = row.word.split_inclusive(':').next()?;
    Some(Wrap {
        open: &row.open[..at],
        close: row.open.rsplit(' ').next()?,
        ours,
    })
}

/// The field names of a row, in its order, from its open text.
fn names(row: &MarkerRow) -> Vec<&'static str> {
    row.open
        .split(' ')
        .filter_map(|t| t.split_once('=').map(|(name, _)| name))
        .collect()
}

/// The markers of `body` and the text without them. `item` is the blueprint
/// the text is of, where it is one.
pub(crate) fn read(body: &str, item: Option<BlueprintNo>) -> Read {
    let Some(wrap) = wrap() else {
        return Read {
            text: body.to_owned(),
            markers: Vec::new(),
        };
    };
    let rows = words::marker_rows();
    let lines = lines(body);
    let dead = dead(body, &lines);
    let mut found = wrapped(body, &lines, &dead, rows, &wrap, item);
    let bare = bare(body, &lines, &dead, &found, rows, &wrap, item);
    found.extend(bare);
    found.sort_by_key(|f| f.at);
    let spans: Vec<(usize, usize)> = found.iter().filter_map(|f| f.span).collect();
    let mut markers: Vec<Marker> = found.into_iter().filter_map(|f| f.marker).collect();
    twice(&mut markers, rows);
    Read {
        text: without(body, &lines, &spans),
        markers,
    }
}

/// One line: where it starts, where its text ends, and where the next line
/// starts. A `\r` before the line end is no part of its text.
#[derive(Clone, Copy)]
struct Line {
    start: usize,
    end: usize,
    next: usize,
}

fn lines(body: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < body.len() {
        let next = body[start..]
            .find('\n')
            .map_or(body.len(), |i| start + i + 1);
        let text = body[start..next].trim_end_matches('\n');
        let text = text.strip_suffix('\r').unwrap_or(text);
        out.push(Line {
            start,
            end: start + text.len(),
            next,
        });
        start = next;
    }
    out
}

/// What the line before was, as far as what a line may continue.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    /// The text's start, or a blank line.
    Blank,
    /// A paragraph's line.
    Paragraph,
    /// A quote's paragraph line, or its lazy continuation.
    Quote,
    /// A list item's line, or a line that continues one.
    List,
    /// An indented code block's line.
    Code,
}

/// How far a line is indented, a tab counted as four spaces, and its text
/// after the indent.
fn indent(raw: &str) -> (usize, &str) {
    let mut width = 0;
    for (i, c) in raw.char_indices() {
        match c {
            ' ' => width += 1,
            '\t' => width += 4 - width % 4,
            _ => return (width, &raw[i..]),
        }
    }
    (width, "")
}

/// Whether `text`, a line's text after an indent of 0 to 3, is a list
/// item's first line: `-`, `*` or `+`, or digits and `.` or `)`, then a
/// space, a tab or the line's end.
fn list_item(text: &str) -> bool {
    let after = match text.as_bytes().first() {
        Some(b'-' | b'*' | b'+') => &text[1..],
        Some(b) if b.is_ascii_digit() => {
            let digits = text.bytes().take_while(u8::is_ascii_digit).count();
            match text.as_bytes()[digits..].first() {
                Some(b'.' | b')') if digits <= 9 => &text[digits + 1..],
                _ => return false,
            }
        }
        _ => return false,
    };
    after.is_empty() || after.starts_with([' ', '\t'])
}

/// Whether `text`, after an indent of 0 to 3, starts a block that ends a
/// paragraph rather than continuing it: a quote, a heading, a list item,
/// an HTML block (a marker's own line among them), a fence or a break.
fn starts_block(text: &str) -> bool {
    let rule = |c: char| {
        let t: String = text.chars().filter(|x| !x.is_whitespace()).collect();
        t.len() >= 3 && t.chars().all(|x| x == c)
    };
    text.starts_with(['>', '#', '<'])
        || list_item(text)
        || opens(text).is_some()
        || rule('-')
        || rule('*')
        || rule('_')
}

/// The parts of the text that hold no marker, as GitHub's CommonMark
/// renders them: a fenced code block with its fences; a quote's lines, and
/// a line that lazily continues a quote's paragraph (one right after it,
/// with no blank line between, that starts no block of its own); an
/// indented code block, a line indented four spaces or more (a tab is four)
/// after a blank line, outside a list; and the code spans of a line. A line
/// indented four or more right after a paragraph's line continues the
/// paragraph, as CommonMark reads it, and is text.
///
/// A code span that crosses a line end, which CommonMark allows, is a known
/// departure, as in tehas's reader: it is read as no span. A factory marker
/// stands alone on its line, so none reaches one.
fn dead(body: &str, lines: &[Line]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut before = Before::Blank;
    // Inside a list: a blank line between its items, or before an indented
    // line of one, keeps it.
    let mut in_list = false;
    for l in lines {
        let raw = &body[l.start..l.end];
        let (width, rest) = indent(raw);
        // A fence's line, and a block's, is indented 0 to 3 spaces; more
        // is code or a continued line.
        let text = (width <= 3).then_some(rest);
        if let Some((c, n)) = fence {
            out.push((l.start, l.next));
            let closes = text.is_some_and(|t| {
                let run = t.bytes().take_while(|b| *b == c).count();
                run >= n && t[run..].bytes().all(|b| b == b' ' || b == b'\t')
            });
            if closes {
                fence = None;
                before = Before::Blank;
            }
            continue;
        }
        if rest.trim().is_empty() {
            before = Before::Blank;
            continue;
        }
        let Some(text) = text else {
            // Indented four or more.
            before = match before {
                Before::Blank if in_list => {
                    spans(raw, l.start, &mut out);
                    Before::List
                }
                Before::Blank | Before::Code => {
                    out.push((l.start, l.next));
                    Before::Code
                }
                Before::Quote => {
                    out.push((l.start, l.next));
                    Before::Quote
                }
                Before::List => {
                    spans(raw, l.start, &mut out);
                    Before::List
                }
                Before::Paragraph => {
                    spans(raw, l.start, &mut out);
                    Before::Paragraph
                }
            };
            continue;
        };
        // A line at the margin ends a list unless it is an item of one, or
        // lazily continues an item's paragraph.
        if !list_item(text) && !(before == Before::List && !starts_block(text)) {
            in_list = false;
        }
        if let Some(open) = opens(text) {
            out.push((l.start, l.next));
            fence = Some(open);
            continue;
        }
        if let Some(quoted) = text.strip_prefix('>') {
            out.push((l.start, l.next));
            let inner = quoted.trim();
            before = if inner.is_empty() {
                Before::Blank
            } else {
                Before::Quote
            };
            continue;
        }
        if before == Before::Quote && !starts_block(text) {
            out.push((l.start, l.next));
            continue;
        }
        spans(raw, l.start, &mut out);
        before = if list_item(text) || (before == Before::List && !starts_block(text)) {
            in_list = true;
            Before::List
        } else {
            Before::Paragraph
        };
    }
    out
}

/// The fence a line opens, as CommonMark and GitHub read it: three or more
/// backticks or tildes, after an indent of 0 to 3 spaces, and a backtick
/// fence's words after it hold no backtick. It closes at a line of the
/// same character, at least as many, indented 0 to 3 spaces, with nothing
/// but spaces and tabs after them (tehas's reader, #3035).
fn opens(text: &str) -> Option<(u8, usize)> {
    let c = *text
        .as_bytes()
        .first()
        .filter(|c| **c == b'`' || **c == b'~')?;
    let n = text.bytes().take_while(|b| *b == c).count();
    (n >= 3 && (c == b'~' || !text[n..].contains('`'))).then_some((c, n))
}

/// The code spans of one line: a run of backticks to the next run of the
/// same length, a backtick after an odd run of backslashes opening none.
fn spans(line: &str, at: usize, out: &mut Vec<(usize, usize)>) {
    let bytes = line.as_bytes();
    let run = |from: usize| bytes[from..].iter().take_while(|b| **b == b'`').count();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let slashes = bytes[..i].iter().rev().take_while(|b| **b == b'\\').count();
        if slashes % 2 == 1 {
            i += 1;
            continue;
        }
        let n = run(i);
        let mut j = i + n;
        let mut close = None;
        while j < bytes.len() {
            if bytes[j] == b'`' {
                let m = run(j);
                if m == n {
                    close = Some(j + m);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        match close {
            Some(end) => {
                out.push((at + i, at + end));
                i = end;
            }
            None => i += n,
        }
    }
}

fn within(ranges: &[(usize, usize)], at: usize) -> bool {
    ranges.iter().any(|(s, e)| (*s..*e).contains(&at))
}

/// One marker found: where it stands, what to take out of the text, the
/// part of the text no bare marker is looked for in, and the marker, None
/// for another item's.
struct Found {
    at: usize,
    span: Option<(usize, usize)>,
    shadow: (usize, usize),
    marker: Option<Marker>,
}

/// The 1.x word of the millwright's marker, as tehas's reader names it: a
/// marker of it reads as an unreadable millwright's, and one of another
/// item stays in the text as any other's.
const OLD_MILLWRIGHT: &str = "fixer";

fn row_of<'a>(word: &str, rows: &'a [MarkerRow]) -> Option<&'a MarkerRow> {
    rows.iter().find(|r| r.word.eq_ignore_ascii_case(word))
}

/// The row a word reads by: its own, or for the 1.x millwright's word the
/// millwright's, whose form it no longer has.
fn row_by<'a>(word: &str, rows: &'a [MarkerRow], wrap: &Wrap) -> Option<&'a MarkerRow> {
    row_of(word, rows).or_else(|| {
        let old = word
            .get(..wrap.ours.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(wrap.ours))
            && word[wrap.ours.len()..].eq_ignore_ascii_case(OLD_MILLWRIGHT);
        old.then(|| rows.iter().find(|r| r.kind == MarkerKind::Millwright))
            .flatten()
    })
}

/// What a comment with our prefix and nothing readable in it is.
fn unread(word: &str, rows: &[MarkerRow]) -> Marker {
    match row_of(word, rows) {
        Some(row) => Marker::Unreadable {
            kind: row.kind.clone(),
        },
        None => Marker::Unknown,
    }
}

/// Whether the leading `name=value` words after a row's word name another
/// blueprint than `item` in the row's blueprint field.
fn foreign(row: &MarkerRow, fields: &str, item: Option<BlueprintNo>) -> bool {
    let Some(item) = item else {
        return false;
    };
    let Some(of) = payload(&row.kind).and_then(|p| p.iter().find(|f| f.item)) else {
        return false;
    };
    fields
        .split_whitespace()
        .take_while(|t| t.contains('='))
        .filter_map(|t| t.strip_prefix(of.name)?.strip_prefix('='))
        .any(|v| number(v).is_some_and(|n| n != item.get()))
}

/// Every comment with our prefix outside a quote and code, each read by its
/// row.
fn wrapped(
    body: &str,
    lines: &[Line],
    dead: &[(usize, usize)],
    rows: &[MarkerRow],
    wrap: &Wrap,
    item: Option<BlueprintNo>,
) -> Vec<Found> {
    let opener = wrap.open.trim_end();
    let mut out: Vec<Found> = Vec::new();
    let mut covered = 0;
    for (at, open) in body.match_indices(opener) {
        if at < covered || within(dead, at) {
            continue;
        }
        let after = &body[at + open.len()..];
        let rest = after.trim_start_matches(char::is_whitespace);
        let ours = rest
            .get(..wrap.ours.len())
            .is_some_and(|w| w.eq_ignore_ascii_case(wrap.ours));
        if !ours {
            continue;
        }
        let tail = &rest[wrap.ours.len()..];
        let len = tail.find(char::is_whitespace).unwrap_or(tail.len());
        let name = tail[..len].split(wrap.close).next().unwrap_or_default();
        let word = &rest[..wrap.ours.len() + name.len()];
        let line = lines
            .iter()
            .copied()
            .find(|l| (l.start..l.next).contains(&at))
            .unwrap_or(Line {
                start: at,
                end: body.len(),
                next: body.len(),
            });
        let fields = &rest[word.len()..];
        let close = after
            .find(wrap.close)
            .map(|i| at + open.len() + i + wrap.close.len());
        let fields = match close {
            Some(_) => fields.split(wrap.close).next().unwrap_or_default(),
            None => fields.lines().next().unwrap_or_default(),
        };
        let row = row_by(word, rows, wrap);
        if row.is_some_and(|r| foreign(r, fields, item)) {
            covered = close.unwrap_or(line.end.max(at + open.len()));
            out.push(Found {
                at,
                span: None,
                shadow: (at, covered),
                marker: None,
            });
            continue;
        }
        let Some(end) = close else {
            // No close: the comment is reported, and its words stay.
            covered = line.end.max(at + open.len());
            out.push(Found {
                at,
                span: None,
                shadow: (at, covered),
                marker: Some(unread(word, rows)),
            });
            continue;
        };
        let whole = &body[at..end];
        let mut span = (at, end);
        let marker = match row {
            None => unread(word, rows),
            Some(row) => {
                let values = whole
                    .strip_prefix(wrap.open)
                    .and_then(|w| w.strip_prefix(row.word))
                    .and_then(|w| w.strip_suffix(wrap.close))
                    .and_then(|w| w.strip_suffix(' '))
                    .and_then(|inner| values(row, inner));
                let block = row.close.and_then(|close| {
                    let alone = &body[line.start..line.end] == whole;
                    let shut = lines
                        .iter()
                        .find(|l| l.start >= line.next && &body[l.start..l.end] == close)?;
                    alone.then_some(*shut)
                });
                let note = block.map(|shut| {
                    let held = &body[line.next..shut.start];
                    let held = held.strip_suffix('\n').unwrap_or(held);
                    held.strip_suffix('\r').unwrap_or(held)
                });
                let read = match (row.close, block) {
                    (Some(_), None) => None,
                    _ => values.and_then(|v| build(&row.kind, &v, note)),
                };
                // A block runs to its close line whether or not it reads.
                if let Some(shut) = block {
                    span = (line.start, shut.next);
                }
                read.unwrap_or(Marker::Unreadable {
                    kind: row.kind.clone(),
                })
            }
        };
        covered = span.1;
        out.push(Found {
            at,
            span: Some(span),
            shadow: span,
            marker: Some(marker),
        });
    }
    out
}

/// The fields after a row's word, each one space and `name=value`, in the
/// row's order, each at most once. A field the payload says may be left
/// out is left out or in its place; a missing field is missing from the
/// payload, which then does not read.
fn values<'a>(row: &MarkerRow, inner: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    let tokens: Vec<&str> = match inner {
        "" => Vec::new(),
        _ => inner.strip_prefix(' ')?.split(' ').collect(),
    };
    let order = names(row);
    let mut at = 0;
    let mut out = Vec::new();
    for t in tokens {
        let (name, value) = t.split_once('=')?;
        let i = order[at..].iter().position(|n| *n == name)?;
        at += i + 1;
        out.push((name, value));
    }
    Some(out)
}

/// A decimal number with no leading zero, of 1 to 9 digits, not 0.
fn number(v: &str) -> Option<u64> {
    let ok =
        (1..=9).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit()) && !v.starts_with('0');
    ok.then(|| v.parse().ok()).flatten()
}

/// The marker a row's values make, through `Marker`'s own Deserialize, or
/// None when they make none that keeps the table's rules. Another item's
/// marker never comes here: `foreign` takes it first.
fn build(kind: &MarkerKind, values: &[(&str, &str)], note: Option<&str>) -> Option<Marker> {
    let fields = payload(kind)?;
    if values
        .iter()
        .any(|(n, _)| !fields.iter().any(|f| f.name == *n))
    {
        return None;
    }
    let mut map = serde_json::Map::new();
    let mut whole = None;
    for f in fields {
        let given = values.iter().find(|(n, _)| *n == f.name).map(|(_, v)| *v);
        let value = match (f.conv, given) {
            (Conv::Present(_), None) => json!(false),
            (Conv::Present(word), Some(v)) => (v == word).then_some(json!(true))?,
            (_, None) => return None,
            (Conv::Number, Some(v)) => json!(number(v)?),
            (Conv::Word, Some(v)) => {
                let lower = !v.is_empty() && v.bytes().all(|b| b.is_ascii_lowercase());
                let mut chars = v.chars();
                let first = chars.next()?.to_ascii_uppercase();
                lower.then(|| json!(format!("{first}{}", chars.as_str())))?
            }
            (Conv::Text, Some(v)) => json!(v),
            (Conv::Flag, Some("0")) => json!(false),
            (Conv::Flag, Some("1")) => json!(true),
            (Conv::Flag, Some(_)) => return None,
            (Conv::Numbers, Some(v)) => {
                let all = v
                    .split(',')
                    .map(|n| number(n).map(|n| json!({ "Here": { "Number": n } })))
                    .collect::<Option<Vec<_>>>()?;
                json!(all)
            }
            (Conv::Id, Some(v)) => {
                let ok = (1..=19).contains(&v.len())
                    && v.bytes().all(|b| b.is_ascii_digit())
                    && (v == "0" || !v.starts_with('0'));
                ok.then(|| json!(v))?
            }
            (Conv::Ticket, Some(v)) => {
                let key = match number(v) {
                    Some(n) => json!({ "Number": n }),
                    None => json!({ "Key": KeyText::new(v).ok()?.as_str() }),
                };
                json!({ "Here": key })
            }
        };
        match f.key {
            Some(key) => {
                map.insert(key.to_owned(), value);
            }
            None => whole = Some(value),
        }
    }
    if let Some(note) = note {
        map.insert(NOTE.to_owned(), json!(note));
    }
    let tag = serde_json::to_value(kind).ok()?;
    let mut shape = tag.as_object()?.clone();
    if let Some(value) = whole {
        shape.insert("value".to_owned(), value);
    } else if !fields.is_empty() || note.is_some() {
        shape.insert("value".to_owned(), serde_json::Value::Object(map));
    }
    let marker: Marker = serde_json::from_value(serde_json::Value::Object(shape)).ok()?;
    // What the table writes, it reads: a word outside a field's set, a
    // ticket elsewhere or a number past 9 digits is no marker that reads.
    (marker.writable() && marker.kind() == *kind).then_some(marker)
}

/// Every bare marker: a row's word at the start of a line or after white
/// space, one space, the row's first field and `=`, outside a quote, code
/// and every comment.
fn bare(
    body: &str,
    lines: &[Line],
    dead: &[(usize, usize)],
    wrapped: &[Found],
    rows: &[MarkerRow],
    wrap: &Wrap,
    item: Option<BlueprintNo>,
) -> Vec<Found> {
    let shadows: Vec<(usize, usize)> = wrapped.iter().map(|f| f.shadow).collect();
    let ours = wrap.ours.to_ascii_lowercase();
    let mut out = Vec::new();
    for l in lines {
        let text = &body[l.start..l.end];
        let low = text.to_ascii_lowercase();
        for (i, _) in low.match_indices(ours.as_str()) {
            let at = l.start + i;
            let led = text[..i]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace);
            if !led || within(dead, at) || within(&shadows, at) {
                continue;
            }
            let after = &text[i..];
            let named = rows.iter().find_map(|row| {
                let first = names(row).into_iter().next()?;
                let word = after.get(..row.word.len())?;
                let rest = &after[row.word.len()..];
                let field = rest.strip_prefix(' ')?.strip_prefix(first)?;
                (word.eq_ignore_ascii_case(row.word) && field.starts_with('='))
                    .then_some((row, rest))
            });
            let Some((row, rest)) = named else {
                continue;
            };
            if foreign(row, rest, item) {
                continue;
            }
            let read = match row.close {
                Some(_) => None,
                None => values(row, rest).and_then(|v| build(&row.kind, &v, None)),
            };
            out.push(Found {
                at,
                span: None,
                shadow: (at, l.end),
                marker: Some(Marker::Bare {
                    kind: row.kind.clone(),
                    read: read.map(Box::new),
                }),
            });
        }
    }
    out
}

/// Two blocks of one kind in one text are each unreadable.
fn twice(markers: &mut [Marker], rows: &[MarkerRow]) {
    for row in rows.iter().filter(|r| r.close.is_some()) {
        let reads = |m: &Marker| {
            m.kind() == row.kind && !matches!(m, Marker::Unreadable { .. } | Marker::Bare { .. })
        };
        if markers.iter().filter(|m| reads(m)).count() > 1 {
            for m in markers.iter_mut().filter(|m| reads(m)) {
                *m = Marker::Unreadable {
                    kind: row.kind.clone(),
                };
            }
        }
    }
}

/// The text without `spans`, as [`Read::text`] says.
fn without(body: &str, lines: &[Line], spans: &[(usize, usize)]) -> String {
    if spans.is_empty() {
        return body.to_owned();
    }
    let mut out = String::with_capacity(body.len());
    for l in lines {
        let cut: Vec<&(usize, usize)> = spans
            .iter()
            .filter(|(s, e)| *s < l.next && *e > l.start)
            .collect();
        if cut.is_empty() {
            out.push_str(&body[l.start..l.next]);
            continue;
        }
        let mut kept = String::new();
        let mut from = l.start;
        for (s, e) in cut {
            let stop = (*s).min(l.end);
            if stop > from {
                kept.push_str(&body[from..stop]);
            }
            from = from.max(*e);
        }
        if from < l.end {
            kept.push_str(&body[from..l.end]);
        }
        if !kept.trim().is_empty() {
            out.push_str(&kept);
            out.push_str(&body[l.end.max(from.min(l.next))..l.next]);
        }
    }
    let text = out.trim_end();
    let blank = text
        .split_inclusive('\n')
        .take_while(|l| l.trim().is_empty())
        .map(str::len)
        .sum::<usize>();
    text[blank..].to_owned()
}

/// The text a person types to make `marker`, as the table writes it: its
/// open line with each field's value, a field that may be left out left out
/// when it says nothing, and a block's note and close line after it. None
/// for a marker that is not `writable`.
pub(crate) fn typed(marker: &Marker) -> Option<String> {
    if !marker.writable() {
        return None;
    }
    let kind = marker.kind();
    let row = words::marker_row_of(&kind)?;
    let fields = payload(&kind)?;
    let shape = serde_json::to_value(marker).ok()?;
    let value = shape.get("value");
    let mut line = row.open.to_owned();
    for name in names(row) {
        let f = fields.iter().find(|f| f.name == name)?;
        let given = match f.key {
            Some(key) => value?.get(key)?,
            None => value?,
        };
        let text = match f.conv {
            Conv::Number => given.as_u64()?.to_string(),
            Conv::Word => given.as_str()?.to_ascii_lowercase(),
            Conv::Text | Conv::Id => given.as_str()?.to_owned(),
            Conv::Flag => u8::from(given.as_bool()?).to_string(),
            Conv::Present(word) => match given.as_bool()? {
                true => word.to_owned(),
                false => {
                    line = line.replace(&format!(" {name}={{{name}}}"), "");
                    continue;
                }
            },
            Conv::Numbers => given
                .as_array()?
                .iter()
                .map(|r| {
                    r.get("Here")?
                        .get("Number")?
                        .as_u64()
                        .map(|n| n.to_string())
                })
                .collect::<Option<Vec<_>>>()?
                .join(","),
            Conv::Ticket => {
                let key: Ref<TicketKey> = serde_json::from_value(given.clone()).ok()?;
                match key {
                    Ref::Here(TicketKey::Number(n)) => NonZeroU64::get(n).to_string(),
                    Ref::Here(TicketKey::Key(k)) => k.as_str().to_owned(),
                    Ref::Elsewhere { .. } => return None,
                }
            }
        };
        line = line.replace(&format!("{{{name}}}"), &text);
    }
    match row.close {
        None => Some(line),
        Some(close) => {
            let note = value?.get(NOTE)?.as_str()?;
            Some(format!("{line}\n{note}\n{close}"))
        }
    }
}

/// `typed` as GitHub shows code, so the port's reader, which skips code,
/// reads no marker in it. `""` for a marker that is not writable.
pub(crate) fn cite(marker: &Marker) -> String {
    let Some(text) = typed(marker) else {
        return String::new();
    };
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    if text.contains('\n') {
        let fence = "`".repeat(longest.max(2) + 1);
        return format!("{fence}\n{text}\n{fence}");
    }
    let fence = "`".repeat(longest + 1);
    format!("{fence} {text} {fence}")
}
