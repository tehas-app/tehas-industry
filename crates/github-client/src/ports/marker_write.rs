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

use tehas_ports::{BlueprintNo, Got, MarkName, Marker, MarkerKind, Outcome, Refusal};

use super::marker_text::{
    ASKED, ASKED_FIELD, HOLD, OM, OM_FINGERPRINT, OM_WORD, Wrap, names, read, wrap,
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
        .count()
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
