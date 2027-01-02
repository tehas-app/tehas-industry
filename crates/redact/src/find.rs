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
//! starts a word ([`behind`]). That holds for the known token shapes, JWTs,
//! a name that names a secret, a flag and `Bearer`. A private key block is
//! found anywhere in a line.
//!
//! Every rule reads a line in time near its length: a place inside a token
//! already found is not read again, and a run that many places share is
//! read once ([`Reach`], [`Next`]).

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
    /// A key to a factory's read port: `tehasr_`, its id of 8 hex digits, `_`
    /// and 43 of base64url. It counts inside a word too, and cut short once a
    /// character of its secret is there; all of the word after it goes.
    ReadKey,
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
    pub const ALL: [Shape; 12] = [
        Shape::HostToken,
        Shape::GitlabToken,
        Shape::SlackToken,
        Shape::ModelKey,
        Shape::AwsKeyId,
        Shape::ReadKey,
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

/// What a key to a factory's read port begins with, before its id.
const READ_KEY: &str = "tehasr_";

/// How many hex digits its id has.
const READ_KEY_ID: usize = 8;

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
    find_joined(text, &[])
}

/// [`find`] for a text out of which something was taken, as a terminal's
/// control characters are: `joins` are the places in it where what stood on
/// either side came together. A secret may start at one though a word's
/// character stands before it, so a token that a sequence parted from the
/// word before it is found as it stood.
pub fn find_joined(text: &str, joins: &[usize]) -> Vec<(Shape, Range<usize>)> {
    let mut joins = joins.to_vec();
    joins.sort_unstable();
    joins.dedup();
    let found = spans(
        text,
        Joins {
            places: &joins,
            ..Joins::default()
        },
    );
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
    // The spans come in order of their starts, so each kind is looked for
    // from where the last look stopped, however much the spans overlap.
    let mut digits = Next::new(|c| c.is_ascii_digit());
    let mut letters = Next::new(|c| c.is_ascii_alphabetic());
    let mut found: Vec<(Shape, usize)> = spans(text, Joins::default())
        .into_iter()
        .filter(|(shape, r)| {
            let digit = digits.after(text, r.start) < r.end;
            let letter = letters.after(text, r.start) < r.end;
            credential(text, *shape, r.clone(), digit, letter)
        })
        .map(|(shape, r)| (shape, r.start))
        .collect();
    found.extend(inside_words(text).into_iter().map(|(s, r)| (s, r.start)));
    found.into_iter().min_by_key(|(_, at)| *at).map(|(s, _)| s)
}

