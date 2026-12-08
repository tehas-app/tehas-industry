//! The gaps in the records: when the writer could not write records it had
//! answered, and a person's account of what they cost. One file,
//! `gaps.jsonl` beside the records, one event a line, each appended whole
//! and synced under a lock: the writer opens a gap with the first record it
//! holds, so a stop or a crash with records held leaves it open, and closes
//! it once every held record is written. `industry usage reconcile` says
//! what it cost. A gap holds the budgets until it is reconciled, unless it
//! closed with nothing lost (issue #2170).

use std::fs::{File, TryLockError};
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{FileExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::records::stamp;

const FILE: &str = "gaps.jsonl";

/// Records held or lost from `from`, when the failure began, to `to`, when
/// every held record was written. No `to` while it is open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Records lost past those held.
    pub lost: u64,
    /// Left open by a gateway that stopped, records held or not, and closed
    /// when it started again: what it lost is not known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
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
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stopped: bool,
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

/// Whether `gap` waits for a person: open, or closed with records lost or
/// not known. One closed with every held record written holds nothing.
fn waits(gap: &Gap) -> bool {
    gap.to.is_none() || gap.lost > 0 || gap.stopped
}

impl Book {
    pub(crate) fn apply(&mut self, event: Event) {
        match event {
            Event::Opened { from, lost } => self.0.push((
                Gap {
                    from,
                    to: None,
                    lost,
                    stopped: false,
                },
                None,
            )),
            Event::Closed {
                from,
                to,
                lost,
                stopped,
            } => match self
                .0
                .iter_mut()
                .rev()
                .find(|(g, _)| g.from == from && g.to.is_none())
            {
                Some((gap, _)) => {
                    gap.to = Some(to);
                    gap.lost = lost;
                    gap.stopped = stopped;
                }
                // The open line could not be written, as on a full disk.
                None => self.0.push((
                    Gap {
                        from,
                        to: Some(to),
                        lost,
                        stopped,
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

    /// The oldest gap that began at `from` waiting to be reconciled, closed
    /// only when `closed`. A reconcile and the line it appends name the
    /// same one, so the file reads back as it was decided.
    fn due(&mut self, from: &str, closed: bool) -> Option<&mut (Gap, Option<u64>)> {
        self.0.iter_mut().find(|(g, done)| {
            g.from == from && done.is_none() && waits(g) && (!closed || g.to.is_some())
        })
    }

    /// The gaps waiting to be reconciled, oldest first.
    pub(crate) fn unreconciled(&self) -> Vec<Gap> {
        self.0
            .iter()
            .filter(|(g, done)| done.is_none() && waits(g))
            .map(|(g, _)| g.clone())
            .collect()
    }
}

fn path(records: &Path) -> PathBuf {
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

/// The gaps file beside `records`, read under its lock. None there is no
/// gap. A lock not won within `wait` is a failure: [`LOCK_WAIT`] for a
/// reader that may block, none for the gateway's writer, which runs on the
/// async runtime and tries again at its next tend.
pub(crate) fn read(records: &Path, wait: Duration) -> Result<Book, String> {
    Ok(read_there(records, wait)?.unwrap_or_default())
}

/// The gaps file beside `records`, read under its lock, or None when there
/// is none.
fn read_there(records: &Path, wait: Duration) -> Result<Option<Book>, String> {
    let path = &path(records);
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let _lock = lock(path, true, wait)?;
    parse(path, &mut file).map(Some)
}

/// Append `events` to `file` in one write and sync it, so a gap outlives the
/// gateway. A last line cut off is ended first, so this one reads.
fn put(file: &mut File, events: &[Event]) -> std::io::Result<()> {
    let mut line = Vec::new();
    let len = file.metadata()?.len();
    if len > 0 {
        let mut last = [0u8];
        file.read_exact_at(&mut last, len - 1)?;
        if last[0] != b'\n' {
            line.push(b'\n');
        }
    }
    for event in events {
        serde_json::to_writer(&mut line, event).map_err(std::io::Error::other)?;
        line.push(b'\n');
    }
    file.write_all(&line)?;
    file.sync_data()
}

/// How long a lock of the gaps file is tried for before it is a failure, so
/// nothing waits on another holder without end.
const LOCK_WAIT: Duration = Duration::from_secs(2);
/// The pause between two tries of the lock.
const LOCK_TRY: Duration = Duration::from_millis(20);

/// The lock file beside the gaps file at `path`: `gaps.jsonl.lock`.
fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

/// The lock beside the gaps file at `path`, taken within `wait`, shared
/// when `shared`. Held until it is dropped. With no `wait` it is tried once
/// and nothing sleeps. It is opened read only and never made: only the
/// gateway makes it, when it starts (`prepare_gaps`), so a reader run as
/// another user, root among them, leaves none the gateway cannot open.
/// None when the lock file is not there: the gateway holds it from its
/// start on, so an absent one is no writer's guard, and the file reads as
/// it stands and is written in one sync without it, making nothing. A lock
/// that is there and held by another is still a failure.
fn lock(path: &Path, shared: bool, wait: Duration) -> Result<Option<File>, String> {
    let at = lock_path(path);
    let file = match File::open(&at) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    let deadline = Instant::now() + wait;
    loop {
        let tried = if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        };
        match tried {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(LOCK_TRY);
            }
            Err(TryLockError::WouldBlock) if wait.is_zero() => {
                return Err(format!("{}: held by another", at.display()));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(format!(
                    "{}: held by another for over {} s",
                    at.display(),
                    wait.as_secs()
                ));
            }
            Err(TryLockError::Error(e)) => return Err(format!("{}: {e}", at.display())),
        }
    }
}

/// Append `event` to the gaps file beside `records`, under its lock. The
/// file is made when the gateway starts (`prepare_gaps`): one gone since is
/// a failure, not made again empty. Only the gateway's writer appends, so
/// the lock is tried once: a line that misses it waits for the next tend.
pub(crate) fn append(records: &Path, event: &Event) -> Result<(), String> {
    let path = &path(records);
    let _lock = lock(path, false, Duration::ZERO)?;
    std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .open(path)
        .and_then(|mut file| put(&mut file, std::slice::from_ref(event)))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Make the gaps file beside `records`, with the mode the umask gives, and
/// its lock file, 0600, where they are missing, so a first gap only
/// appends. The gateway does this before it listens and refuses to start
/// when it cannot. Nothing else makes the lock file.
pub fn prepare_gaps(records: &Path) -> Result<(), String> {
    let path = path(records);
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .map_err(|e| format!("cannot make {}: {e}", path.display()))?;
    let at = lock_path(&path);
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&at)
        .map_err(|e| format!("cannot make {}: {e}", at.display()))?;
    Ok(())
}

/// Gaps, each with the tokens it was reconciled with, if it was.
type Kept = Vec<(Gap, Option<u64>)>;

/// The gaps beside `records` that hold or held a budget, oldest first, each
/// with the tokens a person said it cost, or none while it waits to be
/// reconciled. One closed with nothing lost is not among them. The loop
/// reads them here, not only from `live.json`. None when there is no file:
/// the gateway makes it when it starts, so the reader decides what that
/// means (issue #2211).
pub fn read_gaps(records: &Path) -> Result<Option<Kept>, String> {
    Ok(read_there(records, LOCK_WAIT)?.map(|book| {
        book.0
            .into_iter()
            .filter(|(g, done)| done.is_some() || waits(g))
            .collect()
    }))
}

/// Record that the gap beside `records` that began at `from` cost `tokens`,
/// said by `by` at `at`. Only a closed gap waiting to be reconciled is: one
/// still open is still losing records, and one closed with nothing lost
/// holds nothing. Of gaps that began in the same second, the
/// oldest not yet reconciled is. The file's lock is held from the read to
/// the append, so two at once reconcile it once, and a lock not won within
/// [`LOCK_WAIT`] is a failure.
///
/// `held` is the loop's own copy of the gaps it holds the budgets for. One
/// of them that begins at `from`, where the file has no gap that does, is a
/// gap the file lost or never got: it is written, closed and stopped, with
/// its reconcile, in one write. An open one, the loop's latch, ends at
/// `at`, but not while `untrusted` says why the gateway's records are not
/// trusted now (failing, or `live.json` stale): that gateway may still
/// write the gap itself, and its tokens would count twice. That is
/// [`Refusal::Open`], as for a gap still open (issue #2211).
pub fn reconcile(
    records: &Path,
    from: DateTime<Utc>,
    tokens: u64,
    by: &str,
    at: DateTime<Utc>,
    held: &[Gap],
    untrusted: Option<&str>,
) -> Result<Gap, Refusal> {
    let opened = Opened::within(records, LOCK_WAIT)?;
    opened.reconcile(from, tokens, by, at, held, untrusted)
}

/// The gaps file beside the records, opened for a reconcile, read, and
/// locked until this is dropped. No file when there is none.
struct Opened {
    path: PathBuf,
    file: Option<File>,
    book: Book,
    _lock: Option<File>,
}

impl Opened {
    /// The gaps file beside `records`, its lock won within `wait`: the
    /// gateway's own is [`LOCK_WAIT`]; the tests that load the host widen
    /// it, so a holder slowed by the load is not taken for one that hangs.
    fn within(records: &Path, wait: Duration) -> Result<Opened, Refusal> {
        let path = path(records);
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .append(true)
            .open(&path);
        // Locked from the read to the append: of two at once, the second
        // finds the gap reconciled.
        let (file, book, lock) = match opened {
            Ok(mut file) => {
                let held = lock(&path, false, wait).map_err(Refusal::Failed)?;
                let book = parse(&path, &mut file).map_err(Refusal::Failed)?;
                (Some(file), book, held)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => (None, Book::default(), None),
            Err(e) => return Err(Refusal::Failed(format!("{}: {e}", path.display()))),
        };
        Ok(Opened {
            path,
            file,
            book,
            _lock: lock,
        })
    }

    /// [`reconcile`] on the file as opened.
    fn reconcile(
        self,
        from: DateTime<Utc>,
        tokens: u64,
        by: &str,
        at: DateTime<Utc>,
        held: &[Gap],
        untrusted: Option<&str>,
    ) -> Result<Gap, Refusal> {
        let Opened {
            path,
            mut file,
            mut book,
            _lock,
        } = self;
        let failed = |e: std::io::Error| Refusal::Failed(format!("{}: {e}", path.display()));
        let from = stamp(from);
        let reconciled = |from: &str| Event::Reconciled {
            from: from.to_owned(),
            tokens,
            by: by.to_owned(),
            at: stamp(at),
        };
        if let (Some((gap, _)), Some(file)) = (book.due(&from, true), file.as_mut()) {
            let gap = gap.clone();
            put(file, &[reconciled(&from)]).map_err(failed)?;
            return Ok(gap);
        }
        let known = held.iter().find(|g| g.from == from);
        if let Some(known) = known.filter(|_| !book.0.iter().any(|(g, _)| g.from == from)) {
            if let (None, Some(why)) = (&known.to, untrusted) {
                return Err(Refusal::Open(format!(
                    "{why}: the gap from {from} is not reconciled while the gateway may still \
                     write it; reconcile it once the gateway writes its records again"
                )));
            }
            let Some(file) = file.as_mut() else {
                return Err(Refusal::Failed(format!(
                    "{} is missing: the gateway makes it when it starts; start it, then reconcile again",
                    path.display()
                )));
            };
            let gap = Gap {
                from: from.clone(),
                to: Some(known.to.clone().unwrap_or_else(|| stamp(at))),
                lost: known.lost,
                stopped: known.stopped || known.lost == 0 || known.to.is_none(),
            };
            let closed = Event::Closed {
                from: from.clone(),
                to: gap.to.clone().unwrap_or_default(),
                lost: gap.lost,
                stopped: gap.stopped,
            };
            put(file, &[closed, reconciled(&from)]).map_err(failed)?;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    /// How long a reconcile here waits for the lock: the winner's write and
    /// sync can take longer than [`LOCK_WAIT`] on a loaded host, and a loser
    /// timed out then would not show which of them found the gap.
    const LOADED_WAIT: Duration = Duration::from_secs(30);

    /// Two people reconciling the same gap at once: one does, the other is
    /// told it is no gap to reconcile, and only one account counts (#2170).
    #[test]
    fn two_reconciles_of_one_gap_at_once_count_one() {
        for round in 0..20 {
            let dir = testing::TestDir::new(&format!("gateway-gaps-race-{round}"));
            let path = dir.join("records.jsonl");
            let from = "2026-11-03T10:00:00Z";
            std::fs::write(
                path.with_file_name("gaps.jsonl"),
                format!(
                    "{{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":1}}\n\
                     {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"2026-11-03T10:20:00Z\",\"lost\":4}}\n"
                ),
            )
            .unwrap();
            prepare_gaps(&path).unwrap();
            let start = std::sync::Arc::new(std::sync::Barrier::new(4));
            let runs: Vec<_> = (0..4u64)
                .map(|k| {
                    let (path, start) = (path.clone(), start.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        Opened::within(&path, LOADED_WAIT)?.reconcile(
                            utc(from),
                            100 + k,
                            "ann",
                            utc("2026-11-04T09:00:00Z"),
                            &[],
                            None,
                        )
                    })
                })
                .collect();
            let outcomes: Vec<_> = runs.into_iter().map(|r| r.join().unwrap()).collect();
            let ok = outcomes.iter().filter(|o| o.is_ok()).count();
            assert_eq!(ok, 1, "round {round}: {outcomes:?}");
            assert!(
                outcomes
                    .iter()
                    .all(|o| o.is_ok() || matches!(o, Err(Refusal::NoGap(_)))),
                "round {round}: {outcomes:?}"
            );
            let text = std::fs::read_to_string(path.with_file_name("gaps.jsonl")).unwrap();
            assert_eq!(
                text.lines().filter(|l| l.contains("reconciled")).count(),
                1,
                "round {round}: {text}"
            );
        }
    }
}
