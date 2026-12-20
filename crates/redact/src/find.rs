//! Where text holds what looks like a secret. The rules are the workshop's
//! mask (workshop-sessions' scrub module, gone at G10 slice S2) with two
//! shapes it lacked: private key blocks, which only millwright's filing
//! refused, and JWTs, which none knew. They keep the mask's word start, its
//! least lengths and its case.
//!
//! A gate that refuses ([`holds_secret`]) asks for less and more than the
//! mask. Less: a name's value, a `Bearer` word and an `Authorization` value
//! are refused only when they look like a credential, so prose such as "the
//! primary key: id" passes. More: millwright's filing refused the prefix of a
//! host's token and `sk-` inside a word with 20 or more after them, and the
//! gate keeps that, so nothing it refused passes now. The mask does not take
//! a prefix inside a word: it would hide the tail of a long hyphenated word
//! a person reads. The audit's match of a host's prefix in any case and with
//! anything after it stays the audit's own: it reads a clone's git
//! configuration, where any trace of a token is one too many.
//!
//! The prefixes of the code host's tokens come from the vetted list
//! ([`HOST`]); the shapes of everybody else's are written here.
//!
//! An App's installation token has two forms: `ghs_` and 36 letters and
//! digits, and since October 2026 `ghs_<app id>_<JWT>`, with the JWT's two
//! dots in it. So a `ghs_` token alone runs on over dots ([`token_len`]).
//! The host's other tokens kept their form, and a dot after one ends it:
//! what stands there is a file's ending or the next sentence.
//!
//! Where a `ghs_` token ends is written here and not read from the list.
//! The list calls what follows the prefix `alnum`, which describes the older
//! form only: the newer one also holds `_`, `-` and two dots.
//!
//! Text that a program wrote, such as raw JSON, a debug line or an address,
//! holds escapes, and some end in a letter or a digit: `\n`, `%3D`, a colour
//! code. Such a letter is the escape's and not the word's, so what follows it
//! starts a word ([`starts`]). That holds for the known token shapes and
//! JWTs. A private key block is found anywhere in a line.

use std::ops::Range;

use crate::HIDDEN;
use crate::shapes::HOST;

/// A shape of secret, for a refusal that says which kind without the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// A token of the code host: a prefix of the vetted list and as many
    /// after it as the list says, or more. An App's `ghs_` token may hold a
    /// JWT, and its dots are the token's.
    HostToken,
    /// `glpat-` and 16 or more after it.
    GitlabToken,
    /// `xoxb-` or `xoxp-` and 10 or more after it.
    SlackToken,
    /// `sk-` and 16 or more after it.
    ModelKey,
    /// `AKIA` and 16 or more after it.
    AwsKeyId,
    /// A PEM private key: the block from its BEGIN line to its END line, or
    /// a BEGIN line and the lines of key after it when the end is cut off.
    PrivateKey,
    /// A JSON web token: three parts with dots between, the first `eyJ`.
    Jwt,
    /// What follows `Bearer`, 8 or more long.
    Bearer,
    /// The whole value of an `Authorization` or `Proxy-Authorization`.
    Authorization,
    /// The password of `scheme://user:password@host`.
    UrlPassword,
    /// The value of a name that names a secret: `TOKEN=...`,
    /// `"password": "..."`, `--secret ...`.
    NamedValue,
}

impl Shape {
    /// Every shape, once.
    pub const ALL: [Shape; 11] = [
        Shape::HostToken,
        Shape::GitlabToken,
        Shape::SlackToken,
        Shape::ModelKey,
        Shape::AwsKeyId,
        Shape::PrivateKey,
        Shape::Jwt,
        Shape::Bearer,
        Shape::Authorization,
        Shape::UrlPassword,
        Shape::NamedValue,
    ];
}

