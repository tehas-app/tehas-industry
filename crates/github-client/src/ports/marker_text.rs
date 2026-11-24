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
//! What is no marker, as GitHub renders it: tehas's reader at da5c55804
//! (console/github/src/markers.rs, `lines`, `dead` and their helpers,
//! copied as they are, so the two read alike). One inside a block quote
//! (on a `>` line, or on a line that lazily continues the quote's
//! paragraph), one inside fenced or indented code, and one that may be
//! inside a code span: between two backtick runs of one length in its
//! paragraph, or its line for a heading or a table row. The reader reads
//! the text's blocks as CommonMark and GitHub's tables do, as far as a
//! marker's place needs (see `dead`): a marker in an HTML block or a
//! paragraph, at the text's level or in a list item, reads. A line ends at
//! a LF, a CRLF or a lone CR, a blank line is spaces and tabs alone, a tab
//! partly used by a container keeps its other columns, and a byte order
//! mark at the text's start is no part of it.
//!
//! A marker reads only where GitHub keeps it as hidden HTML. So it is no
//! marker either where GitHub shows its words: after a backslash that
//! escapes its `<` (an odd run of them), or in a link's or an image's
//! destination or title, or in a paragraph that opens as a link reference
//! definition. Where the reader departs from GitHub it is the safe way:
//! code spans are not paired, a link is taken without its `[`, a
//! definition without its rest, and past `MAX_NESTING` open containers
//! all is dead. A cited marker is no marker: `cite` writes one as code.
//!
//! `tests/markers_oracle.rs` holds the reader to a CommonMark and GFM
//! parser, comrak, over tehas's recorded corpus and seeded random bodies,
//! as tehas's reader is held, and industry's own markers to the finish
//! marker's answers. The hold alone is read by 1.0's first-line rule
//! (`project_line`), which reads a quoted hold as held: the safe way for
//! a restraint.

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
    located(body, item).0
}

/// [`read`], and beside each marker the bytes of the body it stands on,
/// None for one whose words stay in the text (bare, a comment with no
/// close, a hold meant on a later line). An edit changes a body in place
/// by them (`marker_write::edit`).
pub(crate) fn located(
    body: &str,
    item: Option<BlueprintNo>,
) -> (Read, Vec<Option<(usize, usize)>>) {
    let (read, at) = placed(body, item);
    (read, at.into_iter().map(|p| p.span).collect())
}

/// Where a marker read stands in a body: the bytes taken out of the text
/// for it (None when its words stay in the text), and the bytes its words
/// cover either way, the whole comment from its opening for one that has
/// a close, to its line's end for one that has none, and a hold's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) span: Option<(usize, usize)>,
    pub(crate) covers: (usize, usize),
}

/// [`located`], with the bytes each marker's words cover: an edit's text
/// replaced over any of them would change a marker (`marker_write::edit`).
pub(crate) fn placed(body: &str, item: Option<BlueprintNo>) -> (Read, Vec<Placed>) {
    let Some(wrap) = wrap() else {
        let read = Read {
            text: body.to_owned(),
            markers: Vec::new(),
        };
        return (read, Vec::new());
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
    let (mut markers, at): (Vec<Marker>, Vec<Placed>) = found
        .into_iter()
        .filter_map(|f| {
            let at = Placed {
                span: f.span,
                covers: f.shadow,
            };
            Some((f.marker?, at))
        })
        .unzip();
    twice(&mut markers, rows);
    let read = Read {
        text: without(body, &lines, &spans),
        markers,
    };
    (read, at)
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
/// with `lines()`, which drops the `\r`. A byte order mark before the text
/// is skipped, as CommonMark skips it: 1.0 read no hold behind one, and a
/// hold missed is a restraint missed.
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
    let text = text.strip_prefix(BOM).unwrap_or(text);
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
    let bom = if body[first.start..].starts_with(BOM) {
        BOM.len_utf8()
    } else {
        0
    };
    // The mark goes out of the text with the hold's line.
    let start = first.start;
    let on_first = wrap().is_some_and(|w| body[start + bom..first.end].starts_with(w.open));
    let span = on_first.then_some((start, first.end));
    // A hold meant on a later line covers the first line that is not blank.
    let meant = lines
        .iter()
        .find(|l| !body[l.start..l.end].trim().is_empty())
        .map_or((0, 0), |l| (l.start, l.end));
    Some(Found {
        at: if on_first { start } else { 0 },
        span,
        shadow: span.unwrap_or(meant),
        marker: Some(marker),
    })
}

/// The byte order mark an editor may put before a text: no part of the
/// first line's words, as CommonMark skips it.
const BOM: char = '\u{feff}';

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
        // A line ends at a LF, a CRLF or a lone CR, as CommonMark has it.
        let (end, next) = match body[start..].find(['\n', '\r']) {
            None => (body.len(), body.len()),
            Some(i) if body[start + i..].starts_with("\r\n") => (start + i, start + i + 2),
            Some(i) => (start + i, start + i + 1),
        };
        out.push(Line { start, end, next });
        start = next;
    }
    out
}

