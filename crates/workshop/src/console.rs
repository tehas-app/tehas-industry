//! A ticket's session console as Obeya shows it: the run the factory is on
//! for the ticket, or its last one, and a chunk of that run's console,
//! cleaned for a page. The console is read through the factory's MCP server
//! (`factory_sessions`, `factory_session`, `factory_log`).
//!
//! Everything here but the reads is pure: which run, where a chunk is cut,
//! and what is taken out of it. The factory masks what it knows to be
//! secret; [`redact::mask`] is a second layer for what looks like one, and
//! like any matching it narrows a leak rather than rules one out.

use factory_api::mcp::{LogChunk, SessionDetail, SessionLines, SessionLog, Sessions, StatusAnswer};
use mcp::{FactoryTool, McpError, SessionsAsk};

use workshop_sync::ticket_chat::Fut;

/// The log read: the console as written during the run.
pub const LOG: &str = "console";
/// The most a chunk holds, in bytes, read and shown.
pub const CHUNK: usize = 64 * 1024;
/// How many of a ticket's runs are asked for, newest first. The one being
/// worked on is the newest, so a few are plenty.
pub const RUNS: u32 = 10;

/// A factory's runs and their logs, as its MCP server gives them. A trait,
/// so tests can stand in.
pub trait Consoles: Send + Sync {
    /// The newest [`RUNS`] runs of issue `n`.
    fn sessions(&self, n: u64) -> Fut<'_, Sessions>;
    /// The same, each run kept as the server gave it, for a reader that
    /// shows it whole.
    fn session_lines(&self, n: u64) -> Fut<'_, SessionLines>;
    /// Run `id` in full.
    fn session<'a>(&'a self, id: &'a str) -> Fut<'a, SessionDetail>;
    /// `bytes` of run `id`'s log `file` from `offset`.
    fn log<'a>(
        &'a self,
        id: &'a str,
        file: &'a str,
        offset: u64,
        bytes: usize,
    ) -> Fut<'a, LogChunk>;
    /// The size in bytes of run `id`'s whole log `file`. The factory sends
    /// the whole log for it, so it is asked only where no other read tells.
    fn log_size<'a>(&'a self, id: &'a str, file: &'a str) -> Fut<'a, u64>;
    /// The factory's status. A reader that gives none says so.
    fn status(&self) -> Fut<'_, StatusAnswer> {
        Box::pin(async { Err("the factory's status is not read here".to_owned()) })
    }
}

/// The runs of issue `n` the console asks for.
fn runs_of(n: u64) -> SessionsAsk {
    SessionsAsk {
        issue: Some(n),
        limit: Some(RUNS),
        ..SessionsAsk::default()
    }
}

/// A read's failure in words, after the tool's name. An answer that does not
/// read names the tool already.
fn said(tool: FactoryTool) -> impl Fn(McpError) -> String {
    move |e| match e {
        McpError::Unreadable(why) => why,
        e => format!("{}: {e}", tool.name()),
    }
}

