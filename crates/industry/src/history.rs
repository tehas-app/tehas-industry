//! `industry millwright-gate`'s `factory history <project>` (spec
//! `2026-11-03-achievements.md`, "Gate: `factory history <p>`"): read a
//! factory's finished cycles, keep them under its history in the archive, and
//! print what is kept, so the achievements panel has hours to show.
//!
//! The state sits beside [`crate::archive`]'s copies and belongs to this
//! command alone: `<dir>/history/<project>/lines.jsonl` holds the lines and
//! `lines.cursor` the cursor tehas named for the next read, written once the
//! lines before it are on disk. A read that fails halfway asks for the same
//! lines again next time rather than losing them, the same promise
//! [`crate::archive`] makes for its copies. The cursor file is named apart from
//! the archive's own because the two cursors move apart: the export of #244
//! counts whole cycles it copied, this one counts lines it read. The two take
//! different locks in that directory and each moves only its own cursor.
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
use crate::backend::{Backend, first_line};

/// How long a line is kept: the window the panel asks about is 7 days, and
/// the extra day is what lets a read made just before a close still show it.
/// The same 8 days the spec's GitHub read reaches back to.
pub const KEEP: TimeDelta = TimeDelta::days(8);

/// The line the history of `project` is appended to.
const LINES: &str = "lines.jsonl";
/// The cursor of that read, beside the lines.
const LINES_CURSOR: &str = "lines.cursor";
/// The lock one read of one project holds, in its history directory: the
/// cursor is read, moved and written by this command alone. `crate::archive`
/// takes its own lock in the same directory for its own cursor, so the two
/// commands do not exclude each other and never need to.
const LOCK: &str = "history.lock";

/// The feature a factory must name before this reads its history: the word
/// tehas prints in its `api --json` features. A factory must name it to be
/// read at all, which is what tells a factory without the command from one
/// whose history did not answer.
const HISTORY: &str = "history";
/// tehas's own words for a command its release was not built with: the words
/// [`factory_api::Error::Missing`] prints before the feature's own name, so
/// the phrase the gate matches is the phrase the crate that owns the contract
/// emits. `HISTORY` is the feature's name, matched with it: a tehas that used
/// the two words apart failed for another reason.
const LACKS: &str = "the factory lacks";

/// The most of a refusal shown in a reason. The same bound
/// [`crate::backend::first_line`] applies to a command's error — the one line
/// of it this module shows — so a reason the gate logs cannot be longer
/// whatever the factory's tool printed.
const REFUSAL_MAX: usize = 200;

/// The most of standard output the gate reads from one history answer. One
/// cycle line is a few hundred bytes (tehas prints six fields, and a sample
/// line is ~139), and a factory finishes some tens of cycles a day, so the
/// window of 8 days is a few thousand lines, well under a megabyte. 8 MiB is
/// a further order of that, room to spare for one read.
const ANSWER_MAX: usize = 8 << 20;