/// The parts of the text that hold no marker, as GitHub renders it: every
/// line inside a block quote (its own `>` lines and the lazy lines that
/// continue its paragraph), every line of fenced or indented code with its
/// fences, and the code spans of a line.
///
/// It reads the text's blocks as CommonMark and GitHub's tables do, line by
/// line, as far as a marker's place needs: the open quotes and list items,
/// each item by its content's indent; and the leaf a line is in: a
/// paragraph, a table, fenced or indented code, or an HTML block. A marker
/// in an HTML block or a paragraph at the text's level or in a list item
/// reads. One pass, each line looked at once per open container.
fn dead(body: &str, lines: &[Line]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut open: Vec<Container> = Vec::new();
    let mut leaf = Leaf::None;
    // The paragraph being read, from its first line's text to its last's
    // end: its code spans may cross line ends.
    let mut para_at: Option<(usize, usize)> = None;
    // Which list item the paragraph is the first content of, if any.
    let mut para_first: Option<usize> = None;
    let flush = |para_at: &mut Option<(usize, usize)>, out: &mut Vec<(usize, usize)>| {
        if let Some((s, e)) = para_at.take() {
            inline(&body[s..e], s, true, out);
        }
    };
    for l in lines {
        let line = &body[l.start..l.end];
        // A byte order mark at the text's start is no part of it.
        let bom = if l.start == 0 && line.starts_with('\u{feff}') {
            3
        } else {
            0
        };
        let mut at = Cursor::at(bom, 0);
        // The containers this line goes on.
        let mut matched = 0;
        for c in &open {
            match c {
                Container::Quote => {
                    let (n, after) = at.indent(line);
                    if n <= 3 && line[after.byte..].starts_with('>') {
                        at = Cursor::at(after.byte + 1, after.col + 1).skip_one_space(line);
                        matched += 1;
                    } else {
                        break;
                    }
                }
                Container::Item { indent, empty } => {
                    let (n, _) = at.indent(line);
                    // An item may start with one blank line at most: one
                    // still empty at a blank line closes.
                    if blank(&line[at.byte..]) && !*empty {
                        matched += 1;
                    } else if !blank(&line[at.byte..]) && n >= *indent {
                        at = at.advance(line, *indent);
                        matched += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        let rest = &line[at.byte..];
        if matched < open.len() {
            let lazy = (para(leaf) || leaf == Leaf::Deep) && !blank(rest) && !interrupts(at, line);
            if lazy {
                if leaf == Leaf::Deep || open.contains(&Container::Quote) {
                    out.push((l.start, l.next));
                } else {
                    // The lazy line is now the paragraph's last, which a
                    // delimiter row may make a table's head.
                    leaf = Leaf::Para(cells(&line[at.indent(line).1.byte..]).len());
                    let s = para_at.map_or(l.start + at.byte, |(s, _)| s);
                    para_at = Some((s, l.end));
                }
                continue;
            }
            open.truncate(matched);
            leaf = Leaf::None;
            flush(&mut para_at, &mut out);
        }
        // The leaf this line continues.
        match leaf {
            Leaf::Fence(c, n) => {
                out.push((l.start, l.next));
                let (ind, after) = at.indent(line);
                let t = &line[after.byte..];
                let run = t.bytes().take_while(|b| *b == c).count();
                if ind <= 3 && run >= n && t[run..].bytes().all(|b| b == b' ' || b == b'\t') {
                    leaf = Leaf::None;
                }
                continue;
            }
            Leaf::Indented => {
                let (ind, _) = at.indent(line);
                if blank(rest) || ind >= 4 {
                    out.push((l.start, l.next));
                    continue;
                }
                leaf = Leaf::None;
            }
            Leaf::Html(end) => {
                if end == HtmlEnd::Blank && blank(rest) {
                    leaf = Leaf::None;
                    continue;
                }
                if open.contains(&Container::Quote) {
                    out.push((l.start, l.next));
                }
                if html_ends(end, rest) {
                    leaf = Leaf::None;
                }
                continue;
            }
            Leaf::Deep => {
                out.push((l.start, l.next));
                continue;
            }
            _ => {}
        }
        // New containers, as many as the line opens, up to the cap.
        let mut deep = false;
        let before = open.len();
        // A thematic break runs to the line's end: only a start in the
        // line's tail of one mark can be one, so each item tried costs
        // nothing more.
        let tail = rule_tail(line);
        let is_rule = |from: usize| from >= tail && rule(&line[from..]);
        loop {
            let (ind, after) = at.indent(line);
            if ind >= 4 {
                break;
            }
            let t = &line[after.byte..];
            let opens_one = t.starts_with('>')
                || item(t).is_some_and(|width| {
                    let empty = blank(&t[width..]);
                    (!para(leaf)
                        || (!empty
                            && (matches!(t.as_bytes()[0], b'-' | b'*' | b'+')
                                || t.starts_with("1.")
                                || t.starts_with("1)"))))
                        && !is_rule(after.byte)
                });
            if opens_one && open.len() >= MAX_NESTING {
                deep = true;
                break;
            }
            // A container that opens in an item gives it content.
            if let Some(Container::Item { empty, .. }) = open.last_mut().filter(|_| opens_one) {
                *empty = false;
            }
            if t.starts_with('>') {
                open.push(Container::Quote);
                at = Cursor::at(after.byte + 1, after.col + 1).skip_one_space(line);
                leaf = Leaf::None;
                continue;
            }
            if let Some(width) = item(t) {
                let empty = blank(&t[width..]);
                let may = !para(leaf)
                    || (!empty
                        && (matches!(t.as_bytes()[0], b'-' | b'*' | b'+')
                            || t.starts_with("1.")
                            || t.starts_with("1)")));
                if may && !is_rule(after.byte) {
                    let marker = Cursor::at(after.byte + width, after.col + width);
                    let (spaces, content) = marker.indent(line);
                    let indent = if empty || spaces > 4 {
                        marker.col + 1 - at.col
                    } else {
                        content.col - at.col
                    };
                    open.push(Container::Item { indent, empty });
                    at = if empty || spaces > 4 {
                        marker.skip_one_space(line)
                    } else {
                        content
                    };
                    leaf = Leaf::None;
                    continue;
                }
            }
            break;
        }
        if deep {
            // Past the cap, the rest of the line and all inside it is dead.
            flush(&mut para_at, &mut out);
            leaf = Leaf::Deep;
            out.push((l.start, l.next));
            continue;
        }
        if open.len() > before {
            // A new container ends the paragraph before it.
            flush(&mut para_at, &mut out);
        }
        let rest = &line[at.byte..];
        let quoted = open.contains(&Container::Quote);
        let first = match open.last() {
            Some(Container::Item { empty, .. }) => *empty || open.len() > before,
            _ => false,
        };
        if !blank(rest) {
            for c in open.iter_mut() {
                if let Container::Item { empty, .. } = c {
                    *empty = false;
                }
            }
        }
        if blank(rest) {
            // A paragraph of link reference definitions alone leaves no
            // block: an item that held nothing else is empty again, and the
            // next blank line closes it.
            let defs = para_at.is_some_and(|(s, e)| definition(&body[s..e]));
            if let Some(Container::Item { empty, .. }) =
                para_first.filter(|_| defs).and_then(|i| open.get_mut(i))
            {
                *empty = true;
            }
            leaf = Leaf::None;
            flush(&mut para_at, &mut out);
            continue;
        }
        let (ind, after) = at.indent(line);
        let t = &line[after.byte..];
        let mut html_line = false;
        let dead_line = if ind >= 4 {
            if para(leaf) {
                leaf = Leaf::Para(cells(t).len());
                false
            } else {
                leaf = Leaf::Indented;
                true
            }
        } else if let Some((c, n)) = opens(t) {
            leaf = Leaf::Fence(c, n);
            true
        } else if let Some(end) = html_start(t, para(leaf)) {
            html_line = true;
            leaf = if html_ends(end, t) {
                Leaf::None
            } else {
                Leaf::Html(end)
            };
            false
        } else if heading(t) || (para(leaf) && setext(t)) || rule(t) {
            leaf = Leaf::None;
            false
        } else if matches!(leaf, Leaf::Para(n) if delimiter_row(t) == Some(n)) {
            // As GFM's tables have it: the paragraph's last line becomes the
            // table's head, the lines before it stay a paragraph.
            leaf = Leaf::Table;
            false
        } else if leaf == Leaf::Table {
            false
        } else {
            leaf = Leaf::Para(cells(t).len());
            false
        };
        if para(leaf) && !quoted {
            if para_at.is_none() {
                para_first = first.then(|| open.len() - 1);
            }
            let s = para_at.map_or(l.start + at.byte, |(s, _)| s);
            para_at = Some((s, l.end));
            continue;
        }
        flush(&mut para_at, &mut out);
        if dead_line || quoted {
            out.push((l.start, l.next));
        } else {
            inline(rest, l.start + at.byte, !html_line, &mut out);
        }
    }
    flush(&mut para_at, &mut out);
    out
}

/// A container a line can be in: a block quote, or a list item whose
/// content is indented by `indent` columns past its container's, `empty`
/// while no line has given it content.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Container {
    Quote,
    Item { indent: usize, empty: bool },
}

/// How many containers, quotes and list items, may be open at once. A
/// container that would go past it makes the rest of its line, and every
/// line after it while the open ones go on, dead: the safe way. It keeps
/// each line's work bounded, so a body of nested markers reads in linear
/// time.
const MAX_NESTING: usize = 100;

/// The block a line is in, past its containers. `Para` is a paragraph with
/// the count of cells of its last line, which a table's delimiter row of
/// as many cells makes a table's head. `Deep` is what is past
/// [`MAX_NESTING`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaf {
    None,
    Para(usize),
    Table,
    Deep,
    Fence(u8, usize),
    Indented,
    Html(HtmlEnd),
}

/// A paragraph, of one line or more.
fn para(leaf: Leaf) -> bool {
    matches!(leaf, Leaf::Para(_))
}

/// How an HTML block ends: at a line holding these words, or at a blank
/// line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HtmlEnd {
    Words(&'static [&'static str]),
    Blank,
}

