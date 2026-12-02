//! The gaps in the records: when the writer lost records it could not hold,
//! and a person's account of what they cost. One file, `gaps.jsonl` beside
//! the records, one event a line, each appended and synced: the writer opens
//! a gap with the first record lost and closes it when writing works again,
//! and `industry usage reconcile` says what it cost. A gap holds the budgets
//! until it is reconciled (issue #2170).

use std::io::{ErrorKind, Write as _};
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
/// reconciled.
#[derive(Debug, Default)]
pub(crate) struct Book(Vec<(Gap, Option<u64>)>);

impl Book {
    fn apply(&mut self, event: Event) {
        match event {
            Event::Opened { from, lost } => {
                if self.find(&from).is_none() {
                    self.0.push((
                        Gap {
                            from,
                            to: None,
                            lost,
                        },
                        None,
                    ));
                }
            }
            Event::Closed { from, to, lost } => match self.find(&from) {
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
                if let Some((_, done @ None)) = self.find(&from) {
                    *done = Some(tokens);
                }
            }
        }
    }

    fn find(&mut self, from: &str) -> Option<&mut (Gap, Option<u64>)> {
        self.0.iter_mut().find(|(g, _)| g.from == from)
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

/// The file at `path`. None there is no gap. A last line with no newline is
/// an append in flight, left for the next read.
pub(crate) fn read(path: &Path) -> Result<Book, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Book::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut book = Book::default();
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if !line.ends_with('\n') {
            break;
        }
        let event = serde_json::from_str(line)
            .map_err(|e| format!("{} line {}: {e}", path.display(), n + 1))?;
        book.apply(event);
    }
    Ok(book)
}

/// Append `event` to the file at `path` and sync it, so a gap outlives the
/// gateway.
pub(crate) fn append(path: &Path, event: &Event) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(event).map_err(std::io::Error::other)?;
    line.push(b'\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(&line)?;
    file.sync_data()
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
/// open is still losing records.
pub fn reconcile(
    records: &Path,
    from: DateTime<Utc>,
    tokens: u64,
    by: &str,
    at: DateTime<Utc>,
) -> Result<Gap, Refusal> {
    let path = path(records);
    let mut book = read(&path).map_err(Refusal::Failed)?;
    let from = stamp(from);
    let open = book.unreconciled();
    let Some((gap, _)) = book.find(&from).filter(|(_, done)| done.is_none()) else {
        let begin: Vec<&str> = open.iter().map(|g| g.from.as_str()).collect();
        return Err(Refusal::NoGap(if begin.is_empty() {
            format!("no gap in the records begins at {from}: none is waiting")
        } else {
            format!(
                "no gap in the records begins at {from}: those waiting begin at {}",
                begin.join(", ")
            )
        }));
    };
    if gap.to.is_none() {
        return Err(Refusal::Open(format!(
            "the gap from {from} is still open: reconcile it once the gateway writes its records again"
        )));
    }
    let gap = gap.clone();
    append(
        &path,
        &Event::Reconciled {
            from,
            tokens,
            by: by.to_owned(),
            at: stamp(at),
        },
    )
    .map_err(|e| Refusal::Failed(format!("{}: {e}", path.display())))?;
    Ok(gap)
}
