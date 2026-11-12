//! What the models read of one cycle (spec, "What it reads"): the session
//! from `factory_session`, the tail of its console from `factory_log`, and
//! its pull request on GitHub, cut into parts a piece of evidence can point
//! at. Pure: the reading is the program's, through the traits of
//! [`crate::scoring`].
//!
//! Input is kept small: a line per step and per role, the pull request's
//! title, body, files and review comments, each cut to a bound, and the end
//! of the console in blocks of lines. The cycle's tool calls and failed tool
//! calls are read from the session when tehas serves them there, and the
//! record says so when it does not.

use serde_json::{Map, Value, json};

use crate::score::{Part, Record};

/// The log a cycle's record reads: the console as written during the run,
/// where its checks and their results show.
pub const LOG: &str = "console";
/// How much of the end of the console is read, in bytes of masked text.
pub const LOG_BYTES: usize = 32 * 1024;
/// Lines of the console in one part.
pub const LOG_BLOCK: usize = 40;
/// The longest pull request body kept, in characters.
pub const BODY_MAX: usize = 4000;
/// The longest review comment kept, in characters.
pub const COMMENT_MAX: usize = 600;
/// The most files of the pull request listed.
pub const FILES_MAX: usize = 60;
/// The most review comments kept.
pub const COMMENTS_MAX: usize = 20;

/// One file the pull request changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrFile {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
}

/// One review comment on the pull request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comment {
    pub author: String,
    /// The file it is on.
    pub path: Option<String>,
    pub body: String,
}

/// The cycle's pull request as GitHub gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pr {
    pub title: String,
    pub body: String,
    /// The first files GitHub gives, at most a page of them.
    pub files: Vec<PrFile>,
    /// How many files the pull request changed in all, which can be more
    /// than `files` holds.
    pub changed_files: u64,
    pub comments: Vec<Comment>,
}

impl Pr {
    /// The pull request of GitHub's REST answers: the pull request, the
    /// first page of its files and of its review comments. A file or
    /// comment that does not read is left out; a pull request with no title
    /// does not read.
    pub fn from_rest(pull: &Value, files: &[Value], comments: &[Value]) -> Option<Pr> {
        Some(Pr {
            title: pull["title"].as_str()?.to_owned(),
            body: pull["body"].as_str().unwrap_or("").to_owned(),
            changed_files: pull["changed_files"].as_u64().unwrap_or(files.len() as u64),
            files: files
                .iter()
                .filter_map(|f| {
                    Some(PrFile {
                        path: f["filename"].as_str()?.to_owned(),
                        additions: f["additions"].as_u64().unwrap_or(0),
                        deletions: f["deletions"].as_u64().unwrap_or(0),
                    })
                })
                .collect(),
            comments: comments
                .iter()
                .filter_map(|c| {
                    Some(Comment {
                        author: c["user"]["login"].as_str().unwrap_or("someone").to_owned(),
                        path: c["path"].as_str().map(str::to_owned),
                        body: c["body"].as_str()?.to_owned(),
                    })
                })
                .collect(),
        })
    }
}

/// Everything read of one cycle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cycle {
    /// The issue the cycle worked on.
    pub issue: u64,
    /// The `session` object of `factory_session`.
    pub session: Value,
    /// The end of the console, or None when the session has none left (the
    /// host removes work logs after seven days).
    pub log: Option<String>,
    pub pr: Pr,
}

/// `text` cut to at most `max` characters, on a character, saying so.
pub fn cut(text: &str, max: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(max) {
        None => text.to_owned(),
        Some((at, _)) => format!("{} [cut]", text[..at].trim_end()),
    }
}

fn word<'a>(o: &'a Value, key: &str) -> Option<&'a str> {
    o[key].as_str().filter(|s| !s.is_empty())
}

fn num(o: &Value, key: &str) -> Option<u64> {
    o[key].as_u64()
}