/// Every span of every rule, in order, before overlapping ones are joined.
fn spans(text: &str, joins: Joins) -> Vec<(Shape, Range<usize>)> {
    let mut found = private_keys(text);
    let mut at = 0;
    for line in text.split('\n') {
        found.extend(
            line_spans(line, joins.of_line(at))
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
/// more with a digit and a letter. Whether the value holds a `digit` and a
/// `letter` the caller says, who reads that once for many values.
fn credential(text: &str, shape: Shape, r: Range<usize>, digit: bool, letter: bool) -> bool {
    let value = &text[r.clone()];
    let looks = digit && (value.len() >= CREDENTIAL_MIN || (value.len() >= MIXED_MIN && letter));
    match shape {
        Shape::NamedValue => looks || named_as_code(text, r.start) || quoted_value(text, r.start),
        Shape::Bearer => looks,
        // A scheme first, and a word after it: the value is trimmed, so a
        // space after the scheme has a word after it.
        Shape::Authorization => {
            let scheme = SCHEMES.iter().any(|s| {
                value
                    .get(..s.len())
                    .is_some_and(|w| w.eq_ignore_ascii_case(s))
                    && value[s.len()..].starts_with(char::is_whitespace)
            });
            looks || scheme
        }
        _ => true,
    }
}

/// Whether the name before the value at `start` is written as code writes
/// it: in capitals (`API_KEY=`), with a capitals last word after a quieter
/// prefix (`config.API_KEY=`), quoted (`"password": `) or as a flag
/// (`--token `). The name may stand behind an escape ([`behind`]), as raw
/// JSON writes `\nTOKEN=`. Nothing that is trimmed here ends a line, so the
/// name is read from its own line.
fn named_as_code(text: &str, start: usize) -> bool {
    let before = text[..start].trim_end_matches([' ', '\t', '"', '\'', '\\']);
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
    quoted
        || names(text, from..before.len(), Joins::default()).any(|at| {
            let name = &text[at..before.len()];
            let bare = name.trim_start_matches('-');
            // The last word decides, so a dotted prefix hides nothing:
            // capitals and digits, with no lowercase in it, is code.
            let last = bare.rsplit(['_', '-', '.']).next().unwrap_or(bare);
            let capitals = last.len() >= 2
                && last.bytes().any(|b| b.is_ascii_uppercase())
                && !last.bytes().any(|b| b.is_ascii_lowercase());
            capitals || name.starts_with("--")
        })
}

/// The places in `r` of `line` where the name there may start: where it
/// stands, then behind each escape it begins with ([`behind`]), those with
/// nothing but hyphens after them left out.
fn names(line: &str, r: Range<usize>, joins: Joins) -> impl Iterator<Item = usize> {
    let letter = line[r.clone()].trim_end_matches('-').len() + r.start;
    behind(line, r, joins)
        .into_iter()
        .filter(move |(at, _)| *at < letter)
        .map(|(at, _)| at)
}

/// A name, read once from its end, for each place it may start at: a line
/// with a join at each character gives a long name as many places, and each
/// is then asked in a few steps, not by reading the name again.
struct Name {
    /// The last word of the whole name: a name that starts later has its
    /// own start as the word's when that is later.
    last: Range<usize>,
    /// The places from which the name, its hyphens at the front trimmed, is
    /// `Authorization` or `Proxy-Authorization`.
    authorization: Vec<std::ops::RangeInclusive<usize>>,
}

impl Name {
    /// The name in `r` of `line`, whose characters are a name's.
    fn of(line: &str, r: Range<usize>) -> Self {
        let b = line.as_bytes();
        let separator = |i: usize| matches!(b[i], b'_' | b'-' | b'.');
        let mut end = r.end;
        while end > r.start && separator(end - 1) {
            end -= 1;
        }
        let mut start = end;
        while start > r.start && !separator(start - 1) {
            start -= 1;
        }
        // Words part where a capital follows a small letter or a digit too.
        if let Some(k) = (start + 1..end).rev().find(|k| {
            b[*k].is_ascii_uppercase()
                && (b[k - 1].is_ascii_lowercase() || b[k - 1].is_ascii_digit())
        }) {
            start = k;
        }
        let mut authorization = Vec::new();
        for word in ["authorization", "proxy-authorization"] {
            let Some(q) = r.end.checked_sub(word.len()).filter(|q| *q >= r.start) else {
                continue;
            };
            if line[q..r.end].eq_ignore_ascii_case(word) {
                let mut h = q;
                while h > r.start && b[h - 1] == b'-' {
                    h -= 1;
                }
                authorization.push(h..=q);
            }
        }
        Self {
            last: start..end,
            authorization,
        }
    }

    /// Whether the name from `at` is `Authorization`.
    fn authorization(&self, at: usize) -> bool {
        self.authorization.iter().any(|r| r.contains(&at))
    }

    /// Whether the name from `at` names a secret: its last word is one of
    /// [`NAMES`], or ends in a word that can only name one ([`secret_word`]).
    /// Words part at `_`, `-` and `.`, and where a capital follows a small
    /// letter or a digit.
    fn secret(&self, line: &str, at: usize) -> bool {
        let from = self.last.start.max(at);
        from < self.last.end && secret_word(&line[from..self.last.end])
    }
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
        let (mut word_runs, mut name_runs) = (Reach::new(is_word), Reach::new(is_name));
        for (i, _) in text.match_indices(prefix) {
            let from = i + prefix.len();
            let (word, _) = word_runs.from(text, from);
            let whole = || name_runs.from(text, from).1;
            if let Some(len) = token_len(prefix, &text[from..], word, whole, INSIDE_MIN) {
                out.push((shape, i..from + len));
            }
        }
    }
    out
}

/// `text` with each span [`find`] gives replaced by [`HIDDEN`].
pub fn mask(text: &str) -> String {
    mask_joined(text, &[])
}

/// `text` with each span [`find_joined`] gives replaced by [`HIDDEN`].
pub fn mask_joined(text: &str, joins: &[usize]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (_, r) in find_joined(text, joins) {
        out.push_str(&text[at..r.start]);
        out.push_str(HIDDEN);
        at = r.end;
    }
    out.push_str(&text[at..]);
    out
}

fn line_spans(line: &str, joins: Joins) -> Vec<(Shape, Range<usize>)> {
    let runs = Runs::default();
    let joins = joins.with_runs(&runs);
    let mut hide = Vec::new();
    hide.extend(assignments(line, joins));
    hide.extend(
        flags(line, joins)
            .into_iter()
            .map(|r| (Shape::NamedValue, r)),
    );
    hide.extend(bearers(line, joins).into_iter().map(|r| (Shape::Bearer, r)));
    hide.extend(userinfo(line).into_iter().map(|r| (Shape::UrlPassword, r)));
    hide.extend(tokens(line, joins));
    hide.extend(read_keys(line).into_iter().map(|r| (Shape::ReadKey, r)));
    hide.extend(jwts(line, joins).into_iter().map(|r| (Shape::Jwt, r)));
    hide
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

/// Whether `last`, the last word of a name, is one of [`NAMES`] or ends in
/// a word that can only name a secret, in any case. Only its length and its
/// end are read.
fn secret_word(last: &str) -> bool {
    let ends = |w: &str| {
        last.len() >= w.len()
            && last.as_bytes()[last.len() - w.len()..].eq_ignore_ascii_case(w.as_bytes())
    };
    NAMES.iter().any(|n| last.eq_ignore_ascii_case(n))
        || ["token", "password", "secret", "apikey"]
            .into_iter()
            .any(ends)
}

/// Whether `c` ends a value that is not quoted.
fn ends_value(c: char) -> bool {
    c.is_whitespace() || ",;\"'`)}]&|<>".contains(c)
}

/// The value that starts at or after `from`: quoted to its closing quote,
/// else up to a space or a mark that ends a value ([`ends_value`], looked
/// for through `ends`). None when it is empty.
fn value_at(line: &str, from: usize, ends: &mut Next) -> Option<Range<usize>> {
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
        ends.after(line, s)
    };
    (end > s).then_some(s..end)
}

/// `NAME=value`, `name: value` and `"name": "value"`, and an
/// `Authorization` header's whole value. The name may stand behind an escape
/// ([`names`]).
fn assignments(line: &str, joins: Joins) -> Vec<(Shape, Range<usize>)> {
    let mut hide = Vec::new();
    let mut ends = Next::new(ends_value);
    let mut quotes = Next::new(|c| matches!(c, '"' | '\''));
    // A quote, and where the spaces before it start: many values may end
    // at one quote, and its spaces are read once.
    let mut close = (usize::MAX, 0);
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
        // A password in an address is the address's to hide.
        if before[..start].ends_with("://") {
            continue;
        }
        let name = Name::of(line, start..before.len());
        let mut found = names(line, start..before.len(), joins);
        let Some(at) = found.find(|at| name.authorization(*at) || name.secret(line, *at)) else {
            continue;
        };
        if name.authorization(at) {
            let s = i + 1 + (after.len() - after.trim_start().len());
            let quote = quotes.after(line, s);
            if close.0 != quote {
                close = (quote, line[..quote].trim_end().len());
            }
            let end = close.1.max(s);
            if end > s {
                hide.push((Shape::Authorization, s..end));
            }
        } else if let Some(r) = value_at(line, i + 1, &mut ends) {
            hide.push((Shape::NamedValue, r));
        }
    }
    hide
}

/// `--token value`, a flag that names a secret followed by its value. It
/// stands where a word starts ([`starts_word`]): after a space or a mark, at
/// the line's start, or behind an escape.
fn flags(line: &str, joins: Joins) -> Vec<Range<usize>> {
    let mut hide = Vec::new();
    let mut ends = Next::new(ends_value);
    let mut name_ends = Next::new(|c| !is_name(c));
    let mut last: Option<(usize, Option<Range<usize>>)> = None;
    // The name that ends at a place, read once for the flags that share it.
    let mut named: Option<(usize, Name)> = None;
    let mut at = 0;
    while let Some(i) = line[at..].find("--").map(|i| at + i) {
        at = i + 2;
        if !starts_word(line, i, joins) {
            continue;
        }
        let name_end = name_ends.after(line, at);
        if !line[name_end..].starts_with(' ') {
            continue;
        }
        if named.as_ref().is_none_or(|(end, _)| *end != name_end) {
            named = Some((name_end, Name::of(line, at..name_end)));
        }
        if !named
            .as_ref()
            .is_some_and(|(_, name)| name.secret(line, at))
        {
            continue;
        }
        // Flags that end at one place, as `--a--token` behind a join has
        // them, share the value after it: it is read once.
        let value = match &last {
            Some((end, value)) if *end == name_end => value.clone(),
            _ => {
                let value = if line[name_end..].trim_start().starts_with('-') {
                    None
                } else {
                    value_at(line, name_end, &mut ends)
                };
                last = Some((name_end, value.clone()));
                value
            }
        };
        if let Some(r) = value
            && hide.last() != Some(&r)
        {
            hide.push(r);
        }
    }
    hide
}

/// What follows `Bearer`, as an authorization says it. The word starts a
/// word of its own, also behind an escape.
fn bearers(line: &str, joins: Joins) -> Vec<Range<usize>> {
    const SCHEME: &str = "bearer ";
    // ASCII lowering keeps every byte where it was.
    let lower = line.to_ascii_lowercase();
    let mut hide = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find(SCHEME).map(|i| at + i) {
        at = i + SCHEME.len();
        if !starts_word(line, i, joins) {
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

/// ESC, which opens a terminal's sequences.
const ESC: u32 = 0x1b;

/// What follows ESC to open a terminal's control sequence: `[`.
const OPEN: u32 = 0x5b;

/// The one character that opens a control sequence alone.
const CSI: u32 = 0x9b;

/// The letters that end an escape of one letter after a backslash: the
/// short forms of C, JSON and Python, and ESC as a shell and terminfo write
/// it. Others, such as `\q`, are no escape, and a word goes on through them.
const LETTERS: &[u8] = b"nrtbfvaeENB";

/// The character a letter of [`LETTERS`] stands for after a backslash, for
/// those that stand for one.
fn letter_value(b: u8) -> Option<u32> {
    Some(match b {
        b'n' => 0x0a,
        b'r' => 0x0d,
        b't' => 0x09,
        b'b' => 0x08,
        b'f' => 0x0c,
        b'v' => 0x0b,
        b'a' => 0x07,
        b'e' | b'E' => ESC,
        _ => return None,
    })
}

/// How often a percent sign may be encoded again (`%25`) before the escape
/// it opens: as often as [`LOOK`] holds, far more than an address is ever
/// encoded, and a bound, so that a long run of `25` costs a few looks. The
/// `25`s count as one escape with the digits after them ([`escapes_at`]),
/// so up to 32 hide what follows; 33 or more are past the bound.
const PERCENT_DEPTH: usize = LOOK / 2;

/// How many characters written otherwise than as they stand a run of a
/// sequence's marks or intermediates is read through: a sequence holds few.
const WRITTEN: usize = 4;

/// The most places [`behind`] reads from one start, itself and those behind
/// the escapes it begins with, one after another. A bound, so that a word of
/// repeated escapes costs a few looks.
const PLACES: usize = 16;

/// How far a run that an escape is part of is read: the word before a name,
/// a flag or `Bearer`, the underscores before a token, a control sequence's
/// marks where some are written. Escapes are short, and so is a run of
/// them; a longer run is read no further, so a line of repeats costs a few
/// looks at each place. A control sequence's marks as they stand are read
/// however many there are, each run once for the line ([`Runs`]).
const LOOK: usize = 64;

/// How many of the bytes `text` starts with, up to [`LOOK`] and one more,
/// are of the kind `part`.
fn bytes_of(text: impl Iterator<Item = u8>, part: fn(u8) -> bool) -> usize {
    text.take(LOOK + 1).take_while(|b| part(*b)).count()
}

/// Whether `c` is one of a control sequence's numbers and marks: from space
/// to `?`.
fn mark(c: u32) -> bool {
    (0x20..=0x3f).contains(&c)
}

/// Whether `c` is an intermediate of a sequence ESC opens: from space to `/`.
fn intermediate(c: u32) -> bool {
    (0x20..=0x2f).contains(&c)
}

/// Places where a word may start though a word's character stands before
/// them: where something was taken out of a text and what stood on either
/// side came together. In order, as places of the whole text; a line reads
/// them from its offset.
#[derive(Clone, Copy, Default)]
struct Joins<'a> {
    places: &'a [usize],
    offset: usize,
    /// The line's long runs of marks, read once for it ([`Runs`]).
    runs: Option<&'a Runs>,
}

impl<'a> Joins<'a> {
    /// The same places, read by the line that starts at `offset`.
    fn of_line(self, offset: usize) -> Self {
        Self {
            offset,
            runs: None,
            ..self
        }
    }

    /// The same places, with `runs` read for the line.
    fn with_runs(self, runs: &'a Runs) -> Self {
        Self {
            runs: Some(runs),
            ..self
        }
    }

    /// The places inside `r` of the line, after its start: none when `r`
    /// is empty, though a join stands at its start, as one may at a `=` with
    /// no name before it.
    fn inside(self, r: Range<usize>) -> impl Iterator<Item = usize> + 'a {
        let places: &'a [usize] = self.places;
        let offset = self.offset;
        let from = places.partition_point(|p| *p <= offset + r.start);
        let to = places.partition_point(|p| *p < offset + r.end).max(from);
        places[from..to].iter().map(move |p| p - offset)
    }

    /// Whether one stands at `i` of the line.
    fn at(self, i: usize) -> bool {
        self.places.binary_search(&(self.offset + i)).is_ok()
    }
}

/// How long the `%` is that `before` ends with, as it stands or encoded
/// again as `%25` once or a few times, as an address encoded twice or more
/// writes it.
fn percent(before: &str) -> Option<usize> {
    let mut rest = before;
    for _ in 0..=PERCENT_DEPTH {
        if rest.ends_with('%') {
            return Some(before.len() - rest.len() + 1);
        }
        rest = rest.strip_suffix("25")?;
    }
    None
}

/// How long the backslash is that `before` ends with: as it stands, or as
/// an address writes it, `%5C` encoded again or not ([`percent`]).
fn backslash(before: &str) -> Option<usize> {
    if before.ends_with('\\') {
        return Some(1);
    }
    let rest = before
        .strip_suffix("5C")
        .or_else(|| before.strip_suffix("5c"))?;
    percent(rest).map(|n| n + 2)
}

/// Whether `pair` is two hex digits of quoted-printable, in either case.
/// Two small letters are not: after `=` they start a word as often as not
/// (`office=desk`), and quoted-printable writes capitals; every character
/// below 0x80 holds a digit in its pair.
fn quoted_printable(pair: &[u8]) -> bool {
    pair.len() == 2
        && pair.iter().all(u8::is_ascii_hexdigit)
        && !pair.iter().all(u8::is_ascii_lowercase)
}

/// Each reading of the last character `before` ends with: the character,
/// and how many bytes it takes there. As it stands, and as a program
/// writes it:
///
/// - a backslash ([`backslash`]) and a letter of [`LETTERS`] that stands
///   for one, one to three octal digits, `x` and two hex digits, `u` and
///   four, `U` and eight, `x` or `u` and one to six between braces, `c`
///   and a character, as `\c[` writes ESC, or `N` and a name between
///   braces ([`named`]);
/// - `^` and a character, as `cat -v` and `less` write a control character;
/// - `%`, encoded again or not ([`percent`]), and two hex digits, or `u` and
///   four;
/// - `=` and two hex digits ([`quoted_printable`]);
/// - `&#x` and hex digits or `&#` and decimal ones, and `;`, as HTML writes
///   them, with up to [`LOOK`] digits, zeros before the value counted.
///
/// Hex digits count in either case. Every rule that asks which character a
/// text ends with asks it here, so ESC, `[` and the marks of a sequence are
/// known in any of these forms and in any mix of them ([`cuts_written`]),
/// within the bounds that keep the reading linear: [`PERCENT_DEPTH`],
/// [`LOOK`] and [`WRITTEN`]. Marks as they stand are read without a bound
/// ([`after_sequence`]).
fn written_last(before: &str) -> Readings {
    let b = before.as_bytes();
    let n = b.len();
    // The byte `k` from the end, the last being 1.
    let at = |k: usize| n.checked_sub(k).map(|i| b[i]);
    // The value of the digits from `from` to `to`, all of them of `radix`.
    let digits = |from: usize, to: usize, radix: u32| {
        let d = before.get(from..to).filter(|d| !d.is_empty())?;
        if !d.bytes().all(|x| char::from(x).is_digit(radix)) {
            return None;
        }
        u32::from_str_radix(d, radix).ok()
    };
    let mut out = Readings::default();
    let Some(last) = before.chars().next_back() else {
        return out;
    };
    out.push((u32::from(last), last.len_utf8()));
    // Every other form ends in a letter, a digit, `}` or `;`, or has `c` or
    // `^` before its last character.
    if !(b[n - 1].is_ascii_alphanumeric() || matches!(b[n - 1], b'}' | b';'))
        && !matches!(at(2), Some(b'c' | b'^'))
    {
        return out;
    }
    // What may follow a backslash, as its value and length, kept with the
    // backslash before it.
    let mut body = |v: u32, len: usize| {
        if let Some(k) = backslash(&before[..n - len]) {
            out.push((v, len + k));
        }
    };
    if let Some(v) = at(1).and_then(letter_value) {
        body(v, 1);
    }
    for k in 1..=3.min(n) {
        if let Some(v) = digits(n - k, n, 8) {
            body(v, k);
        }
    }
    for (lead, len) in [(b'x', 2), (b'u', 4), (b'U', 8)] {
        if at(len + 1) == Some(lead)
            && let Some(v) = digits(n - len, n, 16)
        {
            body(v, len + 1);
        }
    }
    if at(1) == Some(b'}') {
        for len in 1..=6 {
            if at(len + 2) == Some(b'{')
                && matches!(at(len + 3), Some(b'x' | b'u'))
                && let Some(v) = digits(n - 1 - len, n - 1, 16)
            {
                body(v, len + 3);
            }
        }
    }
    if at(1) == Some(b'}') {
        named(before, &mut body);
    }
    if at(2) == Some(b'c')
        && let Some(c) = at(1).filter(u8::is_ascii)
    {
        body(u32::from(c & 0x1f), 2);
    }
    if at(2) == Some(b'^')
        && let Some(c) = at(1).filter(|c| (b'@'..=b'_').contains(c) || *c == b'?')
    {
        out.push((u32::from(c ^ 0x40), 2));
    }
    if let Some(v) = n.checked_sub(2).and_then(|f| digits(f, n, 16)) {
        if let Some(k) = percent(&before[..n - 2]) {
            out.push((v, k + 2));
        }
        if at(3) == Some(b'=') && quoted_printable(&b[n - 2..]) {
            out.push((v, 3));
        }
    }
    if matches!(at(5), Some(b'u' | b'U'))
        && let Some(v) = digits(n - 4, n, 16)
        && let Some(k) = percent(&before[..n - 5])
    {
        out.push((v, k + 5));
    }
    if at(1) == Some(b';') {
        // The digits, with as many zeros before them as [`LOOK`] holds.
        let len = bytes_of(b[..n - 1].iter().rev().copied(), |d| d.is_ascii_hexdigit());
        let value = |radix: u32| {
            let d = &before[n - 1 - len..n - 1];
            let d = d.trim_start_matches('0');
            if d.is_empty() {
                return digits(n - 1 - len, n - 1, radix);
            }
            (d.len() <= 7).then(|| digits(n - 1 - d.len(), n - 1, radix))?
        };
        if (1..=LOOK).contains(&len) {
            if at(len + 2) == Some(b'#')
                && at(len + 3) == Some(b'&')
                && let Some(v) = value(10)
            {
                out.push((v, len + 3));
            }
            if matches!(at(len + 2), Some(b'x' | b'X'))
                && at(len + 3) == Some(b'#')
                && at(len + 4) == Some(b'&')
                && let Some(v) = value(16)
            {
                out.push((v, len + 4));
            }
        }
    }
    out
}

/// The names that a backslash, `N` and braces give a character by, as
/// Python and Perl write it (`\N{ESC}`), in any case, with the values of
/// those the rules ask for: ESC, `[` and [`CSI`]. `U+` and hex digits name
/// any.
const CHARACTER_NAMES: &[(&str, u32)] = &[
    ("ESC", ESC),
    ("ESCAPE", ESC),
    ("LEFT SQUARE BRACKET", OPEN),
    ("CSI", CSI),
    ("CONTROL SEQUENCE INTRODUCER", CSI),
];

/// The character `before` ends with as `N` and its name between braces
/// ([`CHARACTER_NAMES`]) write it, handed to `body` as its value and its
/// length without the backslash.
fn named(before: &str, body: &mut impl FnMut(u32, usize)) {
    let Some(inner) = before.strip_suffix('}') else {
        return;
    };
    let Some(open) = inner
        .bytes()
        .rev()
        .take(LOOK)
        .position(|c| c == b'{')
        .map(|k| inner.len() - 1 - k)
    else {
        return;
    };
    if !inner[..open].ends_with('N') {
        return;
    }
    let name = &inner[open + 1..];
    let len = name.len() + 3;
    if let Some(hex) = name.strip_prefix("U+").or_else(|| name.strip_prefix("u+"))
        && (1..=6).contains(&hex.len())
        && hex.bytes().all(|d| d.is_ascii_hexdigit())
        && let Ok(v) = u32::from_str_radix(hex, 16)
    {
        body(v, len);
    }
    for (known, v) in CHARACTER_NAMES {
        if name.eq_ignore_ascii_case(known) {
            body(*v, len);
        }
    }
}

/// The readings [`written_last`] gives, kept without the heap, for it is
/// asked at almost every place of a line. Its forms give 33 at the most.
struct Readings {
    all: [(u32, usize); 40],
    len: usize,
}

impl Default for Readings {
    fn default() -> Self {
        Self {
            all: [(0, 0); 40],
            len: 0,
        }
    }
}

impl Readings {
    fn push(&mut self, reading: (u32, usize)) {
        self.all[self.len] = reading;
        self.len += 1;
    }

    fn iter(&self) -> impl Iterator<Item = (u32, usize)> + '_ {
        self.all[..self.len].iter().copied()
    }
}

/// Whether `before` ends with the character `c`, in any written form
/// ([`written_last`]).
fn ends_with_written(before: &str, c: u32) -> bool {
    written_last(before).iter().any(|(v, _)| v == c)
}

/// Each place `before` may be cut at so that what follows the cut is
/// characters of the kind `part` alone, each as it stands or written
/// ([`written_last`]), in any mix: its end first, then further back. A
/// written character may itself end in one of the kind as it stands, as
/// `\133` and `&#91;` end in `3` and `;`, so both readings are followed
/// and none is eaten before it is read. Read up to `reach` bytes back, at
/// most twice [`LOOK`], and through [`WRITTEN`] characters written otherwise
/// than as they stand.
fn cuts_written(before: &str, part: fn(u32) -> bool, reach: usize) -> impl Iterator<Item = &str> {
    let reach = reach.min(2 * LOOK);
    // The fewest written characters a cut so many bytes back is reached
    // through; a written one may end up to [`LOOK`] past `reach`, as a trim
    // could.
    let mut written = [u8::MAX; 3 * LOOK + 1];
    written[0] = 0;
    let b = before.as_bytes();
    for back in 0..reach {
        let w = written[back];
        if w == u8::MAX || back > b.len() {
            continue;
        }
        let at = b.len() - back;
        // The kinds asked are ASCII: those as they stand are bytes.
        if at > 0 && part(u32::from(b[at - 1])) {
            written[back + 1] = written[back + 1].min(w);
        }
        if usize::from(w) < WRITTEN {
            for (_, len) in written_last(&before[..at])
                .iter()
                .filter(|(v, len)| *len > 1 && part(*v))
            {
                if let Some(slot) = written[..=reach + LOOK].get_mut(back + len) {
                    *slot = (*slot).min(w + 1);
                }
            }
        }
    }
    (0..written.len())
        .filter(move |back| written[*back] != u8::MAX && *back <= before.len())
        .map(move |back| &before[..before.len() - back])
}

/// How long each escape is that ends at the start of `line[at..end]`, part
/// of a word, with what stands before `at`, and whether a model key does
/// not count after it. An escape ends in a letter or a digit, which would else
/// count as the first of the word after it:
///
/// - a backslash, written or encoded ([`backslash`]), and one of
///   [`LETTERS`], one to three octal digits, `u` and four hex digits, `U`
///   and eight, or `x` and two;
/// - `%`, encoded again or not ([`percent`]), and two hex digits, or `u` and
///   four; the `25`s that encode it again may stand after the `%` too, up to
///   [`PERCENT_DEPTH`] in all, and are then one escape with the digits;
/// - `=` and two hex digits ([`quoted_printable`]);
/// - the end of a terminal's control sequence ([`after_sequence`]), or of a
///   sequence ESC opens without one ([`after_final`]);
/// - underscores, up to [`LOOK`]: a token's prefix behind `_` starts a word.
///
/// An escape that ends in any other character, as `\"` and `\u{7f}` do, ends
/// no word's first letters, so what follows it starts a word as it is.
fn escapes_at(line: &str, at: usize, end: usize, runs: &Runs) -> Vec<(usize, bool)> {
    let before = &line[..at];
    let word = &line[at..end];
    let text = word.as_bytes();
    let hex = |from: usize, to: usize| {
        text.get(from..to)
            .is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit))
    };
    let mut out = Vec::new();
    let underscores = bytes_of(text.iter().copied(), |b| b == b'_');
    if (1..=LOOK).contains(&underscores) {
        out.push((underscores, false));
    }
    if backslash(before).is_some() {
        let octal = text
            .iter()
            .take(3)
            .take_while(|b| (b'0'..=b'7').contains(*b))
            .count();
        out.extend((1..=octal).map(|n| (n, false)));
        let len = match text.first() {
            Some(b) if LETTERS.contains(b) => 1,
            Some(b'u') if hex(1, 5) => 5,
            Some(b'U') if hex(1, 9) => 9,
            Some(b'x') if hex(1, 3) => 3,
            _ => 0,
        };
        if len > 0 {
            out.push((len, false));
        }
    }
    if let Some(k) = percent(before) {
        // How often the `%` is encoded again after it, within the depth
        // that is left after those before it.
        let again = (0..PERCENT_DEPTH - (k - 1) / 2)
            .take_while(|j| text.get(2 * j..2 * j + 2) == Some(b"25".as_slice()))
            .count();
        for a in [0, again].into_iter().take(1 + usize::from(again > 0)) {
            if hex(2 * a, 2 * a + 2) {
                out.push((2 * a + 2, false));
            }
            if matches!(text.get(2 * a), Some(b'u' | b'U')) && hex(2 * a + 1, 2 * a + 5) {
                out.push((2 * a + 5, false));
            }
        }
    }
    if before.ends_with('=') && text.get(..2).is_some_and(quoted_printable) {
        out.push((2, false));
    }
    out.extend(after_sequence(line, at, end, runs));
    out.extend(after_final(before, text));
    out
}