/// A place in a line: its byte and its column, a tab going to the next 4.
#[derive(Clone, Copy)]
struct Cursor {
    byte: usize,
    col: usize,
    /// The columns left of a tab partly used: spaces before `byte`.
    extra: usize,
}

impl Cursor {
    fn at(byte: usize, col: usize) -> Cursor {
        Cursor {
            byte,
            col,
            extra: 0,
        }
    }

    /// The columns of white space from here, a partly used tab's first,
    /// and where it ends.
    fn indent(self, line: &str) -> (usize, Cursor) {
        let mut c = Cursor::at(self.byte, self.col + self.extra);
        for b in line.as_bytes()[self.byte..].iter() {
            match b {
                b' ' => c.col += 1,
                b'\t' => c.col += 4 - c.col % 4,
                _ => break,
            }
            c.byte += 1;
        }
        (c.col - self.col, c)
    }

    /// Past `n` columns of white space; of a tab that crosses the mark,
    /// the columns past it are kept, as cmark keeps them.
    fn advance(self, line: &str, n: usize) -> Cursor {
        let goal = self.col + n;
        let take = self.extra.min(n);
        let mut c = Cursor {
            byte: self.byte,
            col: self.col + take,
            extra: self.extra - take,
        };
        if c.extra > 0 {
            return c;
        }
        for b in line.as_bytes()[self.byte..].iter() {
            if c.col >= goal {
                break;
            }
            match b {
                b' ' => c.col += 1,
                b'\t' => {
                    let w = 4 - c.col % 4;
                    c.byte += 1;
                    if c.col + w > goal {
                        c.extra = c.col + w - goal;
                        c.col = goal;
                        return c;
                    }
                    c.col += w;
                    continue;
                }
                _ => break,
            }
            c.byte += 1;
        }
        c
    }

