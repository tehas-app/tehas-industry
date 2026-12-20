//! The `KEY=value` files industry's secrets are kept in: what `create`
//! merges into a factory's tokens and what the gateway reads its own from.
//!
//! A factory's tehas sources the file it is given as shell, so a line must
//! mean the same to this reader as to the shell. The grammar is the part of
//! the shell's that both read alike, and a line outside it is refused rather
//! than skipped: a line the reader cannot name is one a filter cannot keep
//! off a factory. The rule is written out in docs/specs/2026-10-23-install.md,
//! "The secrets file's grammar".
//!
//! A line is one of:
//!
//! - blank: nothing, or only spaces and tabs;
//! - a comment: spaces or tabs, then `#`, then anything;
//! - an assignment: spaces or tabs, then optionally `export` and at least one
//!   space or tab, then a name, then `=` with nothing between, then a value,
//!   then optionally spaces or tabs and a `#` comment.
//!
//! A name is an ASCII letter or `_`, then ASCII letters, digits and `_`. A
//! value is empty, or one word with none of the characters the shell reads
//! specially ([`SPECIAL`]), or `'...'` with no `'` inside, or `"..."` with
//! no `"`, `\`, `$` or backquote inside. No line holds a carriage return or
//! another control character but a tab.

use std::collections::BTreeMap;

/// What an unquoted value may not hold: a space or tab ends the word, and
/// the shell expands, quotes or runs the rest. Bash, which a factory's tehas
/// sources its env with, does not expand `*`, `?` or `[` in an assignment,
/// so a login such as `app[bot]` needs no quotes. It does expand braces
/// after `export`: `export A=x{b,c}` sets `xc`.
pub(crate) const SPECIAL: &str = " \t'\"\\$`;&|<>(){}~";

/// A line of a secrets file that is not refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line<'a> {
    /// Blank, or a comment.
    Nothing,
    /// An assignment: the name, and the value without its quotes.
    Set(&'a str, String),
}

fn blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

fn is_name(s: &str) -> bool {
    s.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// What one line is, or why it is refused. The reason holds no text of the
/// line: a value written by hand with no name may hold an `=`, and what
/// stands before it is then a part of the value.
pub(crate) fn line(l: &str) -> Result<Line<'_>, String> {
    if l.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Err(if l.ends_with('\r') {
            "ends with a carriage return; save the file with Unix line ends".to_owned()
        } else {
            "holds a control character".to_owned()
        });
    }
    let rest = l.trim_start_matches([' ', '\t']);
    if rest.is_empty() || rest.starts_with('#') {
        return Ok(Line::Nothing);
    }
    let rest = match rest.strip_prefix("export") {
        Some(after) if after.bytes().next().is_some_and(blank) => {
            after.trim_start_matches([' ', '\t'])
        }
        _ => rest,
    };
    let Some(eq) = rest.find('=') else {
        return Err("is not NAME=value, a comment or blank".to_owned());
    };
    let name = &rest[..eq];
    if !is_name(name) {
        return Err(if is_name(name.trim_end_matches([' ', '\t'])) {
            "has a space before =; the shell reads NAME=value with nothing between".to_owned()
        } else {
            "has no variable name before = (letters, digits and _, not starting with a digit)"
                .to_owned()
        });
    }
    Ok(Line::Set(name, value(&rest[eq + 1..])?))
}

/// The value after `=` and what may follow it, without quotes.
fn value(v: &str) -> Result<String, &'static str> {
    let (inner, after) = match v.as_bytes().first() {
        Some(&q @ (b'\'' | b'"')) => {
            let body = &v[1..];
            let end = body
                .find(q as char)
                .ok_or("a quote that does not end on its line")?;
            let inner = &body[..end];
            if q == b'"' && inner.contains(['\\', '$', '`']) {
                return Err(
                    "a \\, $ or backquote inside double quotes, which the shell reads; use single quotes",
                );
            }
            (inner, &body[end + 1..])
        }
        _ => {
            let end = v.find([' ', '\t']).unwrap_or(v.len());
            let word = &v[..end];
            if word.contains(|c| SPECIAL.contains(c)) {
                return Err(
                    "the value has a character the shell reads specially; put it in single quotes",
                );
            }
            (word, &v[end..])
        }
    };
    let tail = after.trim_start_matches([' ', '\t']);
    if !tail.is_empty() && !(tail.starts_with('#') && tail.len() < after.len()) {
        return Err("more after the value; put the whole value in single quotes");
    }
    Ok(inner.to_owned())
}

/// The lines of a file: split at `\n` alone, so a carriage return is seen.
fn lines(text: &str) -> impl DoubleEndedIterator<Item = &str> {
    text.strip_suffix('\n').unwrap_or(text).split('\n')
}

/// Every line of `text` that is refused, as `line N: why`, in order, with
/// none of its text. Empty when the whole file reads.
pub fn problems(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    lines(text)
        .enumerate()
        .filter_map(|(i, l)| line(l).err().map(|why| format!("line {}: {why}", i + 1)))
        .collect()
}

/// The name and the value as written of a line the grammar refuses, when
/// the shell would still take it for an assignment: `export` and blanks
/// skipped, then a name with `=` right after it. `NAME =v` is none, as the
/// shell runs a command `NAME` for it.
fn as_the_shell_names(l: &str) -> Option<(&str, String)> {
    let rest = l.trim_start_matches([' ', '\t']);
    let rest = match rest.strip_prefix("export") {
        Some(after) if after.bytes().next().is_some_and(blank) => {
            after.trim_start_matches([' ', '\t'])
        }
        _ => rest,
    };
    let (name, v) = rest.split_once('=')?;
    if !is_name(name) {
        return None;
    }
    let v = v.trim();
    for q in ['"', '\''] {
        if let Some(inner) = v.strip_prefix(q).and_then(|v| v.strip_suffix(q)) {
            return Some((name, inner.to_owned()));
        }
    }
    Some((name, v.to_owned()))
}

/// The name and value a line sets: the grammar's reading, or for a line it
/// refuses the shell's name and the value as written. Only a reader of a
/// file that is not secrets, such as a factory's `instance.env`, meets the
/// second: a reader of secrets refuses the file first ([`checked`]).
fn assignment(l: &str) -> Option<(&str, String)> {
    match line(l) {
        Ok(Line::Set(n, v)) => Some((n, v)),
        Ok(Line::Nothing) => None,
        Err(_) => as_the_shell_names(l),
    }
}

/// The name a `KEY=value` line sets, with or without `export`, as the shell
/// names it. None for a blank line, a comment, and a line the shell would
/// not take for an assignment.
pub fn sets(l: &str) -> Option<&str> {
    assignment(l).map(|(n, _)| n)
}

/// The value the last line setting `name` gives, without quotes.
pub fn value_of(text: &str, name: &str) -> Option<String> {
    lines(text)
        .filter_map(assignment)
        .filter(|(n, _)| *n == name)
        .map(|(_, v)| v)
        .next_back()
}

/// Every name the text sets, with the value its last line gives.
pub fn parse(text: &str) -> BTreeMap<String, String> {
    lines(text)
        .filter_map(assignment)
        .map(|(n, v)| (n.to_owned(), v))
        .collect()
}

/// `text` as it stands when every line of it reads, or every refused line,
/// one per line, each naming `file`.
pub fn checked<'a>(file: &str, text: &'a str) -> Result<&'a str, String> {
    let problems = problems(text);
    if problems.is_empty() {
        Ok(text)
    } else {
        Err(problems
            .iter()
            .map(|p| format!("{file}: {p}"))
            .collect::<Vec<_>>()
            .join("\n"))
    }
}