impl Consoles for mcp::Client {
    fn sessions(&self, n: u64) -> Fut<'_, Sessions> {
        Box::pin(async move {
            mcp::Client::sessions(self, &runs_of(n))
                .await
                .map_err(said(FactoryTool::Sessions))
        })
    }

    fn session_lines(&self, n: u64) -> Fut<'_, SessionLines> {
        Box::pin(async move {
            mcp::Client::session_lines(self, &runs_of(n))
                .await
                .map_err(said(FactoryTool::Sessions))
        })
    }

    fn session<'a>(&'a self, id: &'a str) -> Fut<'a, SessionDetail> {
        Box::pin(async move {
            mcp::Client::session(self, id)
                .await
                .map_err(said(FactoryTool::Session))
        })
    }

    fn log<'a>(
        &'a self,
        id: &'a str,
        file: &'a str,
        offset: u64,
        bytes: usize,
    ) -> Fut<'a, LogChunk> {
        Box::pin(async move {
            mcp::Client::log(self, id, file, Some(offset), bytes)
                .await
                .map_err(said(FactoryTool::Log))
        })
    }

    fn log_size<'a>(&'a self, id: &'a str, file: &'a str) -> Fut<'a, u64> {
        Box::pin(async move {
            mcp::Client::log_size(self, id, file)
                .await
                .map_err(said(FactoryTool::Log))
        })
    }

    fn status(&self) -> Fut<'_, StatusAnswer> {
        Box::pin(async move {
            mcp::Client::status(self)
                .await
                .map_err(said(FactoryTool::Status))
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
    pub logs: Option<Vec<SessionLog>>,
}

/// The run of issue `n` in a page of its runs: the newest one still
/// running, else the newest that ended. None when the page lists runs and
/// none of them is this issue's. A page that lists no runs at all is an
/// error: it says nothing about the runs, and "no run" would be a claim
/// the answer never made.
pub fn current_run(page: &Sessions, n: u64) -> Result<Option<Run>, String> {
    let Some(runs) = page.sessions.as_ref() else {
        return Err("the page of runs does not list its runs".to_owned());
    };
    let runs: Vec<_> = runs
        .iter()
        .filter(|s| s.id.as_deref().is_some_and(|id| !id.is_empty()))
        .filter(|s| s.issue.is_none_or(|i| i == n))
        .collect();
    let ended = |s: &&factory_api::mcp::Session| s.ended.as_deref().is_some_and(|e| !e.is_empty());
    let Some(chosen) = runs.iter().find(|s| !ended(s)).or_else(|| runs.first()) else {
        return Ok(None);
    };
    let Some(id) = chosen.id.clone() else {
        return Err("the chosen run has no id".to_owned());
    };
    Ok(Some(Run {
        id,
        live: !ended(chosen),
        logs: chosen.logs.clone(),
    }))
}

/// Whether a run's logs have the log `file`.
pub fn has_log(logs: &[SessionLog], file: &str) -> bool {
    logs.iter().any(|l| l.file.as_deref() == Some(file))
}

/// Where a first read starts: the last [`CHUNK`] of a log of `size` bytes.
pub fn tail_start(size: u64) -> u64 {
    size.saturating_sub(CHUNK as u64)
}

/// A chunk of a log as the factory gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub text: String,
    /// Where the text starts.
    pub start: u64,
    /// The size of the log, or, when the read did not tell it, what the log
    /// is known to hold.
    pub size: u64,
    /// Whether more of the log follows.
    pub more: bool,
}

impl Read {
    /// What `got`, asked from `start`, tells; `asked` is the log's size
    /// found just before, if it was.
    fn of(got: LogChunk, start: u64, asked: Option<u64>) -> Result<Read, String> {
        let text = got.text.ok_or("the log has no text")?;
        let start = got.offset.unwrap_or(start);
        let end = start + text.len() as u64;
        let size = got.size.or(got.next.max(asked)).unwrap_or(end).max(end);
        Ok(Read {
            text,
            start,
            size,
            more: got.next.is_some() || end < size,
        })
    }
}

/// A chunk of run `id`'s console from `offset`, or the console's last
/// [`CHUNK`] when there is none.
///
/// The first look asks for the log's first [`CHUNK`]: a log no longer than
/// that is done with it. The factory may leave the size out of a read that
/// does not reach the log's end, and then the size is asked on its own. A
/// read from an offset asks no size.
///
/// The masked log can be shorter at a read than at the one before, when what
/// was written since makes the factory mask more of what stands before it,
/// and the factory refuses a start past the end. A refused read is so asked
/// once more, for the new last chunk; of it a read that had an offset gives
/// only the last line, if that has no end yet, as the lines before it were
/// shown. When the log is no shorter, the refusal stands.
pub async fn chunk(c: &dyn Consoles, id: &str, offset: Option<u64>) -> Result<Read, String> {
    let (start, size) = match offset {
        Some(o) => (o, None),
        None => {
            let head = c.log(id, LOG, 0, CHUNK).await?;
            let size = match (head.next, head.size) {
                (None, _) => return Read::of(head, 0, None),
                (_, Some(s)) => s,
                _ => c.log_size(id, LOG).await?,
            };
            (tail_start(size), Some(size))
        }
    };
    let refused = match c.log(id, LOG, start, CHUNK).await {
        Ok(got) => return Read::of(got, start, size),
        Err(e) => e,
    };
    let now = c.log_size(id, LOG).await?;
    let tail = tail_start(now);
    if offset.map_or(tail, |_| now) >= start {
        return Err(refused);
    }
    let mut got = Read::of(c.log(id, LOG, tail, CHUNK).await?, tail, Some(now))?;
    if offset.is_some() {
        let shown = got.text.rfind('\n').map_or(got.text.len(), |i| i + 1);
        got.text.drain(..shown);
        got.start += shown as u64;
    }
    Ok(got)
}

/// A chunk as shown: from `offset`, the cleaned `text`, and where the next
/// read starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub offset: u64,
    pub next: u64,
    pub text: String,
}

