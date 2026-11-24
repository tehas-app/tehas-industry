//! The writer of markers: a text and its markers made into the one text
//! GitHub keeps, a comment's body. It is the reader's inverse
//! (`marker_text::read`) and is held to it: what it writes reads back as
//! the text and the typed markers it was given, or nothing is written.
//!
//! Markers drive decisions, and a marker in a comment of the factory's
//! account is trusted, so a caller's text never carries one that was not
//! passed typed. A text is refused (`Refused(Invalid)`) when it holds, in
//! any place, a quote and code included, since industry 1.0's readers and
//! tehas 1.x's find a marker there:
//! - a comment opening of ours, opening or closing: `<!--`, white space,
//!   maybe `/`, then tehas's prefix, the prefix of industry's own markers'
//!   names (`queue::ticket`), or om's 1.0 word, in any case;
//! - a row's word and its first field, as a bare marker is written, in
//!   any case and anywhere, as 1.0's reader of the blocked marker finds
//!   one;
//! - anything the reader takes for a marker.
//!
//! A block's note and a project marker's fields are held to the same rule.
//! Another project's comment, as a handoff line of another tool, is not
//! ours and passes.
//!
//! One function, `render`, writes every marker: tehas's kinds by slice 1's
//! table (`words::marker_text`), industry's own by the forms 1.0 wrote.
//! Each goes where 1.0 put its kind (`place`).

use tehas_ports::{BlueprintNo, Got, MarkName, Marker, MarkerEdit, MarkerKind, Outcome, Refusal};

use super::marker_text::{
    ASKED, ASKED_FIELD, HOLD, OM, OM_FINGERPRINT, OM_WORD, Placed, Wrap, located, names, placed,
    read, wrap,
};
use super::words;

fn invalid() -> Outcome {
    Outcome::Refused(Refusal::Invalid)
}

fn unsupported() -> Outcome {
    Outcome::Refused(Refusal::Unsupported)
}

/// Where a marker goes in the text GitHub keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    /// Alone on the first line, the text on the next: the millwright's and
    /// a finish's (tehas's rule, its readers take them there), and
    /// industry's hold (1.0's `legacy::write`, the hold's reader takes it
    /// from the first line alone).
    Lead,
    /// On the line right after the text: the millwright's own question, as
    /// 1.0 put it (millwright/src/comment.rs lines 108 to 111).
    Next,
    /// After the text and a blank line: every other kind, as tehas 1.x put
    /// them, and om's marker, as 1.0 put it (industry/src/om.rs lines 96
    /// to 100), with the line end 1.0 wrote after it.
    After,
}

/// Where `marker` goes.
pub(crate) fn place(marker: &Marker) -> Place {
    match marker.kind() {
        MarkerKind::Millwright | MarkerKind::Finish => Place::Lead,
        MarkerKind::Project(name) if name.as_str() == HOLD => Place::Lead,
        MarkerKind::Project(name) if name.as_str() == ASKED => Place::Next,
        _ => Place::After,
    }
}

/// Whether a marker of `kind` restrains the factory: one missed makes it
/// do more. An edit never drops one (`edit_writes`). The kinds are those
/// the read-back test holds live (`tests::marker_write`): a question, a
/// hold and its clearing, a park, a finish, a last attempt, the
/// millwright's and its question, a declined choice and industry's hold.
/// Only the links (`TicketOf`, `Link`) and om's fingerprint restrain
/// nothing; a kind this copy does not know is held to restrain, failing
/// closed.
pub(crate) fn restrains(kind: &MarkerKind) -> bool {
    match kind {
        MarkerKind::TicketOf | MarkerKind::Link => false,
        MarkerKind::Project(name) => name.as_str() != OM,
        _ => true,
    }
}

fn is_om(marker: &Marker) -> bool {
    matches!(marker.kind(), MarkerKind::Project(name) if name.as_str() == OM)
}

