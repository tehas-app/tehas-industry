//! `industry millwright-gate`'s `factory history <project>` (spec
//! `2026-11-03-achievements.md`, "Gate: `factory history <p>`"): read a
//! factory's finished cycles, keep them under its history in the archive, and
//! print what is kept, so the achievements panel has hours to show.
//!
//! The state sits beside [`crate::archive`]'s copies and belongs to this
//! command alone: `<dir>/history/<project>/lines.jsonl` holds the lines and
//! `lines.cursor` the cursor tehas printed as `next` for the read that brought
//! them, written only once those lines are in place. A read that fails halfway
//! asks for the same lines again next time rather than losing them, the same
//! promise [`crate::archive`] makes for its copies. The cursor file is named
//! apart from the archive's own because the two cursors move apart: the export
//! of #244 counts whole cycles it copied, this one counts lines it read.
//!
//! Lines older than [`KEEP`] are dropped on every read, so the file holds the
//! window the panel asks about and not the factory's whole life. The cursor
//! still moves past them: tehas does not give them out again, which is why the
//! copy on disk is what has to remember them.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};

use crate::archive::{self, Cursor};
use crate::backend::Backend;

/// How long a line is kept: the window the panel asks about is 7 days, and
/// the extra day is what lets a read made just before a close still show it.
/// The same 8 days the spec's GitHub read reaches back to.
pub const KEEP: TimeDelta = TimeDelta::days(8);

/// The line the history of `project` is appended to.
pub const LINES: &str = "lines.jsonl";
/// The cursor of that read, beside the lines.
pub const LINES_CURSOR: &str = "lines.cursor";
/// The lock one read of one project holds, in its history directory: the
/// cursor is read, moved and written by this command alone, so a line is
/// appended once only while no second read of the same project is open (the
/// same discipline as [`crate::archive`]'s lock).
pub const LOCK: &str = "history.lock";

/// The feature a factory must name before this reads its history: the word
/// tehas prints in its `api --json` features. A factory must name it to be
/// read at all, which is what tells a factory without the command from one
/// whose history did not answer.
const HISTORY: &str = "history";
/// What a factory says when it was not built with a command.
const LACKS: &str = "lacks";

/// The most of standard output the gate reads from one history answer. tehas
/// writes no new line for a cycle that has not ended, so the answer is bounded
/// by what the factory has finished; this is room to spare for one read.
const ANSWER_MAX: usize = 8 << 20;

/// Where a read stopped before it could ask the factory, or before its answer
/// could be kept: the cursor file that is not a cursor, the directory that
/// cannot be made, the command that reached no tehas at all. The factory that
/// has no history to give is not a failure of this kind — it is
/// [`Read::NoHistory`], which the gate prints as a panel with no history rather
/// than as one that broke.
#[derive(Debug, PartialEq, Eq)]
pub enum Unreadable {
    Failed(String),
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Unreadable::Failed(why) = self;
        write!(f, "the factory's history: {why}")
    }
}

/// Where the lines and the cursor of `project` live, beside the archive's
/// copies. The name goes through [`archive::history_dir`], which keeps a name
/// that is not one out of the path.
pub fn lines_path(dir: &Path, project: &str) -> PathBuf {
    archive::history_dir(dir, project).join(LINES)
}

/// The cursor file of `project`'s lines.
pub fn lines_cursor_path(dir: &Path, project: &str) -> PathBuf {
    archive::history_dir(dir, project).join(LINES_CURSOR)
}

/// The read of one factory's history: what the factory's own commands answered
/// with. Every arm says enough for the gate to print and to log, and none of
/// them is a printed 0 hours: a factory that did not answer prints no lines.
#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    /// The factory's tehas printed its object: the lines it gave and the
    /// cursor it named for the next read, which is None when it named none.
    Lines {
        lines: Vec<Value>,
        next: Option<Cursor>,
    },
    /// The factory has no history to give: it does not name the feature in
    /// `tehas api --json`, or its tehas said it lacks the command.
    NoHistory,
    /// The commands gave nothing to read: no answer in time, an answer that is
    /// not UTF-8 or not JSON at all, or an object this cannot read.
    NoAnswer(String),
}