/// The end of a terminal's control sequence that the word `line[at..end]`
/// begins with: any of the characters from space to `?`, which are its
/// numbers and marks, and a letter, after an opening: ESC and `[`, or the
/// one character [`CSI`], each as it stands or written ([`written_last`]).
/// Digits, `-` and `.` are such marks and a word's characters too, so the
/// word may begin with several. A `[` whose ESC is gone opens one too, but
/// a model key does not count after it: `sk-` ends words a person writes
/// (`[32mrisk-free`), where the other shapes' prefixes start none.
///
/// Marks as they stand are read however many there are, before the word
/// and in it, each run once for the line ([`Runs`]). Before the run that
/// stands right before the word, the marks are read up to [`LOOK`] bytes and
/// through [`WRITTEN`] written ones ([`cuts_written`]).
fn after_sequence(line: &str, at: usize, end: usize, runs: &Runs) -> Option<(usize, bool)> {
    let marks = runs.end(line, at).min(end) - at;
    if !line[at + marks..end].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let start = runs.start(line, at);
    let found = if at - start <= LOOK {
        opening(line, start, at)
    } else {
        runs.opened(line, at)
    };
    found.map(|bare| (marks + 1, bare))
}

/// The opening of a sequence ([`opens`]) that a cut of `line[..at]` ends
/// with, where `line[start..at]` is marks as they stand, [`LOOK`] or fewer:
/// the cuts are read back through the run and up to [`LOOK`] bytes before
/// it, a whole opening first.
fn opening(line: &str, start: usize, at: usize) -> Option<bool> {
    cuts_written(&line[..at], mark, at - start + LOOK)
        .filter_map(opens)
        .min()
}

