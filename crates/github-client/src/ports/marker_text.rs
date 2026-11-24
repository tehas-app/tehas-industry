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
//! What is no marker, as GitHub renders it as text (tehas's reader at
//! 87ad93355, `dead` and its helpers copied as they are, so the two read
//! alike): one on a quoted line (its first character that is no white
//! space is `>`), or on a line that lazily continues a quote's paragraph
//! (a line right after a quoted line, no blank line between, that starts
//! no block of its own: not a `<!--`, a fence, a heading, a thematic break
//! or a list item); one inside a fenced code block, or an indented code
//! block (a line indented 4 columns or more, a tab to the next 4, after a
//! blank line, the text's start, a fence's close, a heading, a thematic
//! break or a line that is one HTML comment, and outside a list, with the
//! lines indented as much or blank after it); and one inside a code span
//! of one line. A cited marker is no marker: `cite` writes one as code.
//!
//! What stays live: a line indented 4 or more right after a paragraph's
//! line continues that paragraph, as CommonMark has it, so its marker
//! reads. Inside a list, an indented line is the item's text: a list's
//! continuation line is indented too. A code span across line ends, which
//! CommonMark allows, is read as no span: a known departure.

use std::num::NonZeroU64;

use serde_json::json;
use tehas_ports::{BlueprintNo, KeyText, MarkName, Marker, MarkerKey, MarkerKind, Ref, TicketKey};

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
pub(crate) struct Wrap {
    pub(crate) open: &'static str,
    pub(crate) close: &'static str,
    pub(crate) ours: &'static str,
}

pub(crate) fn wrap() -> Option<Wrap> {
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
pub(crate) fn names(row: &MarkerRow) -> Vec<&'static str> {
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
    found.extend(hold(body, &lines));
    let om = fingerprints(body, &lines, &dead, &wrap);
    found.extend(om);
    found.sort_by_key(|f| f.at);
    let spans: Vec<(usize, usize)> = found.iter().filter_map(|f| f.span).collect();
    let mut markers: Vec<Marker> = found.into_iter().filter_map(|f| f.marker).collect();
    twice(&mut markers, rows);
    Read {
        text: without(body, &lines, &spans),
        markers,
    }
}

/// Industry's own markers, as industry 1.0 wrote them, read here as the
/// ports' `Marker::Project`: the adapter is their one reader, and their
/// names are the queue's (`queue::ticket`), the one owner. The 1.0 text
/// each is read from stays as 1.0 wrote it. Each 1.0 form keeps 1.0's
/// reading where a sample shows it.
///
/// - The hold, `HOLD` with `by` and, when it waited on tickets,
///   `waited_on`: a comment's first line (`project_line`, 1.0's rule).
/// - om's marker, written by 1.0 as `tehas-om` with `OM_FINGERPRINT` and 16
///   lower-case hex: read as `OM` on any line outside a quote and code,
///   found by its fingerprint.
/// - The millwright's own question, written by 1.0 as the millwright's word
///   with `asked=` and its key alone: read as `ASKED` on any line outside a
///   quote and code, found by its key.
pub(crate) use queue::ticket::{ASKED, HOLD, OM, OM_FINGERPRINT};
/// om's word in the text 1.0 wrote, before its fingerprint.
pub(crate) const OM_WORD: &str = "tehas-om";
/// The field of the millwright's question in the text 1.0 wrote, and of
/// its key.
pub(crate) const ASKED_FIELD: &str = "asked";

/// A project marker of `name` that `key` finds, its fields as written.
fn project_of(name: &str, fields: Vec<(String, String)>, key: MarkerKey) -> Option<Marker> {
    Some(Marker::Project {
        name: MarkName::new(name).ok()?,
        key: Some(key),
        fields,
    })
}

fn unreadable_project(name: &str) -> Marker {
    match MarkName::new(name) {
        Ok(n) => Marker::Unreadable {
            kind: MarkerKind::Project(n),
        },
        Err(_) => Marker::Unknown,
    }
}

/// The millwright's question of `inner`, the text between its word and
/// the comment's close: `asked=<key>` alone, the key's whole field a
/// `MarkerKey` (letters, digits, `-`, `=` and `.`, at most 128) and the key
/// not starting with `=`. None for anything else, which then reads by the
/// millwright's row, as `Unreadable{Millwright}`: no second kind of
/// unreadable is made for it. 1.0 wrote fixed keys alone, as `no-park`.
fn asked(inner: &str) -> Option<Marker> {
    let (name, key) = inner.split_once('=')?;
    if name != ASKED_FIELD || key.is_empty() || key.starts_with('=') {
        return None;
    }
    let found = MarkerKey::new(format!("{ASKED_FIELD}={key}")).ok()?;
    project_of(ASKED, vec![(ASKED_FIELD.to_owned(), key.to_owned())], found)
}