/// Why a read stopped before it could ask the factory, or before its answer
/// could be kept: the cursor file that is not a cursor, the directory that
/// cannot be made, the command that reached no tehas at all. The factory that
/// has no history to give is not a failure of this kind — it is
/// [`Read::NoHistory`], which the gate prints as a panel with no history rather
/// than as one that broke.
pub struct Unreadable(String);

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the factory's history: {}", self.0)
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
    /// Why a read that is not [`Read::Lines`] did not answer, for the log.
    fn why(&self) -> String {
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

/// The answer's lines under `cycles`, oldest first, the key `industry-mcp
/// history` prints the factory's own sessions under. No such key printed
/// nothing to keep, which is what a factory with no finished cycle answers.
fn lines_of(answer: &Value) -> Result<Vec<Value>, String> {
    match &answer["cycles"] {
        Value::Array(lines) => Ok(lines.clone()),
        Value::Null => Ok(Vec::new()),
        other => Err(format!("cycles {other} is not a list")),
    }
}

/// The features a `tehas api --json` named, or why the command did not give
/// them: the features themselves, no features from an answer that is no object
/// at all, or the reason a command that broke gave. The three are kept apart
/// because a factory that does not name `history` is the common case and its
/// refusal is not a fault, while a command that hung or could not be spawned
/// has to be diagnosable from the one line the gate logs. Read apart from the
/// call, so the answer of the factory's `api` is decided in the same place as
/// the answer of its `history`.
async fn features<B: Backend>(backend: &B, project: &str) -> Api {
    let out = match backend
        .run(project, &["api".to_owned(), "--json".to_owned()])
        .await
    {
        Ok(out) => out,
        Err(e) => return Api::Broken(format!("tehas api: {e}")),
    };
    let Ok(text) = std::str::from_utf8(&out.stdout) else {
        return Api::Broken("tehas api: its answer is not UTF-8".to_owned());
    };
    match factory_api::Api::parse(text.trim()) {
        Ok(api) => Api::Named(api),
        // An answer that is no object at all is not a factory without the
        // feature: the history command is asked and decides for itself. Said
        // as tehas's own words reach industry — one line, bounded, as the
        // backend bounds what it keeps of an answer.
        Err(_) => Api::Silent(format!("tehas api: {}", first_line(&out.stdout))),
    }
}

/// The `tehas history --json --after <cursor>` of one read, as
/// [`factory_api::history_after`] builds it. `api` is what [`features`] made of
/// `api --json`: a factory that does not name the feature is not asked at all,
/// and the reason an `api` that broke or printed no object gave is kept, so the
/// one line the gate logs says the features were unread too rather than
/// leaving it to be inferred.
async fn ask<B: Backend>(backend: &B, project: &str, cursor: &Cursor, api: Api) -> Read {
    if matches!(&api, Api::Named(features) if !features.has(HISTORY)) {
        return Read::NoHistory;
    }
    // The cursor is a Cursor, whose constructor is tehas's own shape rule
    // ([`factory_api::cursor_shaped`]), so a Cursor that is not one cannot be
    // held here; the refusal is kept because the arguments are built by the
    // crate that owns that shape.
    let Some(args) = factory_api::history_after(&cursor.to_string()) else {
        return Read::NoAnswer(format!("{cursor} is not a cursor"));
    };
    let why_api = match &api {
        Api::Named(_) => None,
        Api::Silent(why) | Api::Broken(why) => Some(why.clone()),
    };
    match backend.run(project, &args).await {
        Ok(out) => match (answer_of(&out), why_api) {
            (Read::NoAnswer(why), Some(api)) => Read::NoAnswer(format!("{why}; {api}")),
            (read, _) => read,
        },
        Err(e) => Read::NoAnswer(format!("tehas history: {e}")),
    }
}

/// What `tehas api --json` gave: the features it named, or a reason this could
/// not read them — an answer that is no object at all, or a command that did
/// not run.
enum Api {
    Named(factory_api::Api),
    Silent(String),
    Broken(String),
}

/// What the factory's `tehas history --json` printed. tehas exits 1 when its
/// state is `fail` or its data are stale but still prints the object (as
/// `Output::status` reads it), so exit 0 and 1 count only with an object: an
/// exit 1 that printed none is tehas's own "not yet" and did not answer, since
/// reading it as a refusal would give that exit the same panel as a factory that
/// finished no work. Any other exit is tehas's refusal, and only one that says
/// the words of [`LACKS`] with `HISTORY` in their quoted place — what
/// [`factory_api::Error::Missing`] prints for the feature this reads —
/// is [`Read::NoHistory`]: the gate has already seen the feature named in
/// `api --json`, and a tehas that failed for another reason must not be shown
/// to the panel as a factory that did no work. Anything else that did not
/// answer is [`Read::NoAnswer`]. Either of them prints no lines and exits 1, so
/// the panel is never shown a 0 that was really a factory industry could not
/// read.
pub fn answer_of(out: &crate::backend::Output) -> Read {
    if out.stdout.len() > ANSWER_MAX {
        return Read::NoAnswer("its answer is longer than this reads".to_owned());
    }
    let Ok(text) = std::str::from_utf8(&out.stdout) else {
        return Read::NoAnswer("its answer is not UTF-8".to_owned());
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        // No object at all. A tehas that refused the command says so here, on
        // its error, and that is the one answer the gate must not read as "no
        // lines": a factory whose release has no history is told so. Anything
        // else said nothing, and the read keeps the cursor it had rather than
        // believing it read the history.
        if refuses_history(out, "") {
            return Read::NoHistory;
        }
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

/// A refusal: what tehas said. The answer is searched whole for the phrase a
/// missing command is answered with, since a release may wrap it in a sentence;
/// only one bounded line of it reaches the reason, so a tehas that printed a
/// page still gives the gate one line.
fn refused(out: &crate::backend::Output, text: &str) -> Read {
    if refuses_history(out, text) {
        return Read::NoHistory;
    }
    // What the backend kept of the error, and one bounded line of the answer,
    // each cut to [`REFUSAL_MAX`] characters before they are joined. Both
    // halves are bounded here rather than trusted to the caller: the gate's log
    // is one line per request however much the factory's tool printed, and
    // tehas prints its object even when it refuses, so a refusal can carry a
    // page on standard output.
    let said = {
        let line = one_line(text);
        let error = one_line(&out.stderr);
        match (error.is_empty(), line.is_empty()) {
            (true, true) => String::new(),
            (true, false) => line,
            (false, true) => error,
            (false, false) => format!("{error} {line}"),
        }
    };
    if said.is_empty() {
        return Read::NoAnswer(out.failure());
    }
    Read::NoAnswer(format!("{}: {}", out.failure(), said))
}

/// Whether tehas refused this command because its release does not have it:
/// the phrase [`factory_api::Error::Missing`] prints — `LACKS` with `HISTORY`
/// in its quoted place — anywhere in what it said, on standard error or on
/// standard output. A tehas that used the two words apart failed for another
/// reason and is not shown to the panel as a factory that did no work.
fn refuses_history(out: &crate::backend::Output, text: &str) -> bool {
    let said = format!("{}\n{text}", out.stderr);
    said.contains(LACKS) && said.contains(HISTORY)
}

/// `text` as the first line of it that holds something, cut to
/// [`REFUSAL_MAX`] characters: the rule [`crate::backend::first_line`] applies
/// to a command's error, for text this module composed from two answers rather
/// than one command's bytes. The cut is what a reason costs the log; a wider
/// answer is the module's to read, not the gate's to print.
fn one_line(text: &str) -> String {
    let cut: String = text.chars().take(REFUSAL_MAX).collect();
    cut.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// The cursor of `project`'s lines, or [`Cursor::first`] when the archive has
/// none: the first read of a factory whose history was never brought over,
/// which reads the whole history once from tehas's own start. Read by
/// [`archive::read_cursor_at`], the one reader of a cursor file, so the bound
/// on an operator-edited line is the archive's and not this module's to
/// remember.
fn read_cursor(dir: &Path, project: &str) -> Result<Cursor, Unreadable> {
    archive::read_cursor_at(&lines_cursor_path(dir, project)).map_err(Unreadable)
}

/// Write `project`'s lines cursor through [`archive::write_cursor_at`], which
/// makes the directory, puts it at the archive's mode, and stages the file at
/// mode 600 under a name of this process alone before renaming it. Called only
/// once the lines are in place, which is what keeps a read that died halfway
/// from losing the lines it had already been given.
fn write_cursor(dir: &Path, project: &str, cursor: &Cursor) -> Result<(), Unreadable> {
    archive::write_cursor_at(&archive::history_dir(dir, project), LINES_CURSOR, cursor)
        .map_err(Unreadable)
}

/// The lines of the file kept: those with an `ended` at or after `cutoff`,
/// and those with none. A line with no `ended` has not ended, so 8 days
/// cannot be said to have passed since; dropping it would be a guess that it
/// has, and a cycle interrupted without its line ever closing would vanish.
/// A line whose `ended` is not a time this reads is kept too, so an answer
/// whose shape this does not know stays on disk for a person to read rather
/// than being thrown away by a reader.
fn within_window(lines: &[Value], cutoff: DateTime<Utc>) -> Vec<Value> {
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

/// Append `lines` to `project`'s file, one JSON object a line, and sync the
/// directory: this is the one durability point of a read, since the cursor
/// moves only after it, and the directory's entry for the file is what makes a
/// line that was written a line that is there after a crash. The file is opened
/// appended, so a read that stopped halfway leaves whole lines and the next read
/// starts before them again.
fn append(path: &Path, lines: &[Value]) -> Result<(), Unreadable> {
    let opened = (|| -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            archive::set_mode(parent, archive::HISTORY_DIR_MODE).map_err(io::Error::other)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?;
        for line in lines {
            serde_json::to_writer(&mut file, line)?;
            file.write_all(b"\n")?;
        }
        // The bytes leave this process's buffer; the directory is what makes
        // them the file's contents on disk.
        file.flush()?;
        drop(file);
        sync(&dir_of(path))
    })();
    opened.map_err(|e| Unreadable(format!("{}: {e}", path.display())))
}

/// Read the file's lines, for the window to be applied to what the read added.
/// A line that is not JSON is dropped rather than refused: it is what a person
/// left in the file, or the torn end of a write that died, and the count of
/// them is what tells [`read`] that the file holds more than the window it is
/// about to write back.
fn read_lines(path: &Path) -> Result<(Vec<Value>, usize), Unreadable> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let mut unread = 0;
            let lines = text
                .lines()
                .filter(|line| !line.trim().is_empty())
                .filter_map(|line| {
                    serde_json::from_str(line.trim()).ok().or_else(|| {
                        unread += 1;
                        None
                    })
                })
                .collect();
            Ok((lines, unread))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Vec::new(), 0)),
        Err(e) => Err(Unreadable(format!("{}: {e}", path.display()))),
    }
}