/// Whether `before` ends with the opening of a control sequence: `None`
/// when not, `false` when it is ESC and `[` or the one character [`CSI`],
/// and `true` when it is a `[` whose ESC is gone. Each as it stands or
/// written ([`written_last`]).
fn opens(before: &str) -> Option<bool> {
    if ends_with_written(before, CSI) {
        return Some(false);
    }
    written_last(before)
        .iter()
        .filter(|(v, _)| *v == OPEN)
        .map(|(_, len)| !ends_with_written(&before[..before.len() - len], ESC))
        .min()
}

/// A run of a sequence's marks longer than [`LOOK`]; the opening that its
/// first [`LOOK`] marks and what stands before them end with
/// ([`opening`]), the same for each place further in; and the first places
/// further in, counted from the line's start, where an opening written in
/// marks alone ends ([`opens`]): one whole, and one whose ESC is gone.
#[derive(Clone)]
struct Run {
    span: Range<usize>,
    near: Option<bool>,
    whole: Option<usize>,
    bare: Option<usize>,
}

/// The runs of a sequence's marks longer than [`LOOK`] in one line, each
/// read once when a place first asks about it and kept for the next, in
/// order; a shorter run is read where it is asked about. So a line of long
/// runs, or one run the whole line long with a word's start or a join at
/// each place, costs its length.
#[derive(Default)]
struct Runs {
    /// Keyed by the end of each run: a run is found, and a new one kept,
    /// at the cost of the logarithm of how many are kept.
    long: std::cell::RefCell<std::collections::BTreeMap<usize, Run>>,
}