/// The prefixes of the token shapes that are not the code host's, how long
/// the rest must be to count as one, and the shape.
const TOKENS: [(&str, usize, Shape); 5] = [
    ("glpat-", 16, Shape::GitlabToken),
    ("xoxb-", 10, Shape::SlackToken),
    ("xoxp-", 10, Shape::SlackToken),
    ("sk-", 16, Shape::ModelKey),
    ("AKIA", 16, Shape::AwsKeyId),
];

/// Every known prefix, the code host's first, as [`TOKENS`] writes a row.
fn prefixes() -> impl Iterator<Item = (&'static str, usize, Shape)> {
    HOST.iter()
        .map(|(prefix, least)| (*prefix, *least, Shape::HostToken))
        .chain(TOKENS)
}

/// The prefix of an App's installation token, the one token of the code host
/// that may hold dots. It stands in [`HOST`] too, which says how many must
/// follow it; that its rest may hold dots the list does not say.
const APP_TOKEN: &str = "ghs_";

/// How many letters and digits follow [`APP_TOKEN`] in its older form. It is
/// also the least length the host's own pattern asks of either form, with the
/// dots counted: `ghs_[A-Za-z0-9\.\-_]{36,}`.
const APP_TOKEN_LEN: usize = 36;

/// The last words of a name that names a secret: `GITHUB_TOKEN`, `apiKey`,
/// `"password"`, `--secret`.
const NAMES: &[&str] = &[
    "token",
    "password",
    "passwd",
    "pwd",
    "secret",
    "key",
    "apikey",
    "credential",
    "credentials",
];

/// The shortest word after `Bearer` taken for a token, so prose such as
/// "the bearer of" stays.
const BEARER_MIN: usize = 8;

/// The shortest first part of a JWT: `{"alg":"..."}` encodes to more.
const JWT_HEAD_MIN: usize = 10;

/// How many word characters after a token's prefix inside a word make a
/// token for the gate: millwright's filing's least length.
const INSIDE_MIN: usize = 20;

/// The shortest value with a digit in it that the gate takes for a
/// credential: "hunter2" is one, "v2" and "4096" in prose are not.
const CREDENTIAL_MIN: usize = 6;

/// The shortest value with a digit and a letter in it that the gate takes
/// for a credential: "abc12" is one, "4096" in prose is not, for the mixed
/// reading asks for a letter too.
const MIXED_MIN: usize = 5;

/// The schemes an `Authorization` value starts with.
const SCHEMES: &[&str] = &["basic", "bearer", "digest", "negotiate", "ntlm", "token"];

/// Each span of `text` that looks like a secret, with its shape, in order
/// and apart. Spans that overlap are one span, with the first one's shape.
/// Lines are read alone, but for a private key block, which spans lines.
pub fn find(text: &str) -> Vec<(Shape, Range<usize>)> {
    let found = spans(text);
    let mut out: Vec<(Shape, Range<usize>)> = Vec::new();
    for (shape, r) in found {
        match out.last_mut() {
            Some((_, last)) if r.end <= last.end => {}
            Some((_, last)) if r.start < last.end => last.end = r.end,
            _ => out.push((shape, r)),
        }
    }
    out
}

/// The first shape of secret `text` holds, for a gate that refuses. It
/// takes every token, key, JWT and password in an address [`find`] takes,
/// and a token's prefix inside a word with 20 or more word characters after
/// it. A name's value, a `Bearer` word and an `Authorization` value count
/// only when they look like a credential: 6 or more long with a digit, or
/// 5 or more with a digit and a letter; or, for a name's value, the name
/// written as code writes it or the value standing quoted; or, for
/// `Authorization`, a scheme first. So a person's prose is not refused.
/// Three shapes it lets through are the known limit, each for the same
/// reason: nothing tells them from that prose. A lowercase name with a
/// digit-less value (`token: hunter`, `apiKey=xyz`), a `Bearer` word with
/// no digit, and an `Authorization` value with no scheme and no digit.
pub fn holds_secret(text: &str) -> Option<Shape> {
    let mut found: Vec<(Shape, usize)> = spans(text)
        .into_iter()
        .filter(|(shape, r)| credential(text, *shape, r.clone()))
        .map(|(shape, r)| (shape, r.start))
        .collect();
    found.extend(inside_words(text).into_iter().map(|(s, r)| (s, r.start)));
    found.into_iter().min_by_key(|(_, at)| *at).map(|(s, _)| s)
}