impl Read {
    /// The lines to print and to keep. Nothing, for a factory that gave none.
    pub fn lines(&self) -> &[Value] {
        match self {
            Read::Lines { lines, .. } => lines,
            Read::NoHistory | Read::NoAnswer(_) => &[],
        }
    }

    /// The cursor to keep, which is a cursor only for a read that answered with
    /// one: a factory that did not answer keeps where it was.
    pub fn next(&self) -> Option<&Cursor> {
        match self {
            Read::Lines { next, .. } => next.as_ref(),
            Read::NoHistory | Read::NoAnswer(_) => None,
        }
    }

    /// Whether the read is a factory with nothing to show, as opposed to one
    /// that did not answer: the two print the same and log differently.
    pub fn unreadable(&self) -> bool {
        !matches!(self, Read::Lines { .. })
    }

    /// Why a read that is not [`Read::Lines`] did not answer, for the log.
    pub fn why(&self) -> String {
        match self {
            Read::Lines { .. } => String::new(),
            Read::NoHistory => format!("the factory lacks {HISTORY:?}"),
            Read::NoAnswer(e) => format!("the factory's history: {e}"),
        }
    }
}

/// `next` as the answer gave it: a cursor, or None when it named none, and an
/// error when it named something that is not one — that would be asked for as
/// the start of the next read.
fn next_of(answer: &Value) -> Result<Option<Cursor>, String> {
    match &answer["next"] {
        Value::Null => Ok(None),
        Value::String(text) => Cursor::parse(text)
            .map(Some)
            .map_err(|e| format!("next {e}")),
        other => Err(format!("next {other} is not a cursor")),
    }
}

/// The answer's lines, or why it has none. tehas prints them under
/// `cycles`, oldest first, the key `industry-mcp history` prints the
/// factory's own sessions under. An answer with no such key printed nothing
/// to keep, which is what a factory with no finished cycle answers, and is
/// read as an empty list rather than a failure. Anything else is an answer
/// this cannot keep.
fn lines_of(answer: &Value) -> Result<Vec<Value>, String> {
    match &answer["cycles"] {
        Value::Array(lines) => Ok(lines.clone()),
        Value::Null => Ok(Vec::new()),
        other => Err(format!("cycles {other} is not a list")),
    }
}

/// The `tehas api --json` of the factory, or None when it did not answer at
/// all. The gate asks it first, because a factory without the `history` feature
/// is the common case and its refusal is not a fault: the panel says it has no
/// history either way, and the log says which of the two it was. A factory
/// whose `api` did not answer is not taken as one without the feature: the
/// history command is asked anyway, and its own answer decides.
async fn features<B: Backend>(backend: &B, project: &str) -> Option<factory_api::Api> {
    let out = backend
        .run(project, &["api".to_owned(), "--json".to_owned()])
        .await
        .ok()?;
    features_of(&Answer::of(&out))
}

/// The features a `tehas api --json` named, or None from an answer that is not
/// one. Read apart from the call, so the answer of the factory's `api` is
/// decided in the same place as the answer of its `history`.
fn features_of(out: &Answer) -> Option<factory_api::Api> {
    let text = std::str::from_utf8(&out.stdout).ok()?;
    factory_api::Api::parse(text.trim()).ok()
}

/// The `tehas history --json --after <cursor>` of one read, as
/// [`factory_api::history_after`] builds it. The cursor is tehas's own shape
/// and this only ever holds one, so the refusal is unreachable in a run and is
/// read as the factory not answering rather than as a bug to report.
async fn ask<B: Backend>(backend: &B, project: &str, cursor: &Cursor) -> Read {
    let api = features(backend, project).await;
    if api.as_ref().is_some_and(|a| !a.has(HISTORY)) {
        return Read::NoHistory;
    }
    let Some(args) = factory_api::history_after(&cursor.to_string()) else {
        // Unreachable: a Cursor is this shape by construction.
        return Read::NoAnswer(format!("{cursor} is not a cursor"));
    };
    match backend.run(project, &args).await {
        Ok(out) => answer_of(&Answer::of(&out)),
        Err(e) => Read::NoAnswer(e.to_string()),
    }
}