impl Runs {
    /// Where the run of marks that ends at `at` of `line` starts.
    fn start(&self, line: &str, at: usize) -> usize {
        let back = bytes_of(line.as_bytes()[..at].iter().rev().copied(), is_mark);
        if back <= LOOK {
            at - back
        } else {
            self.run(line, at - 1).span.start
        }
    }

    /// Where the run of marks that starts at `at` of `line` ends.
    fn end(&self, line: &str, at: usize) -> usize {
        let ahead = bytes_of(line.as_bytes()[at..].iter().copied(), is_mark);
        if ahead <= LOOK {
            at + ahead
        } else {
            self.run(line, at).span.end
        }
    }

    /// The opening that a cut of `line[..at]` ends with, where more than
    /// [`LOOK`] marks of a long run stand right before `at`, as [`opens`]
    /// says it: one whole first.
    fn opened(&self, line: &str, at: usize) -> Option<bool> {
        let run = self.run(line, at - 1);
        let by = |end: Option<usize>| end.is_some_and(|e| e <= at);
        let inside = if by(run.whole) {
            Some(false)
        } else {
            by(run.bare).then_some(true)
        };
        run.near.into_iter().chain(inside).min()
    }

    /// The long run of marks that holds the byte `i` of `line`.
    fn run(&self, line: &str, i: usize) -> Run {
        let mut long = self.long.borrow_mut();
        if let Some((_, run)) = long
            .range(i + 1..)
            .next()
            .filter(|(_, r)| r.span.contains(&i))
        {
            return run.clone();
        }
        let b = line.as_bytes();
        let start = i - b[..i].iter().rev().take_while(|c| is_mark(**c)).count();
        let end = i + b[i..].iter().take_while(|c| is_mark(**c)).count();
        let near = start + LOOK;
        let mut run = Run {
            span: start..end,
            near: opening(line, start, near),
            whole: None,
            bare: None,
        };
        for cut in near..=end {
            match opens(&line[..cut]) {
                Some(false) if run.whole.is_none() => run.whole = Some(cut),
                Some(true) if run.bare.is_none() => run.bare = Some(cut),
                _ => {}
            }
        }
        long.insert(run.span.end, run.clone());
        run
    }
}