/// The cycle in one line: its issue, attempt, how it started, how it ended
/// and how long it took.
fn summary(issue: u64, s: &Value) -> String {
    let mut out = format!("issue #{issue}");
    if let Some(a) = num(s, "attempt") {
        out.push_str(&format!(", attempt {a}"));
    }
    if let Some(h) = word(s, "how") {
        out.push_str(&format!(", started by {h}"));
    }
    if let Some(o) = word(s, "outcome") {
        out.push_str(&format!(", outcome {o}"));
    }
    if let Some(t) = num(s, "seconds") {
        out.push_str(&format!(", {t} s"));
    }
    for (key, name) in [
        ("failedStep", "failed step"),
        ("failureKind", "failure kind"),
        ("parkReason", "park reason"),
    ] {
        if let Some(v) = word(s, key) {
            out.push_str(&format!(", {name} {v}"));
        }
    }
    out
}

fn step_line(s: &Value) -> String {
    let mut out = word(s, "step").unwrap_or("a step").to_owned();
    if let Some(r) = num(s, "round") {
        out.push_str(&format!(" round {r}"));
    }
    if let Some(t) = num(s, "seconds") {
        out.push_str(&format!(": {t} s"));
    }
    out
}

fn role_line(r: &Value) -> String {
    let mut out = word(r, "role").unwrap_or("a role").to_owned();
    if let Some(m) = word(r, "model") {
        out.push_str(&format!(": {m}"));
    }
    for (key, name) in [
        ("turns", "turns"),
        ("input", "input tokens"),
        ("output", "output tokens"),
    ] {
        if let Some(n) = num(r, key) {
            out.push_str(&format!(", {n} {name}"));
        }
    }
    if let Some(ms) = num(r, "ms") {
        out.push_str(&format!(", {} s of model time", ms / 1000));
    }
    if let Some(t) = role_tools(r) {
        out.push_str(&format!(", {}", t.line()));
    }
    out
}

/// A cycle's tool calls and those that ended in an error, as tehas records
/// them in analytics from the agent harness's result (`toolCalls` and
/// `toolErrors`, analytics schema 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tools {
    pub calls: u64,
    pub errors: u64,
}

impl Tools {
    fn line(self) -> String {
        format!("{} tool calls, {} failed", self.calls, self.errors)
    }
}

/// What the record says when the session names no counts: tehas before it
/// served them, a harness that does not report them, or a planning turn.
pub const TOOLS_MISSING: &str = "tool-call counts not recorded for this cycle";

fn role_tools(r: &Value) -> Option<Tools> {
    Some(Tools {
        calls: num(r, "toolCalls")?,
        errors: num(r, "toolErrors")?,
    })
}

/// The cycle's tool-call counts: the run's own, else the sum over its roles
/// when every role names them. None when they are not all there, so a part
/// is never passed off as the whole.
pub fn tools(session: &Value) -> Option<Tools> {
    if let Some(t) = role_tools(session) {
        return Some(t);
    }
    let roles = list(session, "roles");
    if roles.is_empty() {
        return None;
    }
    roles.iter().try_fold(
        Tools {
            calls: 0,
            errors: 0,
        },
        |sum, r| {
            let t = role_tools(r)?;
            Some(Tools {
                calls: sum.calls + t.calls,
                errors: sum.errors + t.errors,
            })
        },
    )
}

fn list<'a>(s: &'a Value, key: &str) -> &'a [Value] {
    s[key].as_array().map_or(&[], Vec::as_slice)
}

