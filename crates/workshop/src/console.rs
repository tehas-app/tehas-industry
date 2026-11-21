//! A ticket's session console as Obeya shows it: the run the factory is on
//! for the ticket, or its last one, and a chunk of that run's console,
//! cleaned for a page. The console is read through the factory's MCP server
//! (`factory_sessions`, `factory_session`, `factory_log`), the same reads
//! the engineer makes of a cycle.
//!
//! Everything here but the reads is pure: which run, where a chunk is cut,
//! and what is taken out of it. The factory masks what it knows to be
//! secret; [`mask_secrets`] is a second layer for what looks like one, and
//! like any matching it narrows a leak rather than rules one out.

use std::ops::Range;

use serde_json::{Value, json};

use crate::ticket_chat::Fut;

/// The log read: the console as written during the run.
pub const LOG: &str = "console";
/// The most a chunk holds, in bytes, read and shown.
pub const CHUNK: usize = 64 * 1024;
/// What stands where a value that looks secret was.
pub const HIDDEN: &str = "[hidden]";
/// How many of a ticket's runs are asked for, newest first. The one being
/// worked on is the newest, so a few are plenty.
pub const RUNS: u64 = 10;

/// A factory's runs and their logs, as its MCP server gives them. A trait,
/// so tests can stand in.
pub trait Consoles: Send + Sync {
    /// `factory_sessions` of issue `n`, newest first.
    fn sessions(&self, n: u64) -> Fut<'_, Value>;
    /// `factory_session` of run `id`.
    fn session<'a>(&'a self, id: &'a str) -> Fut<'a, Value>;
    /// `factory_log` of run `id`: `bytes` of `file` from `offset`.
    fn log<'a>(&'a self, id: &'a str, file: &'a str, offset: u64, bytes: usize) -> Fut<'a, Value>;
    /// `factory_status`, whole. A reader that gives none says so.
    fn status(&self) -> Fut<'_, Value> {
        Box::pin(async { Err("factory_status is not read here".to_owned()) })
    }
}

impl Consoles for mcp::Client {
    fn sessions(&self, n: u64) -> Fut<'_, Value> {
        Box::pin(async move {
            self.call("factory_sessions", json!({"issue": n, "limit": RUNS}))
                .await
                .map_err(|e| format!("factory_sessions: {e}"))
        })
    }

    fn session<'a>(&'a self, id: &'a str) -> Fut<'a, Value> {
        Box::pin(async move {
            self.call("factory_session", json!({"id": id}))
                .await
                .map_err(|e| format!("factory_session: {e}"))
        })
    }

    fn log<'a>(&'a self, id: &'a str, file: &'a str, offset: u64, bytes: usize) -> Fut<'a, Value> {
        Box::pin(async move {
            self.call(
                "factory_log",
                json!({"id": id, "file": file, "offset": offset, "bytes": bytes}),
            )
            .await
            .map_err(|e| format!("factory_log: {e}"))
        })
    }

    fn status(&self) -> Fut<'_, Value> {
        Box::pin(async move {
            self.call("factory_status", json!({}))
                .await
                .map_err(|e| format!("factory_status: {e}"))
        })
    }
}

/// The run a ticket's console is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The factory's session id, as `work-5-2`.
    pub id: String,
    /// Whether it is running.
    pub live: bool,
    /// Its logs, when the list of runs carried them.
    pub logs: Option<Value>,
}

/// The run of issue `n` in a `factory_sessions` answer: the newest one
/// still running, else the newest that ended. None when there is none.
pub fn current_run(answer: &Value, n: u64) -> Option<Run> {
    let runs: Vec<&Value> = answer["sessions"]
        .as_array()?
        .iter()
        .filter(|s| s["id"].as_str().is_some_and(|id| !id.is_empty()))
        .filter(|s| s["issue"].as_u64().is_none_or(|i| i == n))
        .collect();
    let ended = |s: &Value| s["ended"].as_str().is_some_and(|e| !e.is_empty());
    let chosen = runs.iter().find(|s| !ended(s)).or_else(|| runs.first())?;
    Some(Run {
        id: chosen["id"].as_str()?.to_owned(),
        live: !ended(chosen),
        logs: chosen.get("logs").filter(|l| l.is_array()).cloned(),
    })
}