    /// Past one column of white space, if one is here: a space, or the
    /// first column of a tab, the rest of the tab kept.
    fn skip_one_space(self, line: &str) -> Cursor {
        if self.extra > 0 {
            return Cursor {
                byte: self.byte,
                col: self.col + 1,
                extra: self.extra - 1,
            };
        }
        match line.as_bytes().get(self.byte) {
            Some(b' ') => Cursor::at(self.byte + 1, self.col + 1),
            Some(b'\t') => Cursor {
                byte: self.byte + 1,
                col: self.col + 1,
                extra: 3 - self.col % 4,
            },
            _ => self,
        }
    }
}

/// A line of spaces and tabs alone. Other white space, a no-break space
/// among it, is text.
fn blank(t: &str) -> bool {
    t.bytes().all(|b| b == b' ' || b == b'\t')
}

/// Whether the rest of a line, past the containers it matched, starts a
/// block that ends a paragraph, so it is no lazy continuation of one.
fn interrupts(at: Cursor, line: &str) -> bool {
    let (ind, after) = at.indent(line);
    if ind >= 4 {
        return false;
    }
    let t = &line[after.byte..];
    // As cmark decides it, the block a line would open is tried against
    // the last container the line matched, which is no paragraph: any list
    // item and any HTML block opens, where inside the paragraph's own
    // container they would not.
    t.starts_with('>')
        || opens(t).is_some()
        || heading(t)
        || rule(t)
        || html_start(t, false).is_some()
        || item(t).is_some()
}