/// The prefixes after a comment's opening that make the comment ours:
/// tehas's, that of industry's own markers' names, and om's 1.0 word.
fn prefixes(w: &Wrap) -> Vec<String> {
    let mut out = vec![w.ours.to_ascii_lowercase(), OM_WORD.to_ascii_lowercase()];
    for name in [HOLD, ASKED, OM] {
        if let Some(p) = name.split_inclusive(':').next() {
            let p = p.to_ascii_lowercase();
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// How many comment openings of ours, opening or closing, stand in `text`.
fn wrappers(text: &str, w: &Wrap) -> usize {
    wrappers_at(text, w).len()
}

/// Where each comment opening of ours, opening or closing, stands in
/// `text`.
fn wrappers_at(text: &str, w: &Wrap) -> Vec<usize> {
    let ours = prefixes(w);
    let opener = w.open.trim_end();
    text.match_indices(opener)
        .filter(|(at, open)| {
            let rest = text[at + open.len()..].trim_start_matches(char::is_whitespace);
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            ours.iter().any(|p| {
                rest.get(..p.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(p))
            })
        })
        .map(|(at, _)| at)
        .collect()
}

/// Whether `text` holds a row's word and its first field, as a bare marker
/// is written, in any case and anywhere.
fn bare_words(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    words::marker_rows().iter().any(|row| {
        names(row).first().is_some_and(|first| {
            let bare = format!("{} {first}=", row.word).to_ascii_lowercase();
            low.contains(&bare)
        })
    })
}

/// Whether a text a caller gives may not go into a body, as the module's
/// doc says. Without slice 1's table nothing can be told free of a
/// marker, so every text is refused: it fails closed.
pub(crate) fn foreign_text(text: &str) -> bool {
    let Some(w) = wrap() else {
        return true;
    };
    wrappers(text, &w) > 0 || bare_words(text) || !read(text, None).markers.is_empty()
}

/// A project marker's field name or value as it may be written: no white
/// space, no comment opening or close, nothing of ours.
fn plain(s: &str, w: &Wrap) -> bool {
    !s.contains(char::is_whitespace)
        && !s.contains(w.close)
        && !s.contains(w.open.trim_end())
        && !foreign_text(s)
}

/// The words of `marker`, alone on their line or lines: tehas's kinds by
/// slice 1's table, industry's own by the forms 1.0 wrote (the hold as
/// `legacy::write` writes it, om's marker as industry/src/om.rs line 80,
/// the millwright's own question as millwright/src/marker.rs line 104).
/// `Refused(Invalid)` for a marker that is not writable, a block's note
/// or a field that holds anything `foreign_text` refuses;
/// `Refused(Unsupported)` for a project marker 1.0 wrote no form of, and
/// a kind the table has no words for.
pub(crate) fn render(marker: &Marker) -> Got<String> {
    if !marker.writable() {
        return Err(invalid());
    }
    let w = wrap().ok_or_else(unsupported)?;
    match marker {
        Marker::Project { name, fields, .. } => project(&w, name, fields),
        Marker::LastAttempt(l) if foreign_text(&l.note) => Err(invalid()),
        _ => {
            let text = words::marker_text(marker);
            if text.is_empty() {
                Err(unsupported())
            } else {
                Ok(text)
            }
        }
    }
}

/// A project marker in the form 1.0 wrote its name in. Its key is the
/// reader's: a marker whose key is not the one its fields make does not
/// read back, and the write refuses it.
fn project(w: &Wrap, name: &MarkName, fields: &[(String, String)]) -> Got<String> {
    let ok = fields
        .iter()
        .all(|(k, v)| !k.is_empty() && !k.contains('=') && plain(k, w) && plain(v, w));
    if !ok {
        return Err(invalid());
    }
    let close = w.close;
    match name.as_str() {
        HOLD => {
            let mut line = format!("{}{HOLD}", w.open);
            for (k, v) in fields {
                line.push_str(&format!(" {k}={v}"));
            }
            Ok(format!("{line} {close}"))
        }
        OM => match fields {
            [(k, v)] if k == OM_FINGERPRINT => {
                Ok(format!("{}{OM_WORD} {OM_FINGERPRINT}={v} {close}", w.open))
            }
            _ => Err(invalid()),
        },
        ASKED => {
            let row = words::marker_row_of(&MarkerKind::Millwright).ok_or_else(unsupported)?;
            match fields {
                [(k, v)] if k == ASKED_FIELD => {
                    Ok(format!("{}{} {ASKED_FIELD}={v} {close}", w.open, row.word))
                }
                _ => Err(invalid()),
            }
        }
        _ => Err(unsupported()),
    }
}

/// `text` as the reader leaves the text around a marker it took out:
/// without the white space at its end and the blank lines at its start.
pub(crate) fn kept(text: &str) -> &str {
    let text = text.trim_end();
    let blank = text
        .split_inclusive('\n')
        .take_while(|l| l.trim().is_empty())
        .map(str::len)
        .sum::<usize>();
    &text[blank..]
}

/// `markers` in the order `write` lays them out and the reader gives them
/// back: a leading one first, the rest in the order given.
pub(crate) fn laid_out(markers: &[Marker]) -> Vec<Marker> {
    let (mut lead, rest): (Vec<Marker>, Vec<Marker>) = markers
        .iter()
        .cloned()
        .partition(|m| place(m) == Place::Lead);
    lead.extend(rest);
    lead
}

/// `text` and the rendered `lines` of `markers` laid out as `place` says,
/// unchecked. Two markers that would each be the first line are
/// `Refused(Unsupported)`.
fn compose(text: &str, markers: &[Marker], lines: &[String]) -> Got<String> {
    let mut lead: Vec<&str> = Vec::new();
    let mut tail: Vec<(&Marker, &str)> = Vec::new();
    for (m, l) in markers.iter().zip(lines) {
        match place(m) {
            Place::Lead => lead.push(l),
            Place::Next | Place::After => tail.push((m, l)),
        }
    }
    if lead.len() > 1 {
        return Err(unsupported());
    }
    let mut body = String::new();
    if let Some(l) = lead.first() {
        body.push_str(l);
        if !text.is_empty() || !tail.is_empty() {
            body.push('\n');
        }
    }
    body.push_str(text);
    if let Some((first, _)) = tail.first() {
        if !text.is_empty() {
            body.push_str(match place(first) {
                Place::Next => "\n",
                _ => "\n\n",
            });
        }
        let tail_lines: Vec<&str> = tail.iter().map(|(_, l)| *l).collect();
        body.push_str(&tail_lines.join("\n"));
        if tail.last().is_some_and(|(m, _)| is_om(m)) {
            body.push('\n');
        }
    }
    Ok(body)
}

/// The text GitHub keeps for `text` and `markers`, written on the item
/// `item` (the blueprint a comment is on), each marker where `place` puts
/// its kind. A text with no marker is kept as it is.
///
/// It is read back through `marker_text::read`, and refused unless that
/// gives `text` and `laid_out(markers)`, with no comment opening of ours
/// beside the markers' own. `Refused(Invalid)`: a text `foreign_text`
/// refuses, a marker `render` refuses, a text beside a marker that is not
/// as `kept` gives it (the reader takes its blank lines at the start and
/// the white space at the end), and a whole that does not read back: a
/// fence the text leaves open, two blocks of one kind, a marker of
/// another item, a key its fields do not make. `Refused(Unsupported)`: a
/// project marker 1.0 wrote no form of, and two markers that would each
/// be the first line. Nothing is escaped or trimmed.
pub(crate) fn write(text: &str, markers: &[Marker], item: Option<BlueprintNo>) -> Got<String> {
    let w = wrap().ok_or_else(unsupported)?;
    if foreign_text(text) {
        return Err(invalid());
    }
    let lines = markers.iter().map(render).collect::<Got<Vec<String>>>()?;
    if markers.is_empty() {
        return Ok(text.to_owned());
    }
    if kept(text) != text {
        return Err(invalid());
    }
    let body = compose(text, markers, &lines)?;
    let back = read(&body, item);
    let own: usize = lines.iter().map(|l| wrappers(l, &w)).sum();
    if back.text != text || back.markers != laid_out(markers) || wrappers(&body, &w) != own {
        return Err(invalid());
    }
    Ok(body)
}

/// A marker that reads: not unreadable, bare or unknown.
fn reads(m: &Marker) -> bool {
    !matches!(
        m,
        Marker::Unreadable { .. } | Marker::Bare { .. } | Marker::Unknown
    )
}

/// How many comment openings of ours stand in `body` outside the markers
/// that read, and in a block's note: what 1.0's and 1.x's readers, which
/// look in quotes, code and notes too, would find beside the typed
/// markers. An edit may not add one (`edit`).
fn loose(body: &str, item: Option<BlueprintNo>, w: &Wrap) -> usize {
    let (read, at) = located(body, item);
    let typed: Vec<(usize, usize)> = read
        .markers
        .iter()
        .zip(at)
        .filter(|(m, _)| reads(m))
        .filter_map(|(_, s)| s)
        .collect();
    let notes: usize = read
        .markers
        .iter()
        .map(|m| match m {
            Marker::LastAttempt(l) => wrappers(&l.note, w),
            _ => 0,
        })
        .sum();
    let outside = wrappers_at(body, w)
        .into_iter()
        .filter(|i| !typed.iter().any(|(s, e)| (*s..*e).contains(i)))
        .count();
    outside + notes
}

/// A marker of a body being edited: the marker, its bytes, and whether it
/// is still there.
type Slot = (Marker, Option<(usize, usize)>, bool);

/// Where `what` stands in `body`, when it stands there exactly once.
fn once(body: &str, what: &str) -> Option<usize> {
    let mut at = body.match_indices(what).map(|(i, _)| i);
    let first = at.next()?;
    at.next().is_none().then_some(first)
}

/// The body an edit leaves, changed in place: `body` with its text replaced
/// by `text` when given, and its markers changed as `edit` says, every
/// other byte where it was, its CRs among them. tehas's `markers::edit`
/// (console/github/src/markers.rs at da5c55804), with industry's places
/// (`place`). Each marker to change is found where the reader finds it in
/// the stored bytes (`marker_text::located`). A marker set replaces the one
/// of its kind and key that reads, in its place, or is added where `place`
/// puts its kind; one equal to the marker there changes nothing; a last
/// attempt's block set goes last, in place of an older one. One named in
/// `drop` is taken out: its own line, or its words and the one space beside
/// them where it shares a line. A marker that does not read (unreadable,
/// bare, unknown), another item's marker and a kept text stay byte for
/// byte where they stand. Besides what is asked, an edit may take the
/// white space off the body's end when it adds a marker after the text (as
/// 1.x did), joining the markers it adds with LF, and a blank line next to
/// a line it takes out. An empty text leaves the markers alone. None when
/// the body would not change.
///
/// The whole result is read back: its markers must be the ones the body
/// held, changed as asked, in order, and its text the one asked.
/// `Refused(Invalid)`: a text that `foreign_text` refuses, a marker set
/// that `render` refuses, a text beside a marker that is not as `kept`
/// gives it, and a result that holds more comment openings of ours outside
/// its typed markers than the body did. `Refused(Unsupported)`: a text to
/// replace that does not stand in the body in one piece or whose bytes
/// overlap a wrapper of this item (`marker_text::placed`: read, unknown or
/// unreadable, closed or not, one with no close to its line's end; a bare
/// marker's words and another item's wrapper are text and do not count,
/// tehas's Decided 116), a marker to
/// change whose words stay in the text, a second marker that would have to
/// be the first line, or a result that does not read back as asked.
pub(crate) fn edit(
    body: &str,
    text: Option<&str>,
    edit: &MarkerEdit,
    item: Option<BlueprintNo>,
) -> Got<Option<String>> {
    let w = wrap().ok_or_else(unsupported)?;
    if text.is_some_and(foreign_text) {
        return Err(invalid());
    }
    let words = edit.set.iter().map(render).collect::<Got<Vec<String>>>()?;
    let (before, placed) = placed(body, item);
    let mut slots: Vec<Slot> = before
        .markers
        .iter()
        .cloned()
        .zip(&placed)
        .map(|(m, p)| (m, p.span, true))
        .collect();
    let leads = |m: &Marker| place(m) == Place::Lead;
    // Changes to the stored bytes: a range and what takes its place.
    let mut cuts: Vec<(usize, usize, String)> = Vec::new();
    let mut lead: Option<(Marker, String)> = None;
    let mut tail: Vec<(Marker, String)> = Vec::new();
    match text {
        Some(t) if before.text.is_empty() => {
            if !t.is_empty() {
                let first = slots
                    .first()
                    .filter(|(m, s, _)| leads(m) && s.is_some_and(|(s, _)| s == 0));
                let at = match first {
                    Some((_, Some((_, e)), _)) => {
                        body[*e..].find('\n').map_or(body.len(), |i| e + i + 1)
                    }
                    _ => 0,
                };
                let insert = match (at, at == body.len()) {
                    (_, true) if !body.ends_with('\n') && !body.is_empty() => format!("\n{t}"),
                    (_, true) => t.to_owned(),
                    _ => format!("{t}\n\n"),
                };
                cuts.push((at, at, insert));
            }
        }
        Some(t) => {
            let s = once(body, &before.text).ok_or_else(unsupported)?;
            let e = s + before.text.len();
            // The text found once may still lie across a wrapper's bytes, as
            // in a comment the reader holds as a marker: replacing it there
            // would change the marker (tehas's Decided 116, tehas#3114). A
            // bare marker's words are text, and may be replaced; another
            // item's wrapper is no marker here, and is not placed.
            let over = |(a, b): (usize, usize)| a < e && s < b;
            let wrapper = |(m, p): (&Marker, &Placed)| {
                !matches!(m, Marker::Bare { .. }) && (p.span.is_some_and(over) || over(p.covers))
            };
            if before.markers.iter().zip(&placed).any(wrapper) {
                return Err(unsupported());
            }
            cuts.push((s, e, t.to_owned()));
        }
        None => {}
    }
    for (kind, key) in &edit.drop {
        for slot in slots.iter_mut() {
            let (m, span, live) = slot;
            if *live && reads(m) && m.kind() == *kind && m.key() == *key {
                cuts.push(take_out(body, span.ok_or_else(unsupported)?));
                *live = false;
            }
        }
    }
    for (set, words) in edit.set.iter().zip(words) {
        let old = slots.iter_mut().find(|(m, _, live)| {
            *live && reads(m) && m.kind() == set.kind() && m.key() == set.key()
        });
        match old {
            Some((m, _, _)) if m == set => {}
            Some((m, Some((s, e)), _)) if set.kind() != MarkerKind::LastAttempt => {
                cuts.push((*s, *e, words));
                *m = set.clone();
            }
            Some((_, None, _)) => return Err(unsupported()),
            old => {
                if let Some((_, span, live)) = old {
                    cuts.push(take_out(body, span.ok_or_else(unsupported)?));
                    *live = false;
                }
                if leads(set) {
                    let led = slots.iter().any(|(m, _, live)| *live && leads(m));
                    if led || lead.is_some() {
                        return Err(unsupported());
                    }
                    lead = Some((set.clone(), words));
                } else {
                    tail.push((set.clone(), words));
                }
            }
        }
    }
    // The cuts from the end of the body back, none over another.
    cuts.sort_by_key(|c| std::cmp::Reverse(c.0));
    if cuts.windows(2).any(|w| w[1].1 > w[0].0) {
        return Err(unsupported());
    }
    let mut out = body.to_owned();
    for (s, e, with) in &cuts {
        out.replace_range(*s..*e, with);
    }
    if text == Some("") {
        out = kept(&out).to_owned();
    }
    if let Some((_, words)) = &lead {
        out = match out.is_empty() {
            true => words.clone(),
            false => format!("{words}\n{out}"),
        };
    }
    if let Some((first, _)) = tail.first() {
        let end = out.trim_end().len();
        out.truncate(end);
        let last = out.rsplit('\n').next().unwrap_or_default();
        let after_marker = !last.is_empty() && read(last, item).text.trim().is_empty()
            || super::words::marker_rows()
                .iter()
                .any(|r| r.close == Some(last.trim_end_matches('\r')));
        out.push_str(match (out.is_empty(), after_marker, place(first)) {
            (true, _, _) => "",
            (false, true, _) | (false, false, Place::Next) => "\n",
            (false, false, _) => "\n\n",
        });
        let lines: Vec<&str> = tail.iter().map(|(_, w)| w.as_str()).collect();
        out.push_str(&lines.join("\n"));
        if tail.last().is_some_and(|(m, _)| is_om(m)) {
            out.push('\n');
        }
    }
    if out == body {
        return Ok(None);
    }
    let want: Vec<Marker> = lead
        .iter()
        .map(|(m, _)| m.clone())
        .chain(slots.into_iter().filter(|s| s.2).map(|s| s.0))
        .chain(tail.into_iter().map(|(m, _)| m))
        .collect();
    let after = read(&out, item);
    let wanted = match text {
        Some(t) if !after.markers.is_empty() && kept(t) != t => return Err(invalid()),
        Some(t) => t.to_owned(),
        None => before.text.clone(),
    };
    // The text as read, its words compared: where a marker shared a line,
    // the space beside it went with it.
    let one = |s: &str| {
        kept(s)
            .lines()
            .map(|l| {
                l.split([' ', '\t'])
                    .filter(|w| !w.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    if after.markers != want || one(&after.text) != one(&wanted) {
        return Err(unsupported());
    }
    if loose(&out, item, &w) > loose(body, item, &w) {
        return Err(invalid());
    }
    Ok(Some(out))
}

/// The bytes to take out of `body` with the marker at `span`: its line,
/// with its line end, when it stands alone on it, and one blank line more
/// where taking it out would leave two together; else its words and the
/// one space beside them.
fn take_out(body: &str, (s, e): (usize, usize)) -> (usize, usize, String) {
    let core = body[..e].strip_suffix('\n').unwrap_or(&body[..e]);
    let core = core.strip_suffix('\r').unwrap_or(core).len().max(s);
    let start = body[..s].rfind('\n').map_or(0, |i| i + 1);
    let end = body[core..].find('\n').map_or(body.len(), |i| core + i);
    let alone = body[start..s].trim().is_empty() && body[core..end].trim().is_empty();
    if !alone {
        let space = |b: u8| b == b' ' || b == b'\t';
        let before = s > 0 && space(body.as_bytes()[s - 1]);
        let after = body.as_bytes().get(core).copied().is_some_and(space);
        return match (before, after) {
            (_, true) => (s, core + 1, String::new()),
            (true, false) => (s - 1, core, String::new()),
            (false, false) => (s, core, String::new()),
        };
    }
    if end == body.len() {
        // The last line: the line end before it goes with it.
        let head = &body[..start];
        let head = head.strip_suffix('\n').unwrap_or(head);
        let head = head.strip_suffix('\r').unwrap_or(head);
        return (head.len(), end, String::new());
    }
    let mut end = end + 1;
    let blank_before =
        start == 0 || body[..start].ends_with("\n\n") || body[..start].ends_with("\n\r\n");
    let next = &body[end..];
    if blank_before {
        if next.starts_with("\r\n") {
            end += 2;
        } else if next.starts_with('\n') {
            end += 1;
        }
    }
    (start, end, String::new())
}