/// What of the factory's `raw` text read at `start` of a log is shown,
/// cleaned; `more` says that the log goes on after it, or may. Only whole lines are shown where more may
/// follow, so a value on one line is never masked in two halves: a line cut
/// at the chunk's end waits for the next read. A private key block spans
/// lines and is masked only in the read that holds its BEGIN line, so its
/// key lines in a later read, or in a first read that starts inside it,
/// show. A first read that starts inside the
/// log drops the line it starts in the middle of. A line longer than a
/// chunk is shown as it comes.
pub fn shown(raw: &str, start: u64, more: bool, first: bool) -> Shown {
    let mut from = 0;
    if first
        && start > 0
        && let Some(i) = raw.find('\n')
    {
        from = i + 1;
    }
    let rest = &raw[from..];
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
        let mut target = to * CHUNK / text.len();
        // A byte place, which may fall inside a wide character.
        while !rest.is_char_boundary(target) {
            target -= 1;
        }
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
/// that looks secret hidden. The mask reads the text as it is shown, so a
/// secret that a control character parted is read whole, and it is told
/// where something was taken out ([`redact::mask_joined`]), so a token that
/// a sequence parted from the word before it is read as it stood.
pub fn clean(text: &str) -> String {
    clean_without(text, |_| false)
}

/// The same without the characters that are `unseen` too, each of which is
/// taken out as a control character is.
pub(crate) fn clean_without(text: &str, unseen: fn(char) -> bool) -> String {
    let (shown, joins) = stripped(text, unseen);
    redact::mask_joined(&shown, &joins)
}

/// `text` without terminal escape sequences and control characters, but
/// for newlines and tabs, and the places in what is left where something
/// was taken out, in order. A carriage return inside a line overwrites it,
/// as on a terminal, so a progress bar shows its last state. What is
/// `unseen` goes too.
fn stripped(text: &str, unseen: fn(char) -> bool) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut joins: Vec<usize> = Vec::new();
    let mut chars = text.chars().peekable();
    let mut line_start = 0;
    while let Some(c) = chars.next() {
        match c {
            '\n' | '\t' => {
                out.push(c);
                if c == '\n' {
                    line_start = out.len();
                }
                continue;
            }
            '\r' => {
                if chars.peek().is_some_and(|n| *n != '\n') {
                    out.truncate(line_start);
                    while joins.last().is_some_and(|j| *j > line_start) {
                        joins.pop();
                    }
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
            c if c.is_control() || unseen(c) => {}
            c => {
                out.push(c);
                continue;
            }
        }
        if joins.last() != Some(&out.len()) {
            joins.push(out.len());
        }
    }
    (out, joins)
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
    use serde_json::json;

    fn strip_controls(text: &str) -> String {
        stripped(text, |_| false).0
    }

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

    /// A control character taken out may join a token's two halves, or join
    /// a word to its front: either way the token is hidden whole, and the
    /// word before it stays.
    #[test]
    fn a_token_a_control_character_parts_or_joins_is_hidden() {
        let prefix = redact::host_prefixes().next().unwrap();
        let token = format!("{prefix}{}", "MadeUp0Tok3n".repeat(3));
        let (head, tail) = token.split_at(20);
        for (raw, shown) in [
            (format!("pushed {head}\u{7}{tail} ok"), "pushed {} ok"),
            (format!("pushed {head}\u{1b}[0m{tail} ok"), "pushed {} ok"),
            (format!("pushed {head}\u{1b}(B{tail} ok"), "pushed {} ok"),
            (format!("pushed said\u{7}{token} ok"), "pushed said{} ok"),
            (format!("pushed said\u{0}{token} ok"), "pushed said{} ok"),
            (
                format!("pushed said\u{1b}[0m{token} ok"),
                "pushed said{} ok",
            ),
            (format!("pushed said\u{1b}(B{token} ok"), "pushed said{} ok"),
            (format!("pushed said\u{9b}0m{token} ok"), "pushed said{} ok"),
            (
                format!("pushed said\u{1b}[0m{head}\u{7}{tail} ok"),
                "pushed said{} ok",
            ),
            (format!("TOKEN\u{7}=abc{token}"), "TOKEN={}"),
            (
                "said\u{7}Bearer q1w2e3r4t5-fake".to_owned(),
                "saidBearer {}",
            ),
        ] {
            assert_eq!(clean(&raw), shown.replace("{}", redact::HIDDEN), "{raw:?}");
        }
    }

    /// A `=` or `:` with no name before it, where a sequence or a control
    /// character was taken out, as a bold banner has it, is shown as it is.
    #[test]
    fn a_coloured_banner_with_no_name_is_shown_as_it_is() {
        for (raw, shown) in [
            ("\u{1b}[1m=== Summary ===\u{1b}[0m\n", "=== Summary ===\n"),
            ("\u{1b}[1m=====\u{1b}[0m\n", "=====\n"),
            ("\u{1b}[33m=\u{1b}[0m value\n", "= value\n"),
            ("\u{7}=x\n", "=x\n"),
            ("ok \u{1b}[2m: done\n", "ok : done\n"),
            ("a\n\u{1b}[1m: x\u{1b}[0m\n", "a\n: x\n"),
        ] {
            assert_eq!(clean(raw), shown, "{raw:?}");
        }
    }

    /// Lines made by a fixed seed, so the law reads the same ones each run.
    struct Lines(u64);

    impl Lines {
        fn next(&mut self) -> u64 {
            // xorshift64*
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        /// A line of about `len` bytes: any character, or a piece of what
        /// a terminal, raw JSON, an address or a secret holds.
        fn line(&mut self, len: usize, pieces: &[String]) -> String {
            const WIDE: &[char] = &[
                '\u{e9}',
                '\u{65e5}',
                '\u{9b}',
                '\u{85}',
                '\u{2028}',
                '\u{1f642}',
            ];
            let mut out = String::new();
            while out.len() < len {
                match self.below(5) {
                    0 => out.push(char::from(self.below(0x80) as u8)),
                    1 => out.push(WIDE[self.below(WIDE.len())]),
                    _ => out.push_str(&pieces[self.below(pieces.len())]),
                }
            }
            out
        }

        /// Places in a line of `len` bytes, any byte, in any order, some
        /// twice, some at its end.
        fn joins(&mut self, len: usize) -> Vec<usize> {
            (0..self.below(len / 3 + 2))
                .map(|_| self.below(len + 1))
                .collect()
        }
    }

    /// The pieces [`Lines`] makes lines of: sequences and control
    /// characters, escapes written as programs write them, names, flags,
    /// marks, and each sample of secret whole and in halves.
    fn pieces() -> Vec<String> {
        let mut out: Vec<String> = [
            "\u{1b}[1m",
            "\u{1b}[0m",
            "\u{1b}[38;5;208m",
            "\u{1b}(B",
            "\u{1b}M",
            "\u{1b}]0;t\u{7}",
            "\u{1b}\n",
            "\u{1b}",
            "\u{7}",
            "\u{0}",
            "\u{9b}",
            "\r",
            "\r\n",
            "\n",
            "\t",
            "=",
            ":",
            "==",
            "===",
            ": ",
            "--",
            " ",
            "\"",
            "'",
            "\\",
            "\\n",
            r"\u001b",
            r"\x1b",
            r"\033",
            r"\133",
            r"\N{ESC}",
            "%",
            "%25",
            "%1B",
            "%5B",
            "=1B",
            "=0A",
            "&#x1b;",
            "&#91;",
            "&#",
            ";",
            "^[",
            "[",
            "32m",
            "1;",
            "0",
            "Bearer ",
            "Authorization: ",
            "Proxy-Authorization:",
            "TOKEN",
            "key",
            "apiKey",
            "password",
            "--password ",
            "_",
            "-",
            ".",
            "://",
            "@",
            "{",
            "}",
            "eyJ",
            "abc123",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        for sample in redact::secret_samples() {
            let half = sample.value.len() / 2;
            if let Some((head, tail)) = sample
                .value
                .is_char_boundary(half)
                .then(|| sample.value.split_at(half))
            {
                out.push(head.to_owned());
                out.push(tail.to_owned());
            }
            out.push(sample.value);
        }
        out
    }

    fn read_all(line: &str) {
        redact::mask(line);
        let joins: Vec<usize> = (0..=line.len()).step_by(3).collect();
        redact::mask_joined(line, &joins);
        clean(line);
    }

    /// The mask, the mask told where joins are, and the console's clean
    /// read any line without a panic, and a long line in time near its
    /// length: one sixteen times as long takes at most 48 times what the
    /// shorter took, and 5 s of room for a busy machine.
    #[test]
    fn any_line_is_read_without_a_panic_and_in_near_linear_time() {
        let mut lines = Lines(0x9e37_79b9_7f4a_7c15);
        let pieces = pieces();
        for _ in 0..20_000 {
            let len = lines.below(160);
            let line = lines.line(len, &pieces);
            let joins = lines.joins(line.len());
            redact::mask(&line);
            redact::mask_joined(&line, &joins);
            let shown = clean(&line);
            assert!(
                !shown
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t'),
                "{line:?} shows as {shown:?}"
            );
        }
        let small = lines.line(16 * 1024, &pieces);
        let large = lines.line(256 * 1024, &pieces);
        let t = std::time::Instant::now();
        read_all(&small);
        let bound = t.elapsed() * 48 + std::time::Duration::from_secs(5);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            read_all(&large);
            let _ = tx.send(());
        });
        assert!(rx.recv_timeout(bound).is_ok(), "took over {bound:?}");
    }

    #[test]
    fn the_run_is_the_one_running_else_the_newest() {
        let page = |v: serde_json::Value| -> Sessions { serde_json::from_value(v).unwrap() };
        let answer = page(json!({"sessions": [
            {"id": "work-5-3", "issue": 5, "ended": "2026-11-21T10:00:00Z"},
            {"id": "work-5-2", "issue": 5, "ended": ""},
            {"id": "work-5-1", "issue": 5, "ended": "2026-11-20T10:00:00Z"},
        ]}));
        let run = current_run(&answer, 5).unwrap().unwrap();
        assert_eq!((run.id.as_str(), run.live), ("work-5-2", true));
        let answer = page(json!({"sessions": [
            {"id": "work-5-3", "issue": 5, "ended": "2026-11-21T10:00:00Z",
             "logs": [{"file": "console"}]},
            {"id": "work-9-1", "issue": 9},
        ]}));
        let run = current_run(&answer, 5).unwrap().unwrap();
        assert_eq!((run.id.as_str(), run.live), ("work-5-3", false));
        assert!(has_log(run.logs.as_ref().unwrap(), LOG));
        assert_eq!(current_run(&page(json!({"sessions": []})), 5), Ok(None));
        // A page that does not list its runs says nothing about them: "no
        // run" would be a claim the answer never made.
        assert!(current_run(&page(json!({})), 5).is_err());
        let agent = SessionLog {
            file: Some("agent".into()),
        };
        assert!(!has_log(&[agent], LOG));
    }

    #[test]
    fn a_size_left_out_is_what_the_log_is_known_to_hold() {
        let read = |size, next, asked| {
            let got = LogChunk {
                size,
                next,
                offset: None,
                text: Some("0123456789".into()),
            };
            let r = Read::of(got, 30, asked).unwrap();
            assert_eq!(r.start, 30);
            (r.size, r.more)
        };
        assert_eq!(read(Some(40), None, None), (40, false));
        assert_eq!(read(Some(90), Some(40), None), (90, true));
        assert_eq!(read(None, Some(40), None), (40, true));
        assert_eq!(read(None, Some(40), Some(90)), (90, true));
        // The run wrote on since the size was found, or more was masked.
        assert_eq!(read(None, Some(40), Some(35)), (40, true));
        assert_eq!(read(Some(40), None, Some(90)), (40, false));
    }

    #[test]
    fn a_first_read_starts_on_a_whole_line() {
        let s = shown("tail of a line\nwhole\nlast\n", 100, false, true);
        assert_eq!(s.offset, 115);
        assert_eq!(s.text, "whole\nlast\n");
        assert_eq!(s.next, 126);
        let s = shown("all\n", 0, false, true);
        assert_eq!((s.offset, s.next, s.text.as_str()), (0, 4, "all\n"));
    }

    #[test]
    fn a_line_still_being_written_waits() {
        let s = shown("done\nhalf", 10, true, false);
        assert_eq!((s.offset, s.next, s.text.as_str()), (10, 15, "done\n"));
        let s = shown("half", 15, true, false);
        assert_eq!((s.offset, s.next, s.text.as_str()), (15, 15, ""));
        // Once the run ended, the last line is shown as it is.
        let s = shown("half", 15, false, false);
        assert_eq!((s.offset, s.next, s.text.as_str()), (15, 19, "half"));
    }

    #[test]
    fn a_chunk_cut_back_among_wide_characters_is_cut_whole() {
        // Masking makes the chunk longer than its bound, and the place the
        // cut looks back from falls inside a wide character.
        let raw = format!("{}{}\n", "TOKEN=a\n".repeat(4000), "日".repeat(1846));
        let s = shown(&raw, 0, true, false);
        assert!(s.text.len() <= CHUNK);
        assert!(s.text.ends_with('\n'));
        assert!(!s.text.contains("=a\n"), "every value is hidden");
    }

    #[test]
    fn a_chunk_stays_within_its_bound() {
        let line = "key=v\n".repeat(CHUNK / 6);
        let s = shown(&line, 0, true, false);
        assert!(s.text.len() <= CHUNK);
        assert!(s.text.ends_with('\n'));
        assert!(s.next < line.len() as u64);
        assert_eq!(tail_start(10), 0);
        assert_eq!(tail_start(CHUNK as u64 + 5), 5);
    }
}