/// The fence a line opens, as CommonMark reads it: three or more backticks
/// or tildes, and a backtick fence's words after them hold no backtick. It
/// closes at a line of the same character, at least as many, indented 0 to
/// 3 columns, with nothing but spaces and tabs after them.
fn opens(text: &str) -> Option<(u8, usize)> {
    let c = *text
        .as_bytes()
        .first()
        .filter(|c| **c == b'`' || **c == b'~')?;
    let n = text.bytes().take_while(|b| *b == c).count();
    (n >= 3 && (c == b'~' || !text[n..].contains('`'))).then_some((c, n))
}

/// An ATX heading: 1 to 6 `#`, then a space, a tab or the line's end.
fn heading(t: &str) -> bool {
    let n = t.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&n) && t[n..].chars().next().is_none_or(|c| c == ' ' || c == '\t')
}

/// A setext heading's underline: `=` or `-` alone, spaces after.
fn setext(t: &str) -> bool {
    let t = t.trim_end_matches([' ', '\t']);
    !t.is_empty() && (t.bytes().all(|b| b == b'=') || t.bytes().all(|b| b == b'-'))
}

/// A thematic break: three or more of one of `-`, `*` and `_`, spaces and
/// tabs between.
fn rule(t: &str) -> bool {
    let marks: Vec<u8> = t.bytes().filter(|b| *b != b' ' && *b != b'\t').collect();
    marks.len() >= 3
        && matches!(marks[0], b'-' | b'*' | b'_')
        && marks.iter().all(|b| *b == marks[0])
}