/// The parts of a cycle's record, in the order the models read them.
pub fn build(c: &Cycle) -> Record {
    let mut parts = Vec::new();
    let mut part = |id: String, text: String| parts.push(Part { id, text });
    part("cycle".to_owned(), summary(c.issue, &c.session));
    part(
        "tools".to_owned(),
        tools(&c.session).map_or_else(|| TOOLS_MISSING.to_owned(), Tools::line),
    );
    for (i, s) in list(&c.session, "steps").iter().enumerate() {
        part(format!("step.{}", i + 1), step_line(s));
    }
    for (i, r) in list(&c.session, "roles").iter().enumerate() {
        part(format!("role.{}", i + 1), role_line(r));
    }
    part("pr.title".to_owned(), cut(&c.pr.title, COMMENT_MAX));
    let body = if c.pr.body.trim().is_empty() {
        "(no body)".to_owned()
    } else {
        cut(&c.pr.body, BODY_MAX)
    };
    part("pr.body".to_owned(), body);
    if !c.pr.files.is_empty() {
        let mut lines: Vec<String> =
            c.pr.files
                .iter()
                .take(FILES_MAX)
                .map(|f| format!("{} +{} -{}", f.path, f.additions, f.deletions))
                .collect();
        let listed = lines.len() as u64;
        let all = c.pr.changed_files.max(c.pr.files.len() as u64);
        if all > listed {
            lines.push(format!("and {} more", all - listed));
        }
        part("pr.files".to_owned(), lines.join("\n"));
    }
    for (i, r) in c.pr.comments.iter().take(COMMENTS_MAX).enumerate() {
        let on = r
            .path
            .as_deref()
            .map_or(String::new(), |p| format!(" on {p}"));
        part(
            format!("review.{}", i + 1),
            format!("{}{on}: {}", r.author, cut(&r.body, COMMENT_MAX)),
        );
    }
    if let Some(log) = &c.log {
        let lines: Vec<&str> = log.lines().collect();
        for (i, block) in lines.chunks(LOG_BLOCK).enumerate() {
            let text = block.join("\n");
            if !text.trim().is_empty() {
                part(format!("log.{}", i * LOG_BLOCK + 1), text);
            }
        }
    }
    Record { parts }
}

/// The cycle's run time, from the session.
pub fn run_seconds(session: &Value) -> Option<u64> {
    num(session, "seconds")
}

/// The cycle's tokens, input and output of every role, when the session
/// names any.
pub fn tokens(session: &Value) -> Option<u64> {
    let roles = list(session, "roles");
    let counts: Vec<u64> = roles
        .iter()
        .flat_map(|r| [num(r, "input"), num(r, "output")])
        .flatten()
        .collect();
    (!counts.is_empty()).then(|| counts.iter().sum())
}

/// The context kept with each score. Only the tehas tag comes from the
/// cycle itself, from its session. The engineer cannot learn the industry
/// release or the factory's `MW_TRAITS` as they were when the cycle ran: a
/// cycle can wait in the queue for days, across an upgrade or a traits
/// change. So those two are named for when they were read, at scoring. The
/// skills and settings commits the spec asks for are not known to the
/// engineer at all and are left out. `tool_counts` says whether the session
/// held the cycle's tool-call counts, so a score made without them is told
/// apart from one made with them, and the trend marks the week they came.
pub fn context(session: &Value, traits_at_scoring: &[String], scored_by_release: &str) -> Value {
    let mut o = Map::new();
    if let Some(t) = word(session, "tehasVersion") {
        o.insert("tehas".to_owned(), json!(t));
    }
    o.insert("scored_by_release".to_owned(), json!(scored_by_release));
    o.insert(
        "traits_at_scoring".to_owned(),
        json!(traits_at_scoring.join(" ")),
    );
    let counts = if tools(session).is_some() {
        "recorded"
    } else {
        "missing"
    };
    o.insert("tool_counts".to_owned(), json!(counts));
    Value::Object(o)
}

/// Whether the session still has the log `word`.
pub fn has_log(session: &Value, word: &str) -> bool {
    list(session, "logs")
        .iter()
        .any(|l| l["file"].as_str() == Some(word))
}

/// How far back a factory's `factory_session` reaches: tehas keeps the runs
/// whose session started in the last 30 days.
pub const WINDOW: i64 = 30 * 86400;

/// How close to the end of the window a session that does not read counts
/// as gone. The factory's clock, and the `started` it filters on, can be a
/// little off the stamp in the id.
pub const WINDOW_MARGIN: i64 = 3600;

/// When the session `id` started: the stamp after its last `-`, as in
/// `work-12-1792485967`.
pub fn session_started(id: &str) -> Option<i64> {
    let (_, stamp) = id.rsplit_once('-')?;
    if stamp.is_empty() || !stamp.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    stamp.parse().ok()
}

/// Whether the session `id` is, at `now`, at or past the end of the factory's
/// window, so `factory_session` no longer gives it. An id with no stamp is
/// not: it is read as any other.
pub fn aged_out(id: &str, now: i64) -> bool {
    session_started(id).is_some_and(|t| t.saturating_add(WINDOW - WINDOW_MARGIN) <= now)
}