/// Rewrite `path` with exactly `lines`, atomically: a reader of the file sees
/// the old window or the new one. It is a trim, not a durability point — the
/// rename is the atomic step, and the lines were flushed by [`append`] — so it
/// stages the file and renames it without a flush of its own. Its failure is
/// the caller's to answer, and the caller leaves the cursor where it was when
/// this goes wrong, so the lines are read again rather than lost.
fn rewrite(path: &Path, lines: &[Value]) -> Result<(), Unreadable> {
    // Staged beside the file, under a name no other read of this project is
    // using, made new rather than truncated so a name planted by another hand
    // is met with an error and not with its contents replaced.
    let tmp = path.with_file_name(format!(".{}.tmp.{}", file_name(path), std::process::id()));
    let written = (|| -> io::Result<()> {
        let mut file = open_new(&tmp)?;
        for line in lines {
            serde_json::to_writer(&mut file, line)?;
            file.write_all(b"\n")?;
        }
        file.flush()?;
        drop(file);
        match std::fs::rename(&tmp, path) {
            Ok(()) => Ok(()),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                Err(e)
            }
        }
    })();
    written.map_err(|e| Unreadable(format!("{}: {e}", path.display())))
}

/// Open `path` for writing, new only: a name that is already there — a
/// leftover of this process from a run that died before its rename, or a file
/// another hand put there — is met with an error, so this never truncates or
/// follows a file it did not make. A leftover of *this* pid is stale by
/// definition (no second read of the project holds its lock beside this one)
/// and is removed once, then made again; any other answer is the caller's to
/// report.
fn open_new(path: &Path) -> io::Result<File> {
    let open = || {
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(path)
    };
    match open() {
        Ok(file) => Ok(file),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            std::fs::remove_file(path)?;
            open()
        }
        Err(e) => Err(e),
    }
}

