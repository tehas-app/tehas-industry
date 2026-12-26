//! How a text copied into a refusal prints: the one rule of every reader of
//! a plugin's files, here and in tehas-core.

use crate::unseen::{hidden, ignorable};

/// The most characters a text copied into a refusal prints as between its
/// quotes, its escapes and the mark of a cut counted. It is one bound for
/// every reader, so a reason that copies a text twice still fits.
pub const SHOWN_MAX: usize = 48;

/// Text from a file or a caller as a refusal shows it: as it is only when
/// it passed a grammar check (`plain`), as a well formed key, name, word,
/// id, ask or dist path, and is at most [`SHOWN_MAX`] characters; else
/// quoted as [`cut`] prints its start, so a broken or hostile value cannot
/// shape the reason. The manifest, a skill's frontmatter, the vetted list
/// and its defaults, the vouched set, the annex package, dist vetting and
/// a review's changes show the text they copy so, a parser's or serde's
/// message among it. The plugin commands of tehas-ops hold a copy of the
/// rule.
pub fn shown(text: &str, plain: bool) -> String {
    if plain && text.chars().count() <= SHOWN_MAX {
        return text.to_string();
    }
    quoted(text, Keep::Head)
}

/// A JSON value, given as its text, as a refusal shows it: a string
/// quoted, cut and escaped, anything else as JSON, quoted and cut too when
/// it is long or does not print.
pub fn json_shown(json: String) -> String {
    use serde_json::Value;
    match serde_json::from_str::<Value>(&json) {
        Ok(Value::String(s)) => shown(&s, false),
        Ok(Value::Number(_) | Value::Bool(_) | Value::Null) => shown(&json, true),
        _ => shown(&json, false),
    }
}

/// The shape of an ask, which a refusal shows bare whether or not it is a
/// grant: a word of `a-z`, `0-9` and `-`, then after a colon `a-z`, `0-9`
/// and `._-:@,=/`.
pub fn is_ask_shape(s: &str) -> bool {
    let (front, value) = s.split_once(':').unwrap_or((s, ""));
    !front.is_empty()
        && front
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-:@,=/".contains(&b))
}