/// Whether the byte `b` is one of a sequence's marks ([`mark`]).
fn is_mark(b: u8) -> bool {
    mark(u32::from(b))
}

/// The last character of a sequence that ESC opens without `[`: ESC, any
/// of the characters from space to `/`, and the one that ends it, as `ESC (
/// B` and `ESC M` have it, each but the last as it stands or written
/// ([`written_last`]).
fn after_final(before: &str, text: &[u8]) -> Option<(usize, bool)> {
    if !(0x30..=0x7e).contains(text.first()?) {
        return None;
    }
    cuts_written(before, intermediate, LOOK)
        .any(|opened| ends_with_written(opened, ESC))
        .then_some((1, false))
}

/// The places in the word `word` of `line` where a secret may start: its
/// start and each join inside it, and behind each escape that begins at one
/// of those, one after another ([`escapes_at`]), in order. The second of
/// each says a model key does not count there.
fn behind(line: &str, word: Range<usize>, joins: Joins) -> Vec<(usize, bool)> {
    let own = Runs::default();
    let runs = joins.runs.unwrap_or(&own);
    let mut out: Vec<(usize, bool)> = Vec::new();
    let seeds = std::iter::once(word.start).chain(
        joins
            .inside(word.clone())
            .filter(|p| line.is_char_boundary(*p)),
    );
    for seed in seeds {
        let first = out.len();
        out.push((seed, false));
        let mut next = first;
        while next < out.len() && out.len() - first < PLACES {
            let (at, no_key) = out[next];
            next += 1;
            for (len, only) in escapes_at(line, at, word.end, runs) {
                out.push((at + len, no_key || only));
            }
        }
    }
    // Where a place is reached twice, the reading open to every shape wins.
    out.sort_unstable();
    out.dedup_by_key(|(at, _)| *at);
    out
}