/// How one `tehas` command of the read ended, as the factory's answer reached
/// industry: its exit, its standard output and the first line of its error.
/// The read of `tehas history --json` and the read of `tehas api --json` are
/// both judged from this, in one place, with no factory, no network and no
/// clock in it.
pub struct Answer {
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Answer {
    /// What the factory's tehas gave back, for its own reading.
    pub fn of(out: &crate::backend::Output) -> Answer {
        Answer {
            status: out.status,
            stdout: out.stdout.clone(),
            stderr: out.stderr.clone(),
        }
    }

    /// Why the command did not succeed, in a few words for the log: the shape
    /// [`crate::backend::Output::failure`] gives, read from the answer alone.
    fn failure(&self) -> String {
        let status = match self.status {
            Some(s) => format!("exit {s}"),
            None => "ended by a signal".to_owned(),
        };
        if self.stderr.is_empty() {
            status
        } else {
            format!("{status}: {}", self.stderr)
        }
    }
}

/// What the factory's `tehas history --json` printed. tehas exits 1 when its
/// state is `fail` or its data are stale but still prints the object (as
/// `Output::status` reads it), so exit 0 and 1 count only with an object: an
/// exit 1 that printed none is tehas's own "not yet" and did not answer, since
/// reading it as a refusal would give that exit the same panel as a factory that
/// finished no work. Any other exit is tehas's refusal, and only one that says
/// the factory lacks the feature (`the factory lacks "history"`, as
/// [`factory_api::Error::Missing`] words it) is [`Read::NoHistory`] — the gate
/// has already seen the feature named in `api --json`, and a tehas that failed
/// for another reason must not be shown to the panel as a factory that did no
/// work. Anything else that did not answer is [`Read::NoAnswer`]. Either of them
/// prints no lines and exits 1, so the panel is never shown a 0 that was really
/// a factory industry could not read.
pub fn answer_of(out: &Answer) -> Read {
    if out.stdout.len() > ANSWER_MAX {
        return Read::NoAnswer("its answer is longer than this reads".to_owned());
    }
    let Ok(text) = std::str::from_utf8(&out.stdout) else {
        return Read::NoAnswer("its answer is not UTF-8".to_owned());
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        // No object at all: tehas always prints one, so this is a tehas that
        // said nothing, and the read keeps the cursor it had.
        return Read::NoAnswer(if out.stderr.is_empty() {
            "printed nothing".to_owned()
        } else {
            out.failure()
        });
    }
    if !matches!(out.status, Some(0 | 1)) {
        return refused(out, trimmed);
    }
    let Ok(answer) = serde_json::from_str::<Value>(trimmed) else {
        return refused(out, trimmed);
    };
    if answer.get("api").and_then(Value::as_u64) != Some(factory_api::API) {
        return refused(out, trimmed);
    }
    let next = match next_of(&answer) {
        Ok(next) => next,
        Err(e) => return Read::NoAnswer(e),
    };
    match lines_of(&answer) {
        Ok(lines) => Read::Lines { lines, next },
        Err(e) => Read::NoAnswer(e),
    }
}

/// A refusal: what tehas said.
fn refused(out: &Answer, text: &str) -> Read {
    let said = if text.is_empty() {
        out.stderr.clone()
    } else {
        format!("{} {text}", out.stderr)
    };
    if said.contains(HISTORY) && said.contains(LACKS) {
        return Read::NoHistory;
    }
    Read::NoAnswer(if text.is_empty() {
        out.failure()
    } else {
        format!("{}: {}", out.failure(), one_line(text))
    })
}

/// A command's answer shown in a reason: one line, bounded.
fn one_line(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.chars().take(200).collect()
}

/// The cursor of `project`'s lines, or [`Cursor::first`] when the archive has
/// none: the first read of a factory whose history was never brought over,
/// which reads the whole history once from tehas's own start.
/// A file whose line is not a cursor is refused here, where it is read (the
/// operator's mistake is an editor left open on this path), and the read that
/// would have moved past those lines does not run.
fn read_cursor(dir: &Path, project: &str) -> Result<Cursor, Unreadable> {
    let path = lines_cursor_path(dir, project);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let line = text.lines().next().unwrap_or_default().trim();
            if line.is_empty() {
                return Err(Unreadable::Failed(format!(
                    "{}: no cursor on its first line",
                    path.display()
                )));
            }
            Cursor::parse(line).map_err(|e| Unreadable::Failed(format!("{}: {e}", path.display())))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Cursor::first()),
        Err(e) => Err(Unreadable::Failed(format!("{}: {e}", path.display()))),
    }
}

