//! Known secrets, taken out of what the chat writes down.
//!
//! This is the second layer. The first is that pi is not given a secret it
//! does not need. It does reach some by design: its adapter reads the MCP
//! key, gh reads the App's token and ssh the gate's key. A command that
//! prints one puts it in pi's output, and from there nothing should keep it.
//!
//! Matching finds a value only as it stands. A secret encoded or cut in two
//! is not found, so this narrows a leak and does not rule one out.
//!
//! [`mask_secrets`] hides what looks like a secret where no list of known
//! ones reaches: a factory's console and a debug output. Like any matching
//! it narrows a leak rather than rules one out.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, PoisonError, RwLock};

/// What stands where a secret was.
pub const REMOVED: &str = "[secret removed]";
/// What stands where a value that looks secret was.
pub const HIDDEN: &str = "[hidden]";

/// A line of a multi-line secret shorter than this is not matched alone: it
/// may be a line of anything.
const LINE_MIN: usize = 16;

/// How many of a rotating secret's values are kept. A token ends within the
/// hour and is renewed sooner, so the last few are all that still work.
/// pi's token and the settings pull's both rotate here.
const ROTATED: usize = 8;

#[derive(Default)]
struct Known {
    fixed: Vec<String>,
    rotated: VecDeque<Vec<String>>,
}

/// The secrets a session knows. Clones share them, so a token renewed in one
/// place is taken out everywhere. It holds secrets, so it has no `Debug`.
#[derive(Clone, Default)]
pub struct Scrub(Arc<RwLock<Known>>);

/// What to look for: each value as it stands and as JSON writes it, since
/// pi's records are JSON. A secret of several lines is looked for line by
/// line, which finds it whole, escaped or cut at a line.
fn needles(secret: &str) -> Vec<String> {
    let lines: Vec<&str> = secret
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let single = lines.len() == 1;
    let mut out = Vec::new();
    for l in lines {
        if !single && l.len() < LINE_MIN {
            continue;
        }
        out.push(l.to_owned());
        if let Some(escaped) = serde_json::to_string(l)
            .ok()
            .and_then(|q| q.get(1..q.len() - 1).map(str::to_owned))
            && escaped != l
        {
            out.push(escaped);
        }
    }
    out
}

impl Scrub {
    /// Adds a secret that does not change.
    pub fn add(&self, secret: &str) {
        let mut known = self.0.write().unwrap_or_else(PoisonError::into_inner);
        known.fixed.extend(needles(secret));
    }

    /// Adds the new value of a secret that is renewed, and forgets the
    /// oldest once it has had its time.
    pub fn rotate(&self, secret: &str) {
        let mut known = self.0.write().unwrap_or_else(PoisonError::into_inner);
        known.rotated.push_back(needles(secret));
        while known.rotated.len() > ROTATED {
            known.rotated.pop_front();
        }
    }

    /// `text` with every known secret taken out.
    pub fn clean(&self, text: &str) -> String {
        let known = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let mut needles: Vec<&String> = known
            .fixed
            .iter()
            .chain(known.rotated.iter().flatten())
            .collect();
        // The longest first: one value can stand inside another.
        needles.sort_by_key(|n| std::cmp::Reverse(n.len()));
        let mut out = text.to_owned();
        for n in needles {
            if out.contains(n.as_str()) {
                out = out.replace(n.as_str(), REMOVED);
            }
        }
        out
    }
}

/// The prefixes of known token shapes, and how long the rest must be to
/// count as one.
const SHAPES: &[(&str, usize)] = &[
    ("github_pat_", 16),
    ("ghp_", 16),
    ("gho_", 16),
    ("ghu_", 16),
    ("ghs_", 16),
    ("ghr_", 16),
    ("glpat-", 16),
    ("xoxb-", 10),
    ("xoxp-", 10),
    ("sk-", 16),
    ("AKIA", 16),
];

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

/// `text` with each value that looks secret replaced by [`HIDDEN`], line by
/// line: the value of a name that names a secret (`TOKEN=...`, `"password":
/// "..."`, `--token ...`), an `Authorization` header's whole value, what
/// follows `Bearer`, a password in an address, and known token shapes.
pub fn mask_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&mask_line(line));
    }
    out
}