/// Every span of every rule, in order, before overlapping ones are joined.
fn spans(text: &str) -> Vec<(Shape, Range<usize>)> {
    let mut found = private_keys(text);
    let mut at = 0;
    for line in text.split('\n') {
        found.extend(
            line_spans(line)
                .into_iter()
                .map(|(s, r)| (s, at + r.start..at + r.end)),
        );
        at += line.len() + 1;
    }
    found.sort_by_key(|(_, r)| (r.start, r.end));
    found
}

/// Whether the span `r` of `shape` in `text` is a credential for the gate.
/// A shape that only a credential has always is. A name's value is when the
/// name is written as code writes it (in capitals, quoted, or a `--` flag),
/// when the value itself stands quoted, or when the value looks like one;
/// `Bearer` when the word after it looks like one; `Authorization` when its
/// value starts with a scheme, or looks like one. Looking like one:
/// [`CREDENTIAL_MIN`] long or more with a digit, or [`MIXED_MIN`] long or
/// more with a digit and a letter.
fn credential(text: &str, shape: Shape, r: Range<usize>) -> bool {
    let value = &text[r.clone()];
    let digit = value.bytes().any(|b| b.is_ascii_digit());
    let looks = (value.len() >= CREDENTIAL_MIN && digit)
        || (value.len() >= MIXED_MIN && digit && value.bytes().any(|b| b.is_ascii_alphabetic()));
    match shape {
        Shape::NamedValue => looks || named_as_code(text, r.start) || quoted_value(text, r.start),
        Shape::Bearer => looks,
        Shape::Authorization => {
            let mut words = value.split_whitespace();
            let scheme = words
                .next()
                .is_some_and(|w| SCHEMES.contains(&w.to_ascii_lowercase().as_str()));
            looks || (scheme && words.next().is_some())
        }
        _ => true,
    }
}

/// Whether the name before the value at `start` is written as code writes
/// it: in capitals (`API_KEY=`), with a capitals last word after a quieter
/// prefix (`config.API_KEY=`), quoted (`"password": `) or as a flag
/// (`--token `).
fn named_as_code(text: &str, start: usize) -> bool {
    let line = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let before = text[line..start].trim_end_matches([' ', '\t', '"', '\'', '\\']);
    let before = before.strip_suffix(['=', ':']).unwrap_or(before);
    let before = before.trim_end_matches([' ', '\t', '\\']);
    let quoted = before.ends_with(['"', '\'']);
    let before = before.trim_end_matches(['"', '\'', '\\']);
    let from = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_name(*c))
        .last()
        .map_or(before.len(), |(j, _)| j);
    let name = &before[from..];
    let bare = name.trim_start_matches('-');
    // The last word decides, so a dotted prefix hides nothing: capitals and
    // digits, with no lowercase in it, is code.
    let last = bare.rsplit(['_', '-', '.']).next().unwrap_or(bare);
    let capitals = last.len() >= 2
        && last.bytes().any(|b| b.is_ascii_uppercase())
        && !last.bytes().any(|b| b.is_ascii_lowercase());
    quoted || capitals || name.starts_with("--")
}

/// Whether the value at `start` stands between quotes: an assignment that
/// writes a value quoted writes it as code, whatever the value holds.
fn quoted_value(text: &str, start: usize) -> bool {
    text[..start].ends_with(['"', '\''])
}