/// Where the line's tail of white space and one of `-`, `*` and `_` starts.
fn rule_tail(line: &str) -> usize {
    let b = line.as_bytes();
    let mut mark = None;
    let mut i = b.len();
    while i > 0 {
        let c = b[i - 1];
        let fits = match mark {
            _ if c == b' ' || c == b'\t' => true,
            None if matches!(c, b'-' | b'*' | b'_') => {
                mark = Some(c);
                true
            }
            m => m == Some(c),
        };
        if !fits {
            break;
        }
        i -= 1;
    }
    i
}

/// A list item's marker: `-`, `*` or `+`, or 1 to 9 digits and `.` or `)`,
/// then a space, a tab or the line's end. Its width in bytes.
fn item(t: &str) -> Option<usize> {
    let width = match t.as_bytes().first() {
        Some(b'-' | b'*' | b'+') => 1,
        _ => {
            let n = t.bytes().take_while(u8::is_ascii_digit).count();
            if !(1..=9).contains(&n) || !matches!(t.as_bytes().get(n), Some(b'.' | b')')) {
                return None;
            }
            n + 1
        }
    };
    matches!(t.as_bytes().get(width), None | Some(b' ' | b'\t')).then_some(width)
}

/// A GFM table's delimiter row: cells of `-`, with `:` at either end,
/// between pipes. Its count of cells.
fn delimiter_row(t: &str) -> Option<usize> {
    let all = cells(t);
    let ok = (t.contains('|') || all.len() == 1)
        && !all.is_empty()
        && all.iter().all(|c| {
            let c = c.strip_prefix(':').unwrap_or(c);
            let c = c.strip_suffix(':').unwrap_or(c);
            !c.is_empty() && c.bytes().all(|b| b == b'-')
        });
    ok.then_some(all.len())
}

/// A table row's cells, as GFM splits one: at each `|` no backslash
/// escapes, a leading and a trailing pipe dropped.
fn cells(t: &str) -> Vec<&str> {
    let t = t.trim_matches([' ', '\t']);
    let inner = t.strip_prefix('|').unwrap_or(t);
    let inner = match inner.strip_suffix('|') {
        Some(i) if !i.ends_with('\\') => i,
        _ => inner,
    };
    let mut out = Vec::new();
    let mut from = 0;
    let b = inner.as_bytes();
    for (i, c) in b.iter().enumerate() {
        if *c == b'|' && (i == 0 || b[i - 1] != b'\\') {
            out.push(inner[from..i].trim_matches([' ', '\t']));
            from = i + 1;
        }
    }
    out.push(inner[from..].trim_matches([' ', '\t']));
    out
}

/// The block names of CommonMark's HTML blocks of the sixth kind.
const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