/// A key of a file's shape: an ASCII letter, then ASCII letters, digits,
/// `_` and `-`. A refusal shows such a key bare, known or not.
pub fn is_key(s: &str) -> bool {
    s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `text` quoted, as [`cut`] prints the part `keep` names.
pub fn quoted(text: &str, keep: Keep) -> String {
    format!("\"{}\"", cut(text, keep))
}

/// The part of a text a cut keeps.
#[derive(Clone, Copy)]
pub enum Keep {
    /// The start, as [`shown`] keeps it: a path of a package index too.
    Head,
    /// The end, where the key or the entry at fault is in a path.
    Tail,
    /// From a little before the byte offset given, where a fault lies:
    /// at most [`LEAD_MAX`] printed characters, so the fault and the text
    /// after it always show. A text that fits whole shows whole.
    Near(usize),
}

/// The most characters [`Keep::Near`] prints before the fault: a third of
/// the room, counted as printed, escapes and all.
const LEAD_MAX: usize = SHOWN_MAX / 3;

/// `text` as it prints between quotes: every character that does not print
/// escaped, cut to the part `keep` names so that at most [`SHOWN_MAX`]
/// characters print, a `…` standing for each end cut away. The annex walk
/// of the update holds a copy of this rule for the head and the tail.
fn cut(text: &str, keep: Keep) -> String {
    match keep {
        Keep::Head => {
            let (pieces, over) = fit(text.chars(), SHOWN_MAX);
            pieces.concat() + if over { "…" } else { "" }
        }
        Keep::Tail => {
            let (mut pieces, over) = fit(text.chars().rev(), SHOWN_MAX);
            pieces.reverse();
            String::from(if over { "…" } else { "" }) + &pieces.concat()
        }
        Keep::Near(at) => {
            if !fit(text.chars(), SHOWN_MAX).1 {
                return cut(text, Keep::Head);
            }
            let mut from = at;
            let mut lead = 0;
            for (i, c) in text[..at].char_indices().rev() {
                lead += printed(c).chars().count();
                if lead > LEAD_MAX {
                    break;
                }
                from = i;
            }
            if from == 0 {
                return cut(text, Keep::Head);
            }
            let (pieces, over) = fit(text[from..].chars(), SHOWN_MAX - 1);
            format!("…{}{}", pieces.concat(), if over { "…" } else { "" })
        }
    }
}

/// The printed form of each of `chars` while they fit in `room`, and
/// whether any is left out; when one is, they fit in `room - 1`, which
/// leaves a place for the mark.
fn fit(chars: impl Iterator<Item = char>, room: usize) -> (Vec<String>, bool) {
    let mut pieces = Vec::new();
    let mut n = 0;
    for c in chars {
        let p = printed(c);
        n += p.chars().count();
        pieces.push(p);
        if n > room {
            while n >= room {
                n -= pieces.pop().map_or(0, |p| p.chars().count());
            }
            return (pieces, true);
        }
    }
    (pieces, false)
}

/// One character as a refusal prints it: escaped when it does not print
/// (controls, C1 controls, line and paragraph separators, format
/// characters such as bidi overrides, a combining mark, and what [`blank`]
/// names), else as it is.
pub fn printed(c: char) -> String {
    if !c.is_ascii() && (hidden(c) || ignorable(c) || blank(c)) {
        c.escape_unicode().to_string()
    } else {
        c.escape_debug().to_string()
    }
}

/// A character std may take for printable that prints blank: a space
/// other than U+0020, and the braille blank.
fn blank(c: char) -> bool {
    c.is_whitespace() || c == '\u{2800}'
}

/// Whether a person does not see `c`, or it turns the order of the line it
/// stands in. A space that shows as one is seen, and so is a combining mark.
pub fn unseen(c: char) -> bool {
    c.is_control() || hidden(c) || ignorable(c) || c == '\u{2800}'
}

/// One line for a person that holds text of a plugin, as it stands but for
/// each [`unseen`] character, a line end among them, shown by its code.
pub fn coded(line: &str) -> String {
    line.chars().map(coded_char).collect()
}

fn coded_char(c: char) -> String {
    if unseen(c) {
        printed(c)
    } else {
        c.to_string()
    }
}

/// Each [`unseen`] character of `text` but its tabs and line ends, once: its
/// code, the line and the character of the line where it first stands, both
/// from 1, and how many there are of it. Of the characters `most` at most.
pub fn unseen_in(text: &str, most: usize) -> Vec<(String, usize, usize, usize)> {
    let mut found: Vec<(char, usize, usize, usize)> = Vec::new();
    for (n, line) in text.split('\n').enumerate() {
        for (at, c) in line.chars().enumerate() {
            if !unseen(c) || matches!(c, '\t' | '\r') {
                continue;
            }
            let kinds = found.len();
            match found.iter_mut().find(|f| f.0 == c) {
                Some(f) => f.3 += 1,
                None if kinds < most => found.push((c, n + 1, at + 1, 1)),
                None => {}
            }
        }
    }
    let coded = |(c, line, at, many)| (coded_char(c), line, at, many);
    found.into_iter().map(coded).collect()
}

/// Why `reason` breaks the rule of a copied text, or None when it keeps
/// it: a character that does not print shows only escaped, a quoted text
/// holds at most [`SHOWN_MAX`] characters, one ends with the mark of a
/// cut, and no run of the words outside the quotes is longer than that.
#[cfg(any(test, feature = "testing"))]
pub fn unruly(reason: &str) -> Option<String> {
    if let Some(c) = reason
        .chars()
        .find(|&c| c != ' ' && !c.is_ascii_graphic() && printed(c) != c.to_string())
    {
        return Some(format!("{c:?} prints raw: {reason:?}"));
    }
    let (mut quoted, mut outside) = (Vec::new(), String::new());
    let mut chars = reason.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            outside.push(c);
            continue;
        }
        let mut inner = String::new();
        loop {
            match chars.next() {
                None => return Some(format!("a quote is left open: {reason:?}")),
                Some('"') => break,
                Some('\\') => {
                    inner.push('\\');
                    inner.extend(chars.next());
                }
                Some(d) => inner.push(d),
            }
        }
        outside.push(' ');
        quoted.push(inner);
    }
    if quoted.iter().any(|q| q.chars().count() > SHOWN_MAX) {
        return Some(format!("a quoted text over the cut: {reason:?}"));
    }
    if !quoted.iter().any(|q| q.ends_with('…')) {
        return Some(format!("no mark of a cut: {reason:?}"));
    }
    if outside.split(' ').any(|w| w.chars().count() > SHOWN_MAX) {
        return Some(format!("a bare run over the cut: {reason:?}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hostile texts and how a refusal prints each between its quotes.
    /// The annex walk of the update holds the same table against its copy
    /// of the rule, so the two copies cannot drift unseen.
    fn printed_cases() -> Vec<(String, String)> {
        let n = |s: &str, k: usize| s.repeat(k);
        vec![
            ("dist/a.js".into(), "dist/a.js".into()),
            ("x;actions[y]:ok".into(), "x;actions[y]:ok".into()),
            ("a\u{1b}[2J\u{202e}b".into(), r"a\u{1b}[2J\u{202e}b".into()),
            ("a\"b\\c".into(), r#"a\"b\\c"#.into()),
            (n("a", 48), n("a", 48)),
            (n("a", 49), format!("{}…", n("a", 47))),
            (n("\u{1b}", 10), format!("{}…", n(r"\u{1b}", 7))),
            (n("\u{202e}", 60), format!("{}…", n(r"\u{202e}", 5))),
            (n("\u{10ffff}", 200), format!("{}…", n(r"\u{10ffff}", 4))),
            (n("\u{200b}", 64), format!("{}…", n(r"\u{200b}", 5))),
            (
                "a\u{2800}\u{3164}\u{a0}\u{2003}b".into(),
                r"a\u{2800}\u{3164}\u{a0}\u{2003}b".into(),
            ),
        ]
    }

    #[test]
    fn a_copied_text_prints_as_the_annex_walk_prints_it() {
        let got: Vec<String> = printed_cases()
            .into_iter()
            .filter(|(t, want)| shown(t, false) != format!("\"{want}\""))
            .map(|(t, want)| {
                format!(
                    "{} gives {}, not \"{want}\"",
                    t.escape_debug(),
                    shown(&t, false)
                )
            })
            .collect();
        assert!(got.is_empty(), "{got:#?}");
    }

    /// A copied text prints in at most 48 characters between its quotes,
    /// its escapes counted, and a cut one ends with the mark of a cut.
    #[test]
    fn one_bound_holds_every_shown_text() {
        let mut got = Vec::new();
        for (t, want) in printed_cases() {
            let s = shown(&t, false);
            let inner = s.chars().count() - 2;
            if inner > 48 || want.ends_with('…') != s.ends_with("…\"") {
                got.push(format!("{}: {inner} characters, {s}", t.escape_debug()));
            }
        }
        assert!(got.is_empty(), "{got:#?}");
    }

    /// Paths cut to keep their end, and how each prints between its
    /// quotes: the same table the annex walk holds against its copy.
    fn tail_cases() -> Vec<(String, String)> {
        let n = |s: &str, k: usize| s.repeat(k);
        vec![
            ("dist/a.js".into(), "dist/a.js".into()),
            (
                format!("{}/x.js", n("a", 60)),
                format!("…{}/x.js", n("a", 42)),
            ),
            (
                format!("{}x.js", n("\u{202e}", 60)),
                format!("…{}x.js", n(r"\u{202e}", 5)),
            ),
        ]
    }

    #[test]
    fn a_copied_path_keeps_its_end_as_the_annex_walk_keeps_it() {
        let got: Vec<String> = tail_cases()
            .into_iter()
            .map(|(t, want)| (quoted(&t, Keep::Tail), format!("\"{want}\"")))
            .filter(|(got, want)| got != want)
            .map(|(got, want)| format!("{got}, not {want}"))
            .collect();
        assert!(got.is_empty(), "{got:#?}");
    }

    /// Default_Ignorable_Code_Point as DerivedCoreProperties-17.0.0.txt has
    /// it, line by line, and the two that are blank and not in it.
    const IGNORABLE: &str = "00AD 034F 061C 115F..1160 17B4..17B5 180B..180D 180E 180F \
        200B..200F 202A..202E 2060..2064 2065 2066..206F 3164 FE00..FE0F FEFF FFA0 \
        FFF0..FFF8 1BCA0..1BCA3 1D173..1D17A E0000 E0001 E0002..E001F E0020..E007F \
        E0080..E00FF E0100..E01EF E01F0..E0FFF 16FE4 1D159";

    /// Every character of every range is shown by its code both ways, and is
    /// found; the one before and the one after a range are no part of it.
    #[test]
    fn each_character_that_no_program_need_show_is_shown_by_its_code() {
        let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
        let ranges: Vec<_> = IGNORABLE
            .split_whitespace()
            .map(|r| r.split_once("..").unwrap_or((r, r)))
            .map(|(a, b)| hex(a)..=hex(b))
            .collect();
        let listed = |n: u32| ranges.iter().any(|r| r.contains(&n));
        let mut got = Vec::new();
        for n in ranges.iter().flat_map(|r| r.start() - 1..=r.end() + 1) {
            let c = char::from_u32(n).unwrap();
            let code = format!("\\u{{{n:x}}}");
            let ways = [
                printed(c) == code,
                coded(&c.to_string()) == code,
                unseen_in(&c.to_string(), 9) == [(code, 1, 1, 1)],
            ];
            // Unseen by another rule: a separator and a format character.
            let other = matches!(c, '\u{2029}' | '\u{fff9}');
            if ignorable(c) != listed(n)
                || (listed(n) && ways != [true; 3])
                || (!listed(n) && !other && ways[1..] != [false; 2])
            {
                got.push(format!("{n:x}: {ways:?}"));
            }
        }
        assert!(got.is_empty(), "{} of them: {got:?}", got.len());
        assert_eq!(
            ranges.iter().map(|r| r.clone().count()).sum::<usize>(),
            4176
        );
    }

    /// The characters that print blank or stack on the one before them
    /// are escaped too: spaces other than U+0020, the Hangul fillers, the
    /// braille blank, and a combining mark.
    #[test]
    fn a_blank_looking_character_is_shown_escaped() {
        let got: Vec<String> = [
            '\u{a0}', '\u{1680}', '\u{2000}', '\u{2007}', '\u{200a}', '\u{202f}', '\u{205f}',
            '\u{3000}', '\u{115f}', '\u{1160}', '\u{3164}', '\u{ffa0}', '\u{2800}', '\u{180e}',
            '\u{336}',
        ]
        .into_iter()
        .filter(|c| shown(&format!("a{c}b"), false) != format!("\"a{}b\"", c.escape_unicode()))
        .map(|c| format!("{}", c.escape_unicode()))
        .collect();
        assert!(got.is_empty(), "raw: {got:?}");
    }
}