/// Write `project`'s lines cursor: a file of this process alone at mode 600,
/// then a rename onto the name, so a reader sees the old line or the new one
/// and never half of either (the discipline of `archive::write_cursor`, which
/// is private to that module because its own cursor file is its business).
/// Called only once the lines are in place, which is what keeps a read that
/// died halfway from losing the lines it had already been given.
fn write_cursor(dir: &Path, project: &str, cursor: &Cursor) -> Result<(), Unreadable> {
    let history = archive::history_dir(dir, project);
    std::fs::create_dir_all(&history)
        .map_err(|e| Unreadable::Failed(format!("{}: {e}", history.display())))?;
    let tmp = history.join(format!("lines.cursor.tmp.{}", std::process::id()));
    let path = lines_cursor_path(dir, project);
    let text = format!("{cursor}\n");
    let written = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, &path)
    })();
    written.map_err(|e| Unreadable::Failed(format!("{}: {e}", path.display())))
}

/// The lines of the file kept: those with an `ended` at or after `cutoff`,
/// and those with none. A line with no `ended` has not ended, so 8 days
/// cannot be said to have passed since; dropping it would be a guess that it
/// has, and a cycle interrupted without its line ever closing would vanish.
/// A line whose `ended` is not a time this reads is kept too, so an answer
/// whose shape this does not know stays on disk for a person to read rather
/// than being thrown away by a reader.
fn kept(lines: &[Value], cutoff: DateTime<Utc>) -> Vec<Value> {
    lines
        .iter()
        .filter(|line| match line["ended"].as_str() {
            Some(text) => match DateTime::parse_from_rfc3339(text) {
                Ok(ended) => ended >= cutoff,
                Err(_) => true,
            },
            None => true,
        })
        .cloned()
        .collect()
}

/// Append `lines` to `project`'s file, one JSON object a line. The file is
/// opened appended, so a read that stopped halfway leaves whole lines and the
/// next read starts before them again.
fn append(path: &Path, lines: &[Value]) -> Result<(), Unreadable> {
    let text = lines.iter().map(|l| format!("{l}\n")).collect::<String>();
    let opened = (|| -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    opened.map_err(|e| Unreadable::Failed(format!("{}: {e}", path.display())))
}

/// Read the file's lines, for the window to be applied to what the read added.
/// A line that is not JSON is dropped rather than refused: it is what a person
/// left in the file, and the panel reads what it can.
fn read_lines(path: &Path) -> Result<Vec<Value>, Unreadable> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text
            .lines()
            .filter_map(|line| serde_json::from_str(line.trim()).ok())
            .collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(Unreadable::Failed(format!("{}: {e}", path.display()))),
    }
}

/// Rewrite `path` with exactly `lines`, atomically: a reader of the file sees
/// the old window or the new one. Its failure is the caller's to answer, and
/// the caller leaves the cursor where it was when this goes wrong, so the
/// lines are read again rather than lost.
fn rewrite(path: &Path, lines: &[Value]) -> Result<(), Unreadable> {
    let text = lines.iter().map(|l| format!("{l}\n")).collect::<String>();
    // Staged beside the file, under a name no other read of this project is
    // using, and renamed onto it: the same discipline as the cursor file.
    let tmp = path.with_file_name(format!(".{}.tmp.{}", file_name(path), std::process::id()));
    let written = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    written.map_err(|e| Unreadable::Failed(format!("{}: {e}", path.display())))
}

/// The last part of `path`, for the name of a file staged beside it.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "history".to_owned())
}