/// The HTML block a line, indented 0 to 3, opens, by CommonMark's seven
/// kinds, and how it ends. The seventh, a lone tag, cannot interrupt a
/// paragraph.
fn html_start(t: &str, in_para: bool) -> Option<HtmlEnd> {
    if !t.starts_with('<') {
        return None;
    }
    let low = t.to_ascii_lowercase();
    // The first kind ends at any of its four close tags, as cmark has it.
    for open in ["<script", "<pre", "<style", "<textarea"] {
        if let Some(after) = low.strip_prefix(open)
            && (after.is_empty() || after.starts_with([' ', '\t', '>']))
        {
            return Some(HtmlEnd::Words(&[
                "</script>",
                "</pre>",
                "</style>",
                "</textarea>",
            ]));
        }
    }
    if low.starts_with("<!--") {
        return Some(HtmlEnd::Words(&["-->"]));
    }
    if low.starts_with("<?") {
        return Some(HtmlEnd::Words(&["?>"]));
    }
    if low.starts_with("<![cdata[") {
        return Some(HtmlEnd::Words(&["]]>"]));
    }
    if low.starts_with("<!") && low.as_bytes().get(2).is_some_and(u8::is_ascii_alphabetic) {
        return Some(HtmlEnd::Words(&[">"]));
    }
    let name_at = if low.starts_with("</") { 2 } else { 1 };
    let name: String = low[name_at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let after = &low[name_at + name.len()..];
    if BLOCK_TAGS.contains(&name.as_str())
        && (after.is_empty() || after.starts_with([' ', '\t', '>']) || after.starts_with("/>"))
    {
        return Some(HtmlEnd::Blank);
    }
    // The seventh kind: a whole open or close tag alone on the line. The
    // first kind's open tags are taken above, so, as in cmark, its close
    // tags (`</pre>`) are of this kind.
    let lone = tag_end(&low).is_some_and(|end| blank(&low[end..]));
    (!in_para && lone).then_some(HtmlEnd::Blank)
}

/// Where a whole open tag or close tag at the start of `t` ends, as
/// CommonMark spells one: `<name`, attributes, white space, an optional
/// `/`, then `>`; or `</name`, white space, `>`. None for anything else.
fn tag_end(t: &str) -> Option<usize> {
    let b = t.as_bytes();
    let ws = |i: &mut usize| {
        let from = *i;
        while b.get(*i).is_some_and(|c| matches!(c, b' ' | b'\t')) {
            *i += 1;
        }
        *i > from
    };
    let name = |i: &mut usize| {
        if !b.get(*i).is_some_and(u8::is_ascii_alphabetic) {
            return false;
        }
        while b
            .get(*i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-')
        {
            *i += 1;
        }
        true
    };
    let mut i = 1;
    if b.get(1) == Some(&b'/') {
        i = 2;
        if !name(&mut i) {
            return None;
        }
        ws(&mut i);
        return (b.get(i) == Some(&b'>')).then_some(i + 1);
    }
    if !name(&mut i) {
        return None;
    }
    loop {
        let spaced = ws(&mut i);
        match b.get(i) {
            Some(b'>') => return Some(i + 1),
            Some(b'/') => return (b.get(i + 1) == Some(&b'>')).then_some(i + 2),
            Some(c) if spaced && (c.is_ascii_alphabetic() || matches!(c, b'_' | b':')) => {
                while b.get(i).is_some_and(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b':' | b'-')
                }) {
                    i += 1;
                }
                let at = i;
                ws(&mut i);
                if b.get(i) == Some(&b'=') {
                    i += 1;
                    ws(&mut i);
                    match b.get(i) {
                        Some(q @ (b'"' | b'\'')) => {
                            let close = t[i + 1..].find(*q as char)?;
                            i += close + 2;
                        }
                        Some(_) => {
                            let from = i;
                            while b.get(i).is_some_and(|c| {
                                !matches!(
                                    c,
                                    b' ' | b'\t' | b'"' | b'\'' | b'=' | b'<' | b'>' | b'`'
                                )
                            }) {
                                i += 1;
                            }
                            if i == from {
                                return None;
                            }
                        }
                        None => return None,
                    }
                } else {
                    i = at;
                }
            }
            _ => return None,
        }
    }
}

/// Whether a line of an HTML block ends it.
fn html_ends(end: HtmlEnd, line: &str) -> bool {
    match end {
        HtmlEnd::Words(words) => {
            let low = line.to_ascii_lowercase();
            words.iter().any(|w| low.contains(w))
        }
        HtmlEnd::Blank => false,
    }
}

/// What of a run of inline text holds no marker: the code spans of
/// [`spans`]; and where `prose` (a paragraph, a heading or a table row; not
/// an HTML block, whose text is raw), what GitHub shows as words: a `<!--`
/// after an odd run of backslashes, which escape its `<`; a link's or an
/// image's destination and title; and the whole of a paragraph that opens
/// as a link reference definition.
fn inline(text: &str, at: usize, prose: bool, out: &mut Vec<(usize, usize)>) {
    spans(text, at, out);
    if !prose {
        return;
    }
    if definition(text) {
        out.push((at, at + text.len()));
        return;
    }
    let b = text.as_bytes();
    for (i, _) in text.match_indices("<!--") {
        if escaped(b, i) {
            // Its words are shown, and are no bare marker either.
            let end = text[i..].find("-->").map_or(text.len(), |e| i + e + 3);
            out.push((at + i, at + end));
        }
    }
    for (i, _) in text.match_indices("](") {
        if let Some(end) = destination(b, i + 2).filter(|_| !escaped(b, i)) {
            out.push((at + i + 2, at + end));
            if end == b.len() {
                break;
            }
        }
    }
}