/// Whether a run's `logs` list has the log `file`.
pub fn has_log(logs: &Value, file: &str) -> bool {
    logs.as_array()
        .is_some_and(|l| l.iter().any(|f| f["file"].as_str() == Some(file)))
}

/// Where a first read starts: the last [`CHUNK`] of a log of `size` bytes.
pub fn tail_start(size: u64) -> u64 {
    size.saturating_sub(CHUNK as u64)
}

/// A chunk as shown: from `offset`, the cleaned `text`, and where the next
/// read starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub offset: u64,
    pub next: u64,
    pub text: String,
}

/// What of the factory's `raw` text read at `start` of a log of `size`
/// bytes is shown, cleaned. Only whole lines are shown where more may
/// follow, so a value is never masked in two halves: a line cut at the
/// chunk's end waits for the next read. A first read that starts inside the
/// log drops the line it starts in the middle of. A line longer than a
/// chunk is shown as it comes.
pub fn shown(raw: &str, start: u64, size: u64, live: bool, first: bool) -> Shown {
    let mut from = 0;
    if first
        && start > 0
        && let Some(i) = raw.find('\n')
    {
        from = i + 1;
    }
    let rest = &raw[from..];
    let end = start + raw.len() as u64;
    let more = live || end < size;
    let mut to = rest.len();
    if more {
        match rest.rfind('\n') {
            Some(i) => to = i + 1,
            None if raw.len() < CHUNK => to = 0,
            None => {}
        }
    }
    // Masking can make a line longer; keep the chunk within bounds by whole
    // lines, so what is left out is read next time.
    let mut text = clean(&rest[..to]);
    while text.len() > CHUNK {
        let target = to * CHUNK / text.len();
        match rest[..target].rfind('\n') {
            Some(i) => to = i + 1,
            None => {
                let mut cut = CHUNK;
                while !text.is_char_boundary(cut) {
                    cut -= 1;
                }
                text.truncate(cut);
                break;
            }
        }
        text = clean(&rest[..to]);
    }
    Shown {
        offset: start + from as u64,
        next: start + (from + to) as u64,
        text,
    }
}

/// `text` as a page may show it: control characters out, then anything
/// that looks secret hidden.
pub fn clean(text: &str) -> String {
    mask_secrets(&strip_controls(text))
}