/// Whether a word starts at `i` of `line`, for a name, a flag or `Bearer`:
/// no word's character stands before it, a join stands there, or an escape
/// ends there that a short word before it begins with ([`behind`]).
fn starts_word(line: &str, i: usize, joins: Joins) -> bool {
    let back = bytes_of(line.as_bytes()[..i].iter().rev().copied(), |b| {
        is_word(char::from(b))
    });
    if back == 0 || joins.at(i) {
        return true;
    }
    back <= LOOK
        && behind(line, i - back..i, joins)
            .iter()
            .any(|(at, _)| *at == i)
}

/// What follows the name of an ssh key type of OpenSSH's own, such as
/// `sk-ecdsa-sha2-nistp256@openssh.com`. A word that starts `sk-` there is
/// a public key's kind, not a model key. Only `sk-` gives way: no other
/// token's prefix starts an ssh key type.
const SSH_KEY_TYPE: &str = "@openssh.com";
const SSH_SECURITY_KEY: &str = "sk-";

/// How many characters of the kind `part` `rest` starts with, in bytes.
fn run(rest: &str, part: fn(char) -> bool) -> usize {
    rest.find(|c| !part(c)).unwrap_or(rest.len())
}

/// How far the run of name characters `rest` starts with reaches, without
/// the dots at its end.
fn whole(rest: &str) -> usize {
    rest[..run(rest, is_name)].trim_end_matches('.').len()
}

/// How far a run of characters of one kind reaches from a place, kept for
/// the next place asked inside the same run. Places asked in order then read
/// each character once, so a line of repeated prefixes costs its length.
struct Reach {
    part: fn(char) -> bool,
    run: Range<usize>,
    trimmed: usize,
}

impl Reach {
    fn new(part: fn(char) -> bool) -> Self {
        Self {
            part,
            run: 0..0,
            trimmed: 0,
        }
    }

    /// How far the run reaches from `from` of `text`, and how far without
    /// the dots at its end.
    fn from(&mut self, text: &str, from: usize) -> (usize, usize) {
        if !self.run.contains(&from) {
            let end = from + run(&text[from..], self.part);
            self.run = from..end;
            self.trimmed = from + text[from..end].trim_end_matches('.').len();
        }
        (self.run.end - from, self.trimmed.saturating_sub(from))
    }
}

/// The first place at or after one asked where a character of a kind
/// stands, or the end, kept for the next ask. Asked in order, each
/// character is read once, however much the stretches asked about overlap.
struct Next {
    kind: fn(char) -> bool,
    from: usize,
    at: usize,
}