/// Each host token's or model key's prefix anywhere, inside a word too,
/// with 20 or more word characters after it: the shape and the span from
/// the prefix to the end of the token ([`token_len`]). This is what
/// [`holds_secret`] takes beyond [`find`], for a check that refuses and needs
/// the place, such as settings' value check, which reads an expansion out of
/// a span.
pub fn inside_words(text: &str) -> Vec<(Shape, Range<usize>)> {
    let mut out = Vec::new();
    for (prefix, _, shape) in prefixes() {
        if !matches!(shape, Shape::HostToken | Shape::ModelKey) {
            continue;
        }
        for (i, _) in text.match_indices(prefix) {
            let from = i + prefix.len();
            if let Some(len) = token_len(prefix, &text[from..], INSIDE_MIN) {
                out.push((shape, i..from + len));
            }
        }
    }
    out
}

/// `text` with each span [`find`] gives replaced by [`HIDDEN`].
pub fn mask(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (_, r) in find(text) {
        out.push_str(&text[at..r.start]);
        out.push_str(HIDDEN);
        at = r.end;
    }
    out.push_str(&text[at..]);
    out
}

fn line_spans(line: &str) -> Vec<(Shape, Range<usize>)> {
    let mut hide = Vec::new();
    hide.extend(assignments(line));
    hide.extend(flags(line).into_iter().map(|r| (Shape::NamedValue, r)));
    hide.extend(bearers(line).into_iter().map(|r| (Shape::Bearer, r)));
    hide.extend(userinfo(line).into_iter().map(|r| (Shape::UrlPassword, r)));
    hide.extend(tokens(line));
    hide.extend(jwts(line).into_iter().map(|r| (Shape::Jwt, r)));
    hide
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

/// Whether the name `name` names a secret: its last word is one of
/// [`NAMES`], or ends in a word that can only name one.
fn names_secret(name: &str) -> bool {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut lower_before = false;
    for c in name.chars() {
        if matches!(c, '_' | '-' | '.') {
            words.push(std::mem::take(&mut word));
            lower_before = false;
            continue;
        }
        if c.is_ascii_uppercase() && lower_before {
            words.push(std::mem::take(&mut word));
        }
        lower_before = c.is_ascii_lowercase() || c.is_ascii_digit();
        word.push(c.to_ascii_lowercase());
    }
    words.push(word);
    let Some(last) = words.into_iter().rev().find(|w| !w.is_empty()) else {
        return false;
    };
    NAMES.contains(&last.as_str())
        || ["token", "password", "secret", "apikey"]
            .iter()
            .any(|w| last.ends_with(w))
}

/// The value that starts at or after `from`: quoted to its closing quote,
/// else up to a space or a mark that ends a value. None when it is empty.
fn value_at(line: &str, from: usize) -> Option<Range<usize>> {
    let rest = &line[from..];
    let skipped = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    let mut s = from + skipped;
    let tail = &line[s..];
    let quote = tail
        .strip_prefix('\\')
        .unwrap_or(tail)
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\''));
    let end = if let Some(q) = quote {
        s += tail.find(q)? + 1;
        let close = line[s..].find(q).map_or(line.len(), |i| s + i);
        close - usize::from(line[s..close].ends_with('\\'))
    } else {
        line[s..]
            .find(|c: char| c.is_whitespace() || ",;\"'`)}]&|<>".contains(c))
            .map_or(line.len(), |i| s + i)
    };
    (end > s).then_some(s..end)
}