/// A project marker of `name` that opens `text`, and the text after its
/// line, by industry 1.0's rule for a hold. It is one when the first line
/// that is not blank, with any quote marks (`>`) and spaces before it taken
/// off, begins the comment's opening and `name`: such a comment was meant
/// as one, so it is `Unreadable` of its kind unless that line is the
/// first, ends in the comment's close and holds only `field=value` words.
/// A quoted hold is unreadable, not text, as 1.0 read it. GitHub keeps a
/// comment typed in its web editor with CRLF endings; 1.0 took this line
/// with `lines()`, which drops the `\r`.
///
/// The comment's opening and close come from slice 1's rows; a test there
/// (`words::tests::every_row_of_both_tables_reads`) holds a row for every
/// kind. Were there none, nothing could be told free of a hold, so every
/// text answers held and unreadable: it fails closed, never open.
pub(crate) fn project_line<'t>(text: &'t str, name: &MarkName) -> Option<(Marker, &'t str)> {
    let Some(wrap) = wrap() else {
        let unreadable = Marker::Unreadable {
            kind: MarkerKind::Project(name.clone()),
        };
        return Some((unreadable, text));
    };
    let open = format!("{}{}", wrap.open, name.as_str());
    let meant = text
        .lines()
        .map(|l| l.trim_start_matches(|c: char| c == '>' || c.is_whitespace()))
        .find(|l| !l.is_empty())
        .is_some_and(|l| l.starts_with(&open));
    if !meant {
        return None;
    }
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let first = first.strip_suffix('\r').unwrap_or(first);
    let fields = first
        .strip_prefix(&open)
        .and_then(|l| l.strip_suffix(wrap.close))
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

/// The hold of a text, by 1.0's rule (`project_line`). Its line is taken
/// out of the text when it is the first; a hold meant on a later line, as
/// a quoted one, is unreadable and its words stay.
fn hold(body: &str, lines: &[Line]) -> Option<Found> {
    let name = MarkName::new(HOLD).ok()?;
    let (marker, _) = project_line(body, &name)?;
    let first = lines.first()?;
    let on_first = wrap().is_some_and(|w| body[first.start..first.end].starts_with(w.open));
    let span = on_first.then_some((first.start, first.next));
    Some(Found {
        at: if on_first { first.start } else { 0 },
        span,
        shadow: span.unwrap_or((0, 0)),
        marker: Some(marker),
    })
}

/// om's fingerprint markers outside a quote and code: exactly the comment
/// with `fingerprint=` and 16 lower-case hex digits, else unreadable of
/// om's kind. Each is taken out of the text.
fn fingerprints(body: &str, lines: &[Line], dead: &[(usize, usize)], wrap: &Wrap) -> Vec<Found> {
    let open = format!("{}{OM_WORD} ", wrap.open);
    let mut out = Vec::new();
    for (at, _) in body.match_indices(&open) {
        if within(dead, at) {
            continue;
        }
        let Some(line) = lines.iter().find(|l| (l.start..l.end).contains(&at)) else {
            continue;
        };
        let rest = &body[at + open.len()..line.end];
        let Some(close) = rest.find(wrap.close) else {
            out.push(Found {
                at,
                span: None,
                shadow: (at, line.end),
                marker: Some(unreadable_project(OM)),
            });
            continue;
        };
        let end = at + open.len() + close + wrap.close.len();
        let print = rest[..close]
            .trim_end()
            .strip_prefix(OM_FINGERPRINT)
            .and_then(|r| r.strip_prefix('='))
            .filter(|v| {
                v.len() == 16
                    && v.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            });
        let marker = match print {
            Some(v) if rest[..close].ends_with(' ') => {
                MarkerKey::new(format!("{OM_FINGERPRINT}={v}"))
                    .ok()
                    .and_then(|k| {
                        project_of(OM, vec![(OM_FINGERPRINT.to_owned(), v.to_owned())], k)
                    })
            }
            _ => None,
        };
        out.push(Found {
            at,
            span: Some((at, end)),
            shadow: (at, end),
            marker: Some(marker.unwrap_or_else(|| unreadable_project(OM))),
        });
    }
    out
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

/// The parts of the text that hold no marker, as the module's doc says:
/// quoted lines and their lazy continuations, fenced and indented code with
/// their fences, and the code spans of a line.
fn dead(body: &str, lines: &[Line]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    // The line before ends a block, so an indented line starts code.
    let mut after_block = true;
    let mut prev_blank = true;
    let mut quote_para = false;
    let mut code = false;
    let mut list = false;
    for l in lines {
        let raw = &body[l.start..l.end];
        let blank = raw.trim().is_empty();
        // A fence's line is indented 0 to 3 spaces; more is code inside
        // or a line of text.
        let indent = raw.len() - raw.trim_start_matches(' ').len();
        let text = (indent <= 3).then(|| &raw[indent..]);
        let deep = columns(raw) >= 4;
        if let Some((c, n)) = fence {
            out.push((l.start, l.next));
            let closes = text.is_some_and(|t| {
                let run = t.bytes().take_while(|b| *b == c).count();
                run >= n && t[run..].bytes().all(|b| b == b' ' || b == b'\t')
            });
            if closes {
                fence = None;
            }
            (after_block, prev_blank, quote_para) = (closes, false, false);
            continue;
        }
        if code && (blank || deep) {
            out.push((l.start, l.next));
            prev_blank = blank;
            continue;
        }
        code = false;
        if blank {
            (after_block, prev_blank, quote_para) = (true, true, false);
            continue;
        }
        if list && prev_blank && !deep && columns(raw) < 2 && !item(raw.trim_start()) {
            list = false;
        }
        if item(raw.trim_start()) && !deep {
            list = true;
        }
        let opened = text.and_then(opens);
        if deep && after_block && !list {
            out.push((l.start, l.next));
            code = true;
        } else if let Some(open) = opened {
            out.push((l.start, l.next));
            fence = Some(open);
        } else if raw.trim_start().starts_with('>') {
            out.push((l.start, l.next));
            quote_para = !raw.trim_start()[1..].trim().is_empty();
        } else if quote_para && !starts_block(raw) {
            out.push((l.start, l.next));
        } else {
            quote_para = false;
            spans(raw, l.start, &mut out);
        }
        let t = raw.trim();
        after_block = heading(t) || rule(t) || (t.starts_with("<!--") && t.ends_with("-->"));
        prev_blank = false;
    }
    out
}

/// The columns a line is indented by: a space one, a tab to the next 4.
fn columns(raw: &str) -> usize {
    let mut n = 0;
    for b in raw.bytes() {
        match b {
            b' ' => n += 1,
            b'\t' => n += 4 - n % 4,
            _ => break,
        }
    }
    n
}

/// Whether a line, indented 0 to 3, starts a block that ends a quote's
/// lazy paragraph: a `<!--`, a fence, a heading, a thematic break or a
/// list item.
fn starts_block(raw: &str) -> bool {
    if columns(raw) >= 4 {
        return false;
    }
    let t = raw.trim_start();
    t.starts_with("<!--") || opens(t).is_some() || heading(t) || rule(t) || item(t)
}

/// An ATX heading: 1 to 6 `#`, then a space or the line's end.
fn heading(t: &str) -> bool {
    let n = t.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&n) && t[n..].chars().next().is_none_or(|c| c == ' ' || c == '\t')
}

/// A thematic break: three or more of one of `-`, `*` and `_`, spaces
/// between.
fn rule(t: &str) -> bool {
    let marks: Vec<u8> = t.bytes().filter(|b| *b != b' ' && *b != b'\t').collect();
    marks.len() >= 3
        && matches!(marks[0], b'-' | b'*' | b'_')
        && marks.iter().all(|b| *b == marks[0])
}

/// A list item's first line: `-`, `*` or `+`, or 1 to 9 digits and `.` or
/// `)`, then a space or the line's end.
fn item(t: &str) -> bool {
    let after = match t.as_bytes().first() {
        Some(b'-' | b'*' | b'+') => &t[1..],
        _ => {
            let n = t.bytes().take_while(u8::is_ascii_digit).count();
            if !(1..=9).contains(&n) {
                return false;
            }
            match t.as_bytes().get(n) {
                Some(b'.' | b')') => &t[n + 1..],
                _ => return false,
            }
        }
    };
    after.is_empty() || after.starts_with(' ') || after.starts_with('\t')
}

/// The fence a line opens, as CommonMark and GitHub read it: three or more
/// backticks or tildes, indented 0 to 3 spaces, and a backtick fence's
/// words after it hold no backtick. It closes at a line of the same
/// character, at least as many, indented 0 to 3 spaces, with nothing but
/// spaces and tabs after them. A fence inside a list item's indent is read
/// by these rules alone, not by the item's.
fn opens(text: &str) -> Option<(u8, usize)> {
    let c = *text
        .as_bytes()
        .first()
        .filter(|c| **c == b'`' || **c == b'~')?;
    let n = text.bytes().take_while(|b| *b == c).count();
    (n >= 3 && (c == b'~' || !text[n..].contains('`'))).then_some((c, n))
}

/// The code spans of one line: a run of backticks to the next run of the
/// same length, a backslash-escaped backtick opening none. A code span
/// that crosses a line end, which CommonMark allows, is a known departure:
/// it is read as no span. A factory marker stands alone on its line, so
/// neither reaches one.
fn spans(line: &str, at: usize, out: &mut Vec<(usize, usize)>) {
    let bytes = line.as_bytes();
    let run = |from: usize| bytes[from..].iter().take_while(|b| **b == b'`').count();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        // A backtick after an odd run of backslashes is a literal one, and
        // opens nothing.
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
        let asked = row
            .filter(|r| r.kind == MarkerKind::Millwright)
            .and_then(|r| {
                whole
                    .strip_prefix(wrap.open)?
                    .strip_prefix(r.word)?
                    .strip_suffix(wrap.close)?
                    .strip_suffix(' ')?
                    .strip_prefix(' ')
            })
            .and_then(asked);
        let marker = match row {
            _ if asked.is_some() => asked.unwrap_or(Marker::Unknown),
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