impl Next {
    fn new(kind: fn(char) -> bool) -> Self {
        Self {
            kind,
            from: usize::MAX,
            at: 0,
        }
    }

    /// The first place at or after `from` of `text` where one stands.
    fn after(&mut self, text: &str, from: usize) -> usize {
        if !(self.from <= from && from <= self.at) {
            self.at = text[from..]
                .find(self.kind)
                .map_or(text.len(), |j| from + j);
            self.from = from;
        }
        self.at
    }
}

/// How much of `rest`, the text after a token's `prefix`, is the token's:
/// the `word` there, when it is `min` long or more. An App's token runs on
/// over dots to the last character that is none ([`whole`], asked only
/// for it), so a JWT in it goes whole, also one cut off in any of its parts,
/// and the full stop after it stays. It counts too when its first word is
/// short and all of it is as long as the host's pattern asks. In the older
/// form, which holds no dot, it ends at its word: `.txt` after it is text. A
/// word that holds `eyJ`, how a JWT starts, is not read as that form,
/// whatever its length.
fn token_len(
    prefix: &str,
    rest: &str,
    word: usize,
    whole: impl FnOnce() -> usize,
    min: usize,
) -> Option<usize> {
    let older = word == APP_TOKEN_LEN
        && rest[..word].bytes().all(|b| b.is_ascii_alphanumeric())
        && !rest[..word].contains("eyJ");
    if prefix != APP_TOKEN || older {
        return (word >= min).then_some(word);
    }
    let whole = whole();
    (word >= min || whole >= APP_TOKEN_LEN).then_some(whole)
}

/// Words in a known token shape, whole, an App's token with the dots in it.
/// A word starts behind an escape and at a join too ([`behind`]).
fn tokens(line: &str, joins: Joins) -> Vec<(Shape, Range<usize>)> {
    let mut out = Vec::new();
    // Where the tokens found so far end. A token read from a place before
    // that is inside one found and would end no later, so it is not read:
    // a line of repeated prefixes is read once.
    let mut covered = 0;
    for word in words(line, is_word) {
        for (start, no_key) in behind(line, word.clone(), joins) {
            if start < covered
                || (line[start..].starts_with(SSH_SECURITY_KEY)
                    && line[word.end..].starts_with(SSH_KEY_TYPE))
            {
                continue;
            }
            let rows = prefixes().filter(|(_, _, shape)| !no_key || *shape != Shape::ModelKey);
            if let Some((shape, len)) = token_at(&line[start..], rows) {
                out.push((shape, start..start + len));
                covered = covered.max(start + len);
            }
        }
    }
    out
}

/// Keys to a factory's read port, wherever they stand, also glued to a word before
/// them: no word holds the prefix and an id. Each goes to the end of its word, as the
/// factory's own mask has it, so one that is cut short goes too.
fn read_keys(line: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (start, _) in line.match_indices(READ_KEY) {
        // Inside one found, whose end is this one's too.
        if out.last().is_some_and(|last| start < last.end) {
            continue;
        }
        let rest = &line[start + READ_KEY.len()..];
        let is_id = |id: &str| id.bytes().all(|b| b.is_ascii_hexdigit());
        let secret = rest
            .get(..READ_KEY_ID)
            .filter(|id| is_id(id))
            .and_then(|_| rest[READ_KEY_ID..].strip_prefix('_'))
            .map_or(0, |secret| run(secret, is_word));
        if secret > 0 {
            out.push(start..start + READ_KEY.len() + READ_KEY_ID + 1 + secret);
        }
    }
    out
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
        let rest = text.strip_prefix(prefix)?;
        let len = token_len(prefix, rest, run(rest, is_word), || whole(rest), min)?;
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
/// for `eyJ` carries a capital of its own. A token starts behind an escape
/// and at a join too ([`behind`]).
fn jwts(line: &str, joins: Joins) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for word in words(line, |c| is_word(c) || c == '.') {
        let end = word.start + line[word.clone()].trim_end_matches('.').len();
        let mut parts = None;
        for (start, _) in behind(line, word.clone(), joins) {
            // A join may stand among the dots the run ends with, past its end.
            if start >= end || !line[start..end].starts_with("eyJ") {
                continue;
            }
            let parts = parts.get_or_insert_with(|| Parts::of(line, word.start..end));
            // Any later start is inside this token and ends where it does.
            if parts.jwt_from(start) {
                out.push(start..end);
                break;
            }
        }
    }
    out
}

/// The dots of a dotted run, and what [`jwts`] asks of the parts after each,
/// read once, so that each place in the run is asked in a few steps.
struct Parts {
    dots: Vec<usize>,
    /// The last dot with an empty part after it.
    empty: Option<usize>,
    /// The last place of a digit or a capital.
    witness: Option<usize>,
}

impl Parts {
    /// The parts of `run` of `line`, which ends in no dot.
    fn of(line: &str, run: Range<usize>) -> Self {
        let bytes = line.as_bytes();
        let dots: Vec<usize> = run.clone().filter(|i| bytes[*i] == b'.').collect();
        let empty = dots.windows(2).rposition(|w| w[1] == w[0] + 1);
        let witness = run
            .rev()
            .find(|i| bytes[*i].is_ascii_digit() || bytes[*i].is_ascii_uppercase());
        Self {
            dots,
            empty,
            witness,
        }
    }

    /// Whether the run from `start`, which begins `eyJ`, is a JWT: a head of
    /// [`JWT_HEAD_MIN`] or more, two dots or more after it, no part empty,
    /// and a digit or a capital in a part after the head.
    fn jwt_from(&self, start: usize) -> bool {
        let k = self.dots.partition_point(|d| *d < start);
        let Some(head_end) = self.dots.get(k) else {
            return false;
        };
        self.dots.len() - k >= 2
            && head_end - start >= JWT_HEAD_MIN
            && self.empty.is_none_or(|e| e < k)
            && self.witness.is_some_and(|w| w > *head_end)
    }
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