/// `NAME=value`, `name: value` and `"name": "value"`, and an
/// `Authorization` header's whole value.
fn assignments(line: &str) -> Vec<(Shape, Range<usize>)> {
    let mut hide = Vec::new();
    for (i, c) in line.char_indices() {
        if c != '=' && c != ':' {
            continue;
        }
        let after = &line[i + 1..];
        if c == ':' && (after.starts_with(':') || after.starts_with("//")) {
            continue;
        }
        if c == ':' && line[..i].ends_with(':') {
            continue;
        }
        let before = line[..i].trim_end_matches([' ', '\t']);
        let before = before.trim_end_matches(['"', '\'']);
        let before = before.trim_end_matches('\\');
        let start = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| is_name(*c))
            .last()
            .map_or(before.len(), |(j, _)| j);
        let name = before[start..].trim_start_matches('-');
        // A password in an address is the address's to hide.
        if name.is_empty() || before[..start].ends_with("://") {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower == "authorization" || lower == "proxy-authorization" {
            let s = i + 1 + (after.len() - after.trim_start().len());
            let tail = &line[s..];
            let len = tail.find(['"', '\'']).unwrap_or(tail.len());
            let end = s + tail[..len].trim_end().len();
            if end > s {
                hide.push((Shape::Authorization, s..end));
            }
        } else if names_secret(name)
            && let Some(r) = value_at(line, i + 1)
        {
            hide.push((Shape::NamedValue, r));
        }
    }
    hide
}

/// `--token value`, a flag that names a secret followed by its value.
fn flags(line: &str) -> Vec<Range<usize>> {
    let mut hide = Vec::new();
    let mut at = 0;
    while let Some(i) = line[at..].find("--").map(|i| at + i) {
        at = i + 2;
        if line[..i]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace())
        {
            continue;
        }
        let name_end = line[at..]
            .find(|c: char| !is_name(c))
            .map_or(line.len(), |j| at + j);
        let name = &line[at..name_end];
        if !line[name_end..].starts_with(' ') || !names_secret(name) {
            continue;
        }
        if line[name_end..].trim_start().starts_with('-') {
            continue;
        }
        if let Some(r) = value_at(line, name_end) {
            hide.push(r);
        }
    }
    hide
}

/// What follows `Bearer`, as an authorization says it.
fn bearers(line: &str) -> Vec<Range<usize>> {
    const SCHEME: &str = "bearer ";
    // ASCII lowering keeps every byte where it was.
    let lower = line.to_ascii_lowercase();
    let mut hide = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find(SCHEME).map(|i| at + i) {
        at = i + SCHEME.len();
        if lower[..i].chars().next_back().is_some_and(is_word) {
            continue;
        }
        let s = at + (line[at..].len() - line[at..].trim_start().len());
        let end = line[s..]
            .find(|c: char| c.is_whitespace() || "\"'`,;".contains(c))
            .map_or(line.len(), |j| s + j);
        if end >= s + BEARER_MIN {
            hide.push(s..end);
        }
    }
    hide
}

/// The password of `scheme://user:password@host`.
fn userinfo(line: &str) -> Vec<Range<usize>> {
    let mut hide = Vec::new();
    let mut at = 0;
    while let Some(i) = line[at..].find("://").map(|i| at + i) {
        at = i + 3;
        let authority_end = line[at..]
            .find(|c: char| c == '/' || c.is_whitespace() || "\"'`".contains(c))
            .map_or(line.len(), |j| at + j);
        let authority = &line[at..authority_end];
        if let Some(a) = authority.rfind('@')
            && let Some(c) = authority[..a].find(':')
            && a > c + 1
        {
            hide.push(at + c + 1..at + a);
        }
    }
    hide
}

/// The words of `line` (runs of letters, digits, `_` and `-`), with their
/// places.
fn words(line: &str, part: fn(char) -> bool) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < line.len() {
        let Some(c) = line[at..].chars().next() else {
            break;
        };
        if !part(c) {
            at += c.len_utf8();
            continue;
        }
        let end = line[at..]
            .find(|c: char| !part(c))
            .map_or(line.len(), |j| at + j);
        out.push(at..end);
        at = end;
    }
    out
}

/// The character ESC as it stands, and as JSON, Rust, C and a shell write it.
const ESC: [&str; 9] = [
    "\u{1b}", r"\x1b", r"\x1B", r"\u001b", r"\u001B", r"\u{1b}", r"\u{1B}", r"\033", r"\e",
];