/// What the gate prints for a factory whose history it could not read: the
/// panel then says it has no history for that factory, never 0 hours.
pub fn no_answer() -> String {
    json!({ "api": factory_api::API, "lines": Value::Null }).to_string()
}

/// What the gate prints for a factory whose lines it read: everything kept in
/// the window, oldest first, as tehas printed them. An empty window prints the
/// empty list, which is the truth about a factory with nothing finished in it.
pub fn answer(lines: &[Value]) -> String {
    json!({ "api": factory_api::API, "lines": lines }).to_string()
}

/// What one read of one factory left: the lines now in the window, or the
/// reason the factory gave none of them. The gate prints `answer` for the
/// first and `no_answer` for the second, and exits 1 on the second.
#[derive(Debug, PartialEq, Eq)]
pub enum Kept {
    Lines(Vec<Value>),
    /// The factory has no history, or its history did not answer. [`Read::why`]
    /// says which, for the line the gate logs.
    None(String),
}

impl Kept {
    /// What the gate prints for this read.
    pub fn print(&self) -> String {
        match self {
            Kept::Lines(lines) => answer(lines),
            Kept::None(_) => no_answer(),
        }
    }

    /// Its exit status: 0 for lines, 1 for a factory the panel cannot count.
    pub fn status(&self) -> u8 {
        match self {
            Kept::Lines(_) => 0,
            Kept::None(_) => 1,
        }
    }

    /// The lines kept, for a caller that wants no more than their number.
    pub fn len(&self) -> usize {
        match self {
            Kept::Lines(lines) => lines.len(),
            Kept::None(_) => 0,
        }
    }

    /// Whether anything was kept. Needed beside `len` by the lints.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The one line the gate logs for this read: what it printed, or why it
    /// printed nothing.
    pub fn said(&self) -> String {
        match self {
            Kept::Lines(lines) => format!("printed {} lines", lines.len()),
            Kept::None(why) => format!("no history: {why}"),
        }
    }
}

/// Read one factory's history into the archive `dir` and say what is kept.
///
/// The order is the promise: the lines come down from the factory, are
/// appended, then the window is applied, and only then does the cursor move.
/// A failure at any of those leaves the cursor as it was, so the same lines
/// are read again rather than lost — which is why the cursor is never moved
/// past lines this process has not put on disk. `dir` is `[archive] dir`, said
/// to be there by the caller.
pub async fn read<B: Backend>(
    backend: &B,
    project: &str,
    dir: &Path,
    now: DateTime<Utc>,
) -> Result<Kept, Unreadable> {
    let cursor = read_cursor(dir, project)?;
    let fresh = ask(backend, project, &cursor).await;
    if fresh.unreadable() {
        return Ok(Kept::None(fresh.why()));
    }
    let path = lines_path(dir, project);
    let new = fresh.lines();
    // The empty list writes nothing: the file is what it was, and the cursor
    // still moves past lines tehas has already given out.
    if !new.is_empty() {
        append(&path, new)?;
    }
    // The window is applied to the whole file and the file rewritten only when
    // something dropped out of it: a factory whose every line is inside the
    // window is left as the append made it, so a read never rewrites a file
    // that needs no trimming.
    let all = read_lines(&path)?;
    let kept = kept(&all, now - KEEP);
    if kept.len() != all.len() {
        rewrite(&path, &kept)?;
    }
    // The cursor moves last: the lines are on disk, so tehas will not be asked
    // for them again.
    if let Some(next) = fresh.next() {
        write_cursor(dir, project, next)?;
    }
    Ok(Kept::Lines(kept))
}

/// The lock file of one read of one project, held for the read. Takes the
/// same history directory as [`crate::archive`]'s lock, so a read of the lines
/// and a run of the export of one project cannot move their cursors at once.
/// The directory is made first: a factory whose history was never read has no
/// directory yet, and [`crate::lock_as`] will not make one.
pub fn lock(dir: &Path, project: &str) -> Result<File, crate::Locked> {
    let history = archive::history_dir(dir, project);
    std::fs::create_dir_all(&history)
        .map_err(|e| crate::Locked::Failed(format!("{}: {e}", history.display())))?;
    crate::lock_as(&history, LOCK)
}