fn mask_line(line: &str) -> String {
    let mut hide = Vec::new();
    hide.extend(assignments(line));
    hide.extend(flags(line));
    hide.extend(bearers(line));
    hide.extend(userinfo(line));
    hide.extend(shapes(line));
    if hide.is_empty() {
        return line.to_owned();
    }
    hide.sort_by_key(|r| (r.start, r.end));
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    for r in hide {
        if r.end <= at {
            continue;
        }
        let start = r.start.max(at);
        out.push_str(&line[at..start]);
        if start == r.start || !out.ends_with(HIDDEN) {
            out.push_str(HIDDEN);
        }
        at = r.end;
    }
    out.push_str(&line[at..]);
    out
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
fn assignments(line: &str) -> Vec<Range<usize>> {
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
                hide.push(s..end);
            }
        } else if names_secret(name)
            && let Some(r) = value_at(line, i + 1)
        {
            hide.push(r);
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

/// The shortest word after `Bearer` taken for a token, so prose such as
/// "the bearer of" stays.
const BEARER_MIN: usize = 8;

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

/// Words in a known token shape, whole.
fn shapes(line: &str) -> Vec<Range<usize>> {
    let mut hide = Vec::new();
    let mut at = 0;
    while at < line.len() {
        let Some(c) = line[at..].chars().next() else {
            break;
        };
        if !is_word(c) {
            at += c.len_utf8();
            continue;
        }
        let end = line[at..]
            .find(|c: char| !is_word(c))
            .map_or(line.len(), |j| at + j);
        let word = &line[at..end];
        if SHAPES
            .iter()
            .any(|(p, min)| word.strip_prefix(p).is_some_and(|r| r.len() >= *min))
        {
            hide.push(at..end);
        }
        at = end;
    }
    hide
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_secrets_are_hidden() {
        for (line, shown) in [
            ("GITHUB_TOKEN=abc123", "GITHUB_TOKEN=[hidden]"),
            ("export API_KEY='a b c'", "export API_KEY='[hidden]'"),
            (
                r#"{"password": "hunter2", "user": "j"}"#,
                r#"{"password": "[hidden]", "user": "j"}"#,
            ),
            ("client_secret: s3cr3t", "client_secret: [hidden]"),
            ("apiKey=xyz&page=2", "apiKey=[hidden]&page=2"),
            ("key=value", "key=[hidden]"),
            ("--token abc --verbose", "--token [hidden] --verbose"),
            ("--password=abc", "--password=[hidden]"),
            (r#"{\"token\":\"t0k\"}"#, r#"{\"token\":\"[hidden]\"}"#),
        ] {
            assert_eq!(mask_secrets(line), shown, "{line}");
        }
    }

    #[test]
    fn names_that_are_not_secrets_stay() {
        for line in [
            "max_tokens: 4096",
            "input_tokens=9000",
            "token_count: 12",
            "monkey: banana",
            "keyboard=us",
            "see https://example.org/a:b",
            "crate::key::Thing",
            "--token-file /run/f",
            "test result: ok. 12 passed",
            "a basic test",
        ] {
            assert_eq!(mask_secrets(line), line, "{line}");
        }
    }

    #[test]
    fn headers_and_bearers_are_hidden() {
        assert_eq!(
            mask_secrets("Authorization: Bearer abc.def"),
            "Authorization: [hidden]"
        );
        assert_eq!(
            mask_secrets(r#"curl -H "authorization: token xyz" url"#),
            r#"curl -H "authorization: [hidden]" url"#
        );
        assert_eq!(
            mask_secrets("sent Bearer abc.def.ghi ok"),
            "sent Bearer [hidden] ok"
        );
        assert_eq!(mask_secrets("the bearer of news"), "the bearer of news");
        assert_eq!(
            mask_secrets("git clone https://x-access-token:abc@github.com/a/b"),
            "git clone https://x-access-token:[hidden]@github.com/a/b"
        );
    }

    #[test]
    fn known_token_shapes_are_hidden() {
        let ghp = format!("ghp_{}", "a".repeat(36));
        let pat = format!("github_pat_{}", "B1_".repeat(20));
        let sk = format!("sk-{}", "x".repeat(40));
        assert_eq!(
            mask_secrets(&format!("pushed with {ghp}")),
            "pushed with [hidden]"
        );
        assert_eq!(mask_secrets(&format!("({pat})")), "([hidden])");
        assert_eq!(
            mask_secrets(&format!("model key {sk}.")),
            "model key [hidden]."
        );
        assert_eq!(
            mask_secrets("risk-free sk-short task-runner"),
            "risk-free sk-short task-runner"
        );
    }
}