/// Where the text after an escape starts, when `word`, a word of `line`,
/// begins with the end of one: a backslash and one of `nrtbf0`, `\u` or `\x`
/// and its hex digits, or `%` and two. An escape that ends in any other
/// character, as `\"` and `\u{7f}` do, ends no word's first letters, so what
/// follows it starts a word as it is.
fn after_escape(line: &str, word: &Range<usize>) -> Option<usize> {
    let before = &line[..word.start];
    let text = line[word.clone()].as_bytes();
    let hex = |from: usize, to: usize| {
        text.get(from..to)
            .is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit))
    };
    let len = if before.ends_with('\\') {
        match text.first()? {
            b'n' | b'r' | b't' | b'b' | b'f' | b'0' => 1,
            b'u' if hex(1, 5) => 5,
            b'x' if hex(1, 3) => 3,
            _ => return None,
        }
    } else if before.ends_with('%') && hex(0, 2) {
        2
    } else {
        return None;
    };
    Some(word.start + len)
}

/// Where the text after a terminal's sequence starts, when `word` begins with
/// the end of one: `ESC [`, any of the characters from space to `?`, which
/// are its numbers and marks, and a letter. Digits, `-` and `.` are such
/// marks and a word's characters too, so the word may begin with several.
fn after_sequence(line: &str, word: &Range<usize>) -> Option<usize> {
    let mark = |c: char| matches!(c, ' '..='?');
    let text = &line[word.clone()];
    let marks = text.find(|c| !mark(c))?;
    if !text[marks..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let sequence = line[..word.start]
        .trim_end_matches(mark)
        .strip_suffix('[')?;
    ESC.iter()
        .any(|esc| sequence.ends_with(esc))
        .then_some(word.start + marks + 1)
}

/// `word` as a secret may stand in it: from its own start, and from behind an
/// escape or a terminal's sequence that it begins with.
fn starts(line: &str, word: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    let behind = [after_escape(line, &word), after_sequence(line, &word)];
    std::iter::once(word.start)
        .chain(behind.into_iter().flatten())
        .map(move |start| start..word.end)
}

/// What follows the name of an ssh key type of OpenSSH's own, such as
/// `sk-ecdsa-sha2-nistp256@openssh.com`. A word that starts `sk-` there is
/// a public key's kind, not a model key. Only `sk-` gives way: no other
/// token's prefix starts an ssh key type.
const SSH_KEY_TYPE: &str = "@openssh.com";
const SSH_SECURITY_KEY: &str = "sk-";

/// How much of `rest`, the text after a token's `prefix`, is the token's:
/// the word there, when it is `min` long or more. An App's token runs on
/// over dots to the last character that is none, so a JWT in it goes whole,
/// also one cut off in any of its parts, and the full stop after it stays.
/// It counts too when its first word is short and all of it is as long as
/// the host's pattern asks. In the older form, which holds no dot, it ends at
/// its word: `.txt` after it is text. A word that holds `eyJ`, how a JWT
/// starts, is not read as that form, whatever its length.
fn token_len(prefix: &str, rest: &str, min: usize) -> Option<usize> {
    let run = |part: fn(char) -> bool| rest.find(|c| !part(c)).unwrap_or(rest.len());
    let word = run(is_word);
    let older = word == APP_TOKEN_LEN
        && rest[..word].bytes().all(|b| b.is_ascii_alphanumeric())
        && !rest[..word].contains("eyJ");
    if prefix != APP_TOKEN || older {
        return (word >= min).then_some(word);
    }
    let whole = rest[..run(is_name)].trim_end_matches('.').len();
    (word >= min || whole >= APP_TOKEN_LEN).then_some(whole)
}

/// Words in a known token shape, whole, an App's token with the dots in it.
/// A word starts after an escape too ([`starts`]).
fn tokens(line: &str) -> Vec<(Shape, Range<usize>)> {
    words(line, is_word)
        .into_iter()
        .flat_map(|r| starts(line, r))
        .filter(|r| {
            !(line[r.clone()].starts_with(SSH_SECURITY_KEY)
                && line[r.end..].starts_with(SSH_KEY_TYPE))
        })
        .filter_map(|r| {
            let (shape, len) = token_at(&line[r.start..], prefixes())?;
            Some((shape, r.start..r.start + len))
        })
        .collect()
}

/// The token `text` starts with, by the `rows` of prefixes, and its length.
/// The longest reading counts and not the first row's: a list may come to
/// name another prefix that an App's token starts with too, such as a longer
/// one, and that row reads a dot as the token's end.
fn token_at(
    text: &str,
    rows: impl Iterator<Item = (&'static str, usize, Shape)>,
) -> Option<(Shape, usize)> {
    rows.filter_map(|(prefix, min, shape)| {
        let len = token_len(prefix, text.strip_prefix(prefix)?, min)?;
        Some((shape, prefix.len() + len))
    })
    .reduce(|best, next| if next.1 > best.1 { next } else { best })
}

/// JSON web tokens, whole: three or more parts of base64url with dots
/// between, the first starting `eyJ` (`{"` encoded). A token with an empty
/// signature carries no credential, so it is not taken. And a dotted run
/// whose parts after the head are all lowercase is a name (a host, a path
/// of crates), not a token: base64 of JSON text carries digits and capitals
/// in most of its parts. The head is not its own witness for the reading,
/// for `eyJ` carries a capital of its own.
fn jwts(line: &str) -> Vec<Range<usize>> {
    words(line, |c| is_word(c) || c == '.')
        .into_iter()
        .flat_map(|r| starts(line, r))
        .filter_map(|r| {
            let run = line[r.clone()].trim_end_matches('.');
            let parts: Vec<&str> = run.split('.').collect();
            let jwt = parts.len() >= 3
                && parts[0].starts_with("eyJ")
                && parts[0].len() >= JWT_HEAD_MIN
                && parts.iter().all(|p| !p.is_empty())
                && parts[1..].iter().any(|p| {
                    p.bytes()
                        .any(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
                });
            jwt.then(|| r.start..r.start + run.len())
        })
        .collect()
}

/// The private key blocks of `text`. A block runs from `-----BEGIN` to the
/// end of the first `-----END ... PRIVATE KEY-----` after it and before the
/// next `-----BEGIN`, on any line, so the one-line form JSON writes is found
/// too. With no end, the BEGIN
/// line goes to its end, and so does each key-text line after it.
fn private_keys(text: &str) -> Vec<(Shape, Range<usize>)> {
    const BEGIN: &str = "-----BEGIN ";
    const END: &str = "-----END ";
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find(BEGIN).map(|i| at + i) {
        at = i + BEGIN.len();
        let Some(label_end) = private_label(text, at) else {
            continue;
        };
        // The end belongs to this block only before the next one begins.
        let next = text[label_end..]
            .find(BEGIN)
            .map_or(text.len(), |j| label_end + j);
        let mut from = label_end;
        let end = loop {
            let Some(j) = text[from..next].find(END).map(|j| from + j) else {
                break None;
            };
            from = j + END.len();
            if let Some(e) = private_label(text, from) {
                break Some(e + dashes(&text[e..]));
            }
        };
        let end = end.unwrap_or_else(|| cut_block_end(text, label_end));
        out.push((Shape::PrivateKey, i..end));
        at = end;
    }
    out
}

/// Where the label at `at` ends, when it is capitals and spaces that hold
/// `PRIVATE KEY`. The label is the whole run and the five hyphens that
/// close it: PGP writes `BLOCK` after the words, and those words close the
/// label too. Where no hyphens follow the run (a cut label), the end stays
/// after `PRIVATE KEY` as it was.
fn private_label(text: &str, at: usize) -> Option<usize> {
    const KEY: &str = "PRIVATE KEY";
    let len = text[at..]
        .find(|c: char| !(c.is_ascii_uppercase() || c == ' '))
        .unwrap_or(text.len() - at);
    let key_at = text[at..at + len].find(KEY)?;
    if text[at + len..].starts_with('-') {
        Some(at + len)
    } else {
        Some(at + key_at + KEY.len())
    }
}

/// How many dashes `s` starts with, up to five.
fn dashes(s: &str) -> usize {
    s.bytes().take(5).take_while(|b| *b == b'-').count()
}

/// The end of a block with no END line: its BEGIN line, and each line after
/// it that is key text. A line is key text when it holds only base64, or
/// carries a run of [`BASE64_BODY_MIN`] base64 characters (a log line may
/// stand in front of a body line, and words of prose stay far shorter), or
/// is one of the encryption headers of the old PEM form. A blank line joins
/// the block only when the line after it is key text: the blank that parts
/// those headers from the body belongs to the key. The walk stops at the
/// first line none of these is, so prose after a cut key still stands. A
/// log line that carries a run of [`BASE64_BODY_MIN`] hides with the block:
/// the mask goes wider where a real body was cut, which is the side to err.
fn cut_block_end(text: &str, from: usize) -> usize {
    let mut end = text[from..].find('\n').map_or(text.len(), |j| from + j);
    while end < text.len() {
        let next = end + 1;
        let line_end = text[next..].find('\n').map_or(text.len(), |j| next + j);
        let line = text[next..line_end].trim();
        let keep = if line.is_empty() {
            let after = text.get(line_end + 1..).unwrap_or("");
            let after_end = after.find('\n').unwrap_or(after.len());
            key_line(after[..after_end].trim())
        } else {
            key_line(line)
        };
        if !keep {
            break;
        }
        end = line_end;
    }
    end
}

/// How long a run of base64 must be for its line to be key text even when
/// something stands in front of it. Body lines run far longer; no word of
/// the prose the corpus and the next-one guard keep stands reaches it.
const BASE64_BODY_MIN: usize = 16;

/// Whether `line` (already trimmed) is key text: only base64, an encryption
/// header of the old PEM form, or a line carrying a base64 run of
/// [`BASE64_BODY_MIN`] or more.
fn key_line(line: &str) -> bool {
    !line.is_empty()
        && (line
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
            || line.starts_with("Proc-Type:")
            || line.starts_with("DEK-Info:")
            || base64_run(line) >= BASE64_BODY_MIN)
}

/// The longest run of base64 characters in `s`.
fn base64_run(s: &str) -> usize {
    let mut best = 0;
    let mut run = 0;
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=') {
            run += 1;
            best = best.max(run);
        } else {
            run = 0;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::{APP_TOKEN, Shape, prefixes, token_at};

    /// A later list may name more prefixes, before or after the App's own. A
    /// shorter or a longer one that an App's token starts with too never
    /// brings back an end at the token's first dot.
    #[test]
    fn no_other_row_of_a_list_cuts_an_app_token_at_its_first_dot() {
        let token = format!(
            "{APP_TOKEN}1234567_eyJ{0}.eyJ{0}.{0}",
            "MadeUp0Part".repeat(4)
        );
        for other in ["gh", "ghs", "ghs_1", "ghs_1234567_", "ghs_1234567_eyJ"] {
            let row = || std::iter::once((other, 16, Shape::HostToken));
            let whole = Some((Shape::HostToken, token.len()));
            let text = format!("{token} and more");
            assert_eq!(token_at(&text, row().chain(prefixes())), whole, "{other}");
            assert_eq!(token_at(&text, prefixes().chain(row())), whole, "{other}");
        }
    }
}