/// `text` without terminal escape sequences and control characters, but
/// for newlines and tabs. A carriage return inside a line overwrites it, as
/// on a terminal, so a progress bar shows its last state.
pub fn strip_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut line_start = 0;
    while let Some(c) = chars.next() {
        match c {
            '\n' | '\t' => {
                out.push(c);
                if c == '\n' {
                    line_start = out.len();
                }
            }
            '\r' => {
                if chars.peek().is_some_and(|n| *n != '\n') {
                    out.truncate(line_start);
                }
            }
            '\u{1b}' => match chars.next() {
                Some('\n') => {
                    out.push('\n');
                    line_start = out.len();
                }
                Some('[') => csi(&mut chars),
                Some(']' | 'P' | 'X' | '^' | '_') => string(&mut chars),
                // Intermediates, then the final byte.
                Some(c) if ('\u{20}'..='\u{2f}').contains(&c) => {
                    for c in chars.by_ref() {
                        if !('\u{20}'..='\u{2f}').contains(&c) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\u{9b}' => csi(&mut chars),
            '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => string(&mut chars),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The rest of a control sequence: parameters and intermediates, then the
/// final byte.
fn csi(chars: &mut std::iter::Peekable<std::str::Chars>) {
    for c in chars.by_ref() {
        if ('\u{40}'..='\u{7e}').contains(&c) || !('\u{20}'..='\u{3f}').contains(&c) {
            break;
        }
    }
}

/// The rest of a control string, as a terminal title: up to BEL or the
/// string terminator.
fn string(chars: &mut std::iter::Peekable<std::str::Chars>) {
    while let Some(c) = chars.next() {
        match c {
            '\u{7}' | '\u{9c}' => break,
            '\u{1b}' => {
                if chars.peek() == Some(&'\\') {
                    chars.next();
                }
                break;
            }
            _ => {}
        }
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
    fn escapes_and_controls_go_and_newlines_and_tabs_stay() {
        assert_eq!(
            strip_controls("\u{1b}[1;32mok\u{1b}[0m\tdone\n"),
            "ok\tdone\n"
        );
        assert_eq!(strip_controls("\u{1b}]0;a title\u{7}after"), "after");
        assert_eq!(strip_controls("\u{1b}]8;;http://x\u{1b}\\link"), "link");
        assert_eq!(strip_controls("a\u{8}b\u{0}c\u{7f}d"), "abcd");
        assert_eq!(strip_controls("\u{9b}31mred"), "red");
        assert_eq!(strip_controls("\u{1b}(Bplain"), "plain");
        assert_eq!(strip_controls("line\r\nnext"), "line\nnext");
    }

    #[test]
    fn a_carriage_return_overwrites_its_line() {
        assert_eq!(
            strip_controls("before\n 10%\r 50%\r100%\nafter"),
            "before\n100%\nafter"
        );
        assert_eq!(strip_controls("end\r"), "end");
    }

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

    #[test]
    fn a_secret_behind_colour_is_still_hidden() {
        assert_eq!(clean("TOKEN=\u{1b}[1mabc\u{1b}[0m\n"), "TOKEN=[hidden]\n");
    }

    #[test]
    fn the_run_is_the_one_running_else_the_newest() {
        let answer = json!({"sessions": [
            {"id": "work-5-3", "issue": 5, "ended": "2026-11-21T10:00:00Z"},
            {"id": "work-5-2", "issue": 5, "ended": ""},
            {"id": "work-5-1", "issue": 5, "ended": "2026-11-20T10:00:00Z"},
        ]});
        let run = current_run(&answer, 5).unwrap();
        assert_eq!((run.id.as_str(), run.live), ("work-5-2", true));
        let answer = json!({"sessions": [
            {"id": "work-5-3", "issue": 5, "ended": "2026-11-21T10:00:00Z",
             "logs": [{"file": "console"}]},
            {"id": "work-9-1", "issue": 9},
        ]});
        let run = current_run(&answer, 5).unwrap();
        assert_eq!((run.id.as_str(), run.live), ("work-5-3", false));
        assert!(has_log(run.logs.as_ref().unwrap(), LOG));
        assert_eq!(current_run(&json!({"sessions": []}), 5), None);
        assert_eq!(current_run(&json!({}), 5), None);
        assert!(!has_log(&json!([{"file": "agent"}]), LOG));
    }

    #[test]
    fn a_first_read_starts_on_a_whole_line() {
        let s = shown("tail of a line\nwhole\nlast\n", 100, 126, false, true);
        assert_eq!(s.offset, 115);
        assert_eq!(s.text, "whole\nlast\n");
        assert_eq!(s.next, 126);
        let s = shown("all\n", 0, 4, false, true);
        assert_eq!((s.offset, s.next, s.text.as_str()), (0, 4, "all\n"));
    }

    #[test]
    fn a_line_still_being_written_waits() {
        let s = shown("done\nhalf", 10, 19, true, false);
        assert_eq!((s.offset, s.next, s.text.as_str()), (10, 15, "done\n"));
        let s = shown("half", 15, 19, true, false);
        assert_eq!((s.offset, s.next, s.text.as_str()), (15, 15, ""));
        // Once the run ended, the last line is shown as it is.
        let s = shown("half", 15, 19, false, false);
        assert_eq!((s.offset, s.next, s.text.as_str()), (15, 19, "half"));
    }

    #[test]
    fn a_chunk_stays_within_its_bound() {
        let line = "key=v\n".repeat(CHUNK / 6);
        let s = shown(&line, 0, line.len() as u64 * 2, false, false);
        assert!(s.text.len() <= CHUNK);
        assert!(s.text.ends_with('\n'));
        assert!(s.next < line.len() as u64);
        assert_eq!(tail_start(10), 0);
        assert_eq!(tail_start(CHUNK as u64 + 5), 5);
    }
}
