//! A ticket's session console as Obeya shows it: the run the factory is on
//! for the ticket, or its last one, and a chunk of that run's console,
//! cleaned for a page. The console is read through the factory's MCP server
//! (`factory_sessions`, `factory_session`, `factory_log`), the same reads
//! the engineer makes of a cycle.
//!
//! Everything here but the reads is pure: which run, where a chunk is cut,
//! and what is taken out of it. The factory masks what it knows to be
//! secret; [`workshop_sessions::scrub::mask_secrets`] is a second layer for what looks
//! like one, and like any matching it narrows a leak rather than rules one
//! out.

use serde_json::{Value, json};

use workshop_sync::ticket_chat::Fut;

/// The log read: the console as written during the run.
pub const LOG: &str = "console";
/// The most a chunk holds, in bytes, read and shown.
pub const CHUNK: usize = 64 * 1024;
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
    workshop_sessions::scrub::mask_secrets(&strip_controls(text))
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
