//! The gaps in the records: when the writer lost records it could not hold,
//! and a person's account of what they cost. One file, `gaps.jsonl` beside
//! the records, one event a line, each appended whole and synced under a
//! lock: the writer opens a gap with the first record lost and closes it when writing works again,
//! and `industry usage reconcile` says what it cost. A gap holds the budgets
//! until it is reconciled (issue #2170).

use std::fs::File;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::FileExt as _;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::records::stamp;

const FILE: &str = "gaps.jsonl";

/// Records lost from `from`, when the failure that lost them began, to `to`,
/// when writing worked again. No `to` while it is open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub lost: u64,
}

/// Why a gap was not reconciled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No gap that is not yet reconciled begins then.
    NoGap(String),
    /// The gap that begins then is still open: the gateway is still losing
    /// records. It can be reconciled once it closes.
    Open(String),
    /// The file could not be read or written.
    Failed(String),
}

/// One line of the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
pub(crate) enum Event {
    Opened {
        from: String,
        lost: u64,
    },
    Closed {
        from: String,
        to: String,
        lost: u64,
    },
    Reconciled {
        from: String,
        tokens: u64,
        by: String,
        at: String,
    },
}

/// What the file says: every gap in order, with the tokens of those
/// reconciled. Two gaps may begin in the same second; each is kept, as a
/// gap dropped would leave its lost records counted nowhere.
#[derive(Debug, Default)]
pub(crate) struct Book(Vec<(Gap, Option<u64>)>);

impl Book {
    fn apply(&mut self, event: Event) {
        match event {
            Event::Opened { from, lost } => self.0.push((
                Gap {
                    from,
                    to: None,
                    lost,
                },
                None,
            )),
            Event::Closed { from, to, lost } => match self
                .0
                .iter_mut()
                .rev()
                .find(|(g, _)| g.from == from && g.to.is_none())
            {
                Some((gap, _)) => {
                    gap.to = Some(to);
                    gap.lost = lost;
                }
                // The open line could not be written, as on a full disk.
                None => self.0.push((
                    Gap {
                        from,
                        to: Some(to),
                        lost,
                    },
                    None,
                )),
            },
            Event::Reconciled { from, tokens, .. } => {
                if let Some((_, done)) = self.due(&from, true) {
                    *done = Some(tokens);
                }
            }
        }
    }

    /// The oldest gap that began at `from` not yet reconciled, closed only
    /// when `closed`. A reconcile and the line it appends name the same
    /// one, so the file reads back as it was decided.
    fn due(&mut self, from: &str, closed: bool) -> Option<&mut (Gap, Option<u64>)> {
        self.0
            .iter_mut()
            .find(|(g, done)| g.from == from && done.is_none() && (!closed || g.to.is_some()))
    }

    /// Whether the gap that began at `from` is reconciled.
    pub(crate) fn reconciled(&self, from: &str) -> bool {
        self.0
            .iter()
            .any(|(g, done)| g.from == from && done.is_some())
    }

    pub(crate) fn unreconciled(&self) -> Vec<Gap> {
        self.0
            .iter()
            .filter(|(_, done)| done.is_none())
            .map(|(g, _)| g.clone())
            .collect()
    }
}

pub(crate) fn path(records: &Path) -> PathBuf {
    records.with_file_name(FILE)
}

/// The lines of `file`. Appends are whole lines: a last line with no
/// newline was cut off, and what it said is not known, so it does not read.
fn parse(path: &Path, file: &mut File) -> Result<Book, String> {
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut book = Book::default();
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if !line.ends_with('\n') {
            return Err(format!(
                "{} line {}: cut off, with no newline",
                path.display(),
                n + 1
            ));
        }
        let event = serde_json::from_str(line)
            .map_err(|e| format!("{} line {}: {e}", path.display(), n + 1))?;
        book.apply(event);
    }
    Ok(book)
}

/// The file at `path`. None there is no gap.
pub(crate) fn read(path: &Path) -> Result<Book, String> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Book::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    file.lock_shared()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    parse(path, &mut file)
}

/// Append `event` to `file` in one write and sync it, so a gap outlives the
/// gateway. A last line cut off is ended first, so this one reads.
fn put(file: &mut File, event: &Event) -> std::io::Result<()> {
    let mut line = Vec::new();
    let len = file.metadata()?.len();
    if len > 0 {
        let mut last = [0u8];
        file.read_exact_at(&mut last, len - 1)?;
        if last[0] != b'\n' {
            line.push(b'\n');
        }
    }
    serde_json::to_writer(&mut line, event).map_err(std::io::Error::other)?;
    line.push(b'\n');
    file.write_all(&line)?;
    file.sync_data()
}

/// The file at `path`, locked against every other reader and writer until
/// it is dropped.
fn open_locked(path: &Path, create: bool) -> std::io::Result<File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(create)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

/// Append `event` to the file at `path`.
pub(crate) fn append(path: &Path, event: &Event) -> std::io::Result<()> {
    put(&mut open_locked(path, true)?, event)
}

/// The reconciled gaps beside `records`, each with the tokens a person said
/// it cost.
pub fn reconciled(records: &Path) -> Result<Vec<(Gap, u64)>, String> {
    Ok(read(&path(records))?
        .0
        .into_iter()
        .filter_map(|(g, done)| Some((g, done?)))
        .collect())
}

/// Record that the gap beside `records` that began at `from` cost `tokens`,
/// said by `by` at `at`. Only a closed gap not yet reconciled is: one still
/// open is still losing records. Of gaps that began in the same second, the
/// oldest not yet reconciled is. The file is locked from the read to the
/// append, so two at once reconcile it once.
pub fn reconcile(
    records: &Path,
    from: DateTime<Utc>,
    tokens: u64,
    by: &str,
    at: DateTime<Utc>,
) -> Result<Gap, Refusal> {
    let path = path(records);
    let failed = |e: std::io::Error| Refusal::Failed(format!("{}: {e}", path.display()));
    // Locked from the read to the append: of two at once, the second finds
    // the gap reconciled.
    let (file, mut book) = match open_locked(&path, false) {
        Ok(mut file) => {
            let book = parse(&path, &mut file).map_err(Refusal::Failed)?;
            (Some(file), book)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => (None, Book::default()),
        Err(e) => return Err(failed(e)),
    };
    let from = stamp(from);
    if let (Some((gap, _)), Some(mut file)) = (book.due(&from, true), file) {
        let gap = gap.clone();
        put(
            &mut file,
            &Event::Reconciled {
                from,
                tokens,
                by: by.to_owned(),
                at: stamp(at),
            },
        )
        .map_err(failed)?;
        return Ok(gap);
    }
    if book.due(&from, false).is_some() {
        return Err(Refusal::Open(format!(
            "the gap from {from} is still open: reconcile it once the gateway writes its records again"
        )));
    }
    let waiting: Vec<String> = book.unreconciled().into_iter().map(|g| g.from).collect();
    Err(Refusal::NoGap(if waiting.is_empty() {
        format!("no gap in the records begins at {from}: none is waiting")
    } else {
        format!(
            "no gap in the records begins at {from}: those waiting begin at {}",
            waiting.join(", ")
        )
    }))
}