/// The directory a file's lines live in, for the sync that makes an append
/// of this process visible after a crash.
fn dir_of(path: &Path) -> PathBuf {
    path.parent()
        .map_or_else(|| Path::new(".").to_owned(), Path::to_owned)
}

/// Flush `path` to the device. An archive on a filesystem that cannot take a
/// sync is answered as any other failure of the write is.
fn sync(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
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
fn answer(lines: &[Value]) -> String {
    json!({ "api": factory_api::API, "lines": lines }).to_string()
}

/// What one read of one factory left: the lines now in the window, or the
/// reason the factory gave none of them. The gate prints the answer for the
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
/// [`ask`] is the conversation with the factory and returns without touching
/// the archive when the factory has nothing to give. What is left is the four
/// filesystem steps, in this order and no other, and this function is where
/// that order lives: the new lines are appended and flushed, then the window is
/// applied to the file, and only then does the cursor move. A failure at any of
/// those leaves the cursor as it was, so the same lines are read again rather
/// than lost — which is why the cursor is never moved past lines this process
/// has not put on disk. `dir` is `[archive] dir`, said to be there by the
/// caller.
pub async fn read<B: Backend>(
    backend: &B,
    project: &str,
    dir: &Path,
    now: DateTime<Utc>,
) -> Result<Kept, Unreadable> {
    let cursor = read_cursor(dir, project)?;
    let path = lines_path(dir, project);
    // What the host already holds is read before anything is asked of the
    // factory: a lines file the host cannot read is no question to take to a
    // factory, and the cursor is left where it was so the refusal misses
    // nothing.
    let on_disk = read_lines(&path)?;
    let api = features(backend, project).await;
    // Asked first so that the answer of `api --json` decides which factory is
    // not asked at all; `ask` holds that decision, the cursor's shape and the
    // log reason for an `api` that broke.
    let fresh = ask(backend, project, &cursor, api).await;
    let (new, next) = match fresh {
        Read::Lines { lines, next } => (lines, next),
        other => return Ok(Kept::None(other.why())),
    };
    // The file is read, trimmed and written back only when something was
    // appended: a read that brought nothing new has dropped nothing out of the
    // window either, so it leaves the file alone and moves only the cursor.
    if new.is_empty() {
        if let Some(next) = next {
            write_cursor(dir, project, &next)?;
        }
        return Ok(Kept::Lines(on_disk.0));
    }
    append(&path, &new)?;
    // The window is applied to the file as it now stands: what it held before,
    // and what this read appended. Anything it held that this does not keep —
    // an old line, a line that is not JSON — is what the rewrite below removes,
    // so the test for it is the count of the lines read against the lines kept,
    // and a read that dropped one line and added one in the same pass still
    // rewrites.
    let mut all = on_disk.0;
    let unread = on_disk.1;
    all.extend(new);
    let window = within_window(&all, now - KEEP);
    if window.len() != all.len() || unread > 0 {
        rewrite(&path, &window)?;
    }
    // The cursor moves last: the lines are on disk, so tehas will not be asked
    // for them again.
    if let Some(next) = next {
        write_cursor(dir, project, &next)?;
    }
    Ok(Kept::Lines(window))
}

/// The lock file of one read of one project, held for the read. It lives in
/// the same history directory as [`crate::archive`]'s lock but is a different
/// lock: each command holds its own, and the two cursors are independent files,
/// so a read of the lines and a run of the export of one project can be open
/// at once. The directory is made first: a factory whose history was never read
/// has no directory yet, and [`crate::lock_as`] will not make one.
pub fn lock(dir: &Path, project: &str) -> Result<File, crate::Locked> {
    let history = archive::history_dir(dir, project);
    std::fs::create_dir_all(&history)
        .map_err(|e| crate::Locked::Failed(format!("{}: {e}", history.display())))?;
    archive::set_mode(&history, archive::HISTORY_DIR_MODE).map_err(crate::Locked::Failed)?;
    crate::lock_as(&history, LOCK)
}