/// Whether the byte at `i` follows an odd run of backslashes.
fn escaped(b: &[u8], i: usize) -> bool {
    b[..i].iter().rev().take_while(|c| **c == b'\\').count() % 2 == 1
}

/// Whether a paragraph opens as a link reference definition: `[`, a label
/// with no unescaped `]`, then `]:`. More than CommonMark takes, the safe
/// way: the rest of the definition is not checked.
fn definition(text: &str) -> bool {
    let t = text.trim_start_matches([' ', '\t']).as_bytes();
    if t.first() != Some(&b'[') {
        return false;
    }
    let close = (1..t.len()).find(|i| t[*i] == b']' && !escaped(t, *i));
    close.is_some_and(|i| i > 1 && t.get(i + 1) == Some(&b':'))
}

/// Where an inline link's destination and title, from the byte after
/// `](`, end with their `)`: a destination in `<` and `>` or one of no
/// white space with balanced parentheses, then a title in quotes or
/// parentheses. None when no link closes there. The `[` that opens the
/// link is not looked for, the safe way. Parentheses nested deeper than
/// cmark takes (32) make the rest of the text a destination, the safe way
/// too, which also keeps the scans linear.
fn destination(b: &[u8], from: usize) -> Option<usize> {
    let space = |i: &mut usize| {
        while b
            .get(*i)
            .is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))
        {
            *i += 1;
        }
    };
    let mut i = from;
    space(&mut i);
    if b.get(i) == Some(&b'<') {
        i += 1;
        loop {
            match b.get(i)? {
                b'\n' | b'\r' | b'<' => return None,
                b'\\' => i += 2,
                b'>' => {
                    i += 1;
                    break;
                }
                _ => i += 1,
            }
        }
    } else {
        let mut depth = 0usize;
        while let Some(&c) = b.get(i) {
            match c {
                b'\\' => i += 2,
                b'(' if depth == 32 => return Some(b.len()),
                b'(' => {
                    depth += 1;
                    i += 1;
                }
                b')' if depth == 0 => break,
                b')' => {
                    depth -= 1;
                    i += 1;
                }
                c if c <= b' ' => break,
                _ => i += 1,
            }
        }
        if depth > 0 {
            return None;
        }
    }
    space(&mut i);
    let close = match b.get(i)? {
        b')' => return Some(i + 1),
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    i += 1;
    loop {
        match b.get(i)? {
            b'\\' => i += 2,
            c if *c == close => {
                i += 1;
                break;
            }
            b'(' if close == b')' => return None,
            _ => i += 1,
        }
    }
    space(&mut i);
    (b.get(i)? == &b')').then_some(i + 1)
}

/// What of a paragraph's text, or of one line, may be inside a code span:
/// for each length of backtick run, from the first run of it to the last,
/// across line ends too. A run after an odd run of backslashes counts at
/// its length and at one less. Whatever GitHub reads first (inline HTML, an
/// autolink, a link's destination) may hold a backtick that pairs nothing,
/// so no runs are paired here: a marker between two runs of one length is
/// no marker, which is the safe way. One pass over the text.
fn spans(text: &str, at: usize, out: &mut Vec<(usize, usize)>) {
    let bytes = text.as_bytes();
    // For each run length: where its first run starts, where its last
    // ends, and how many runs it has.
    let mut reach: std::collections::HashMap<usize, (usize, usize, usize)> = Default::default();
    let mut note = |len: usize, start: usize, end: usize| {
        if len > 0 {
            reach
                .entry(len)
                .and_modify(|r| (r.1, r.2) = (end, r.2 + 1))
                .or_insert((start, end, 1));
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let n = bytes[i..].iter().take_while(|b| **b == b'`').count();
        let slashes = bytes[..i].iter().rev().take_while(|b| **b == b'\\').count();
        note(n, i, i + n);
        if slashes % 2 == 1 {
            note(n - 1, i + 1, i + n);
        }
        i += n;
    }
    for (s, e, runs) in reach.into_values() {
        if runs > 1 {
            out.push((at + s, at + e));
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
