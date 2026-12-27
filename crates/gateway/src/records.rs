//! One record per request, and the totals made from them. A record holds
//! counts, never a prompt or an answer.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

use crate::gaps::{self, Event};
/// The gaps in the records (`gaps.jsonl`), for `Health` and for the readers
/// and the person who reconciles them.
pub use crate::gaps::{Gap, Refusal, prepare_gaps, read_gaps, reconcile};
use crate::usage::Usage;

/// One line of the records file. The fields with `serde(default)` are
/// absent in lines an older gateway wrote. Rotated files keep such lines,
/// and the usage totals are rebuilt from them, so those fields stay
/// optional.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// When the answer's headers arrived, or the failure, for a request with
    /// no answer.
    pub time: DateTime<Utc>,
    /// The factory, millwright or the person whose key it was.
    pub caller: String,
    /// The project a person's call counts toward. Absent for every other
    /// caller, and in lines an older gateway wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The issue the factory's cycle or planning turn works on, from the
    /// `X-Tehas-Issue` header of the request. Kept only for a caller that is
    /// not a person, and absent with no header, with one that does not read
    /// as a number, and in lines an older gateway wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<u64>,
    pub pool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The model server's status, or the gateway's when no server answered:
    /// 502, or 499 when the caller hung up first.
    pub status: u16,
    pub stream: bool,
    #[serde(flatten)]
    pub tokens: Tokens,
    /// When the answer ended or broke off. Absent where it is `time`, and in
    /// lines an older gateway wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<DateTime<Utc>>,
}

impl Record {
    /// The moment the tokens were spent, for a total of use over time.
    pub fn finished(&self) -> DateTime<Utc> {
        self.ended.unwrap_or(self.time)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "usage", rename_all = "lowercase")]
pub enum Tokens {
    /// As the server reported them.
    Counted(Usage),
    /// An answer that should have said and did not, was cut off, or did not
    /// begin in time. Not zero.
    Unknown {
        /// Why the usage could not be read. Absent for an answer that did
        /// not begin in time, and in lines an older gateway wrote.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<Unread>,
    },
    /// No answer to count: a busy answer or an error.
    None,
}

impl Tokens {
    /// Usage unknown, for `reason`.
    pub fn unknown(reason: Unread) -> Self {
        Tokens::Unknown {
            reason: Some(reason),
        }
    }
}

/// Why a request that may have reached a model has no usage in its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unread {
    /// The caller hung up, before the answer's headers or during its body.
    Gone,
    /// A JSON answer longer than the gateway reads on the side for usage.
    /// The caller still got all of it.
    TooBig,
    /// The whole answer came and said no usage.
    NoUsage,
    /// The model server's answer broke off with an error.
    Broken,
}

/// The size past which the records file is rotated. The readers of the raw
/// file stream it, and the gate follows a rotation by the file's inode, so
/// this bounds one file, not what is kept.
pub const ROTATE_BYTES: u64 = 64 * 1024 * 1024;

/// How often a failure that lasts is said again, with the records it lost.
/// A full disk does not clear by itself, so once is not enough, and once per
/// request is too often.
pub const SAY_AGAIN: Duration = Duration::from_secs(600);

/// How often the records held by a failure are tried again while no new one
/// comes. Without it a failure would clear only with the next request, and
/// while the loop holds every budget for it the next request may never come.
pub const TRY_AGAIN: Duration = Duration::from_secs(5);

/// How many records a failure holds, to write once it clears. Past this the
/// oldest is lost and counted.
pub const HELD: usize = 1024;

/// How the records writer is doing, as `live.json` shows it to the gate and
/// the loop: a gateway that has stopped writing its records is told from one
/// that saw no traffic.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    /// When the last record was written. None before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<String>,
    /// The failure while it lasts. None while records are written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failing: Option<String>,
    /// When the failure began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// Records the failure holds, to write once it clears.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub held: u64,
    /// Records lost since the failure began, past [`HELD`]. A lost record's
    /// request was answered, so its tokens are spent and counted nowhere.
    /// Default for a reader of a file that leaves it out.
    #[serde(default)]
    pub lost: u64,
    /// Every gap in the records not yet reconciled, oldest first: records
    /// lost, kept past the failure and a restart until a person says what
    /// they cost.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<Gap>,
    /// When this gateway's writer started. None from an older gateway. A
    /// reader tells by it whether the gateway that saw a failure still runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<String>,
    /// Lines of `gaps.jsonl` noted and not yet written: a stop loses them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unsaved: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// The writer's [`Health`], shared with the task that writes `live.json`.
#[derive(Clone, Debug, Default)]
pub struct Watch(Arc<Mutex<Health>>);

impl Watch {
    pub fn get(&self) -> Health {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, f: impl FnOnce(&mut Health)) {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

/// Append each record as a line of JSON to `path`. Before a line would take
/// the file past `max`, the file is renamed by `rotated_name` and a new one
/// is started, so a line is never split between two files.
///
/// A record that cannot be written is reported on standard error; the request
/// it counts has already been answered. A failed write reopens the file once
/// and tries again. A record that still fails is held, up to [`HELD`], and
/// tried again with the next record or after [`TRY_AGAIN`], so a failure
/// clears once the cause does, with or without traffic. A failure is said
/// when it begins, again every [`SAY_AGAIN`] while it lasts with what it
/// holds and has lost, and the first write that works again says so.
/// `watch` holds the same for `live.json`.
///
/// The first record held opens a gap and the write of the last one held
/// closes it, each a line of `gaps.jsonl` beside `path` (`gaps`): a gap
/// closed with nothing lost holds nothing, and one left open by a stop or a
/// crash is closed at the next start, lost records not known, and waits for
/// a person. The gaps not yet reconciled are read back at the start, and
/// while there are any the file is read again each `retry` to let go of
/// those reconciled.
///
/// A file that cannot be rotated keeps taking records up to twice `max`, and
/// past that a record is held rather than the disk filled.
///
/// The clock and the probe that asks whether a name is taken come in from
/// the caller: `clock` for each wall-clock moment, and `exists` for each name
/// `rotated_name` would give. How often a failure is said again and when held
/// records are tried again still go by the monotonic clock.
pub async fn write(
    path: &Path,
    max: u64,
    records: mpsc::UnboundedReceiver<Record>,
    watch: Watch,
    clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static,
    exists: impl Fn(&Path) -> bool + Send + Sync + 'static,
) {
    write_saying(
        path,
        max,
        records,
        Saying {
            watch,
            again: SAY_AGAIN,
            retry: TRY_AGAIN,
        },
        |what| eprintln!("records: {what}"),
        || {},
        clock,
        exists,
    )
    .await;
}

/// Where the writer tells how it is doing, beside what it says.
pub struct Saying {
    /// Its [`Health`], for `live.json`.
    pub watch: Watch,
    /// How often a failure that lasts is said again: [`SAY_AGAIN`].
    pub again: Duration,
    /// How often held records are tried again with no new one: [`TRY_AGAIN`].
    pub retry: Duration,
}

/// `write`, saying what goes wrong and right through `say`, and calling
/// `handled` once each record has been tried, and once each time held
/// records are tried again with no new one. A test waits on `handled` to
/// know the writer has caught up, rather than on a clock.
#[allow(clippy::too_many_arguments)]
pub async fn write_saying(
    path: &Path,
    max: u64,
    mut records: mpsc::UnboundedReceiver<Record>,
    saying: Saying,
    say: impl FnMut(&str),
    mut handled: impl FnMut(),
    clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static,
    exists: impl Fn(&Path) -> bool + Send + Sync + 'static,
) {
    let mut out = Out {
        path,
        book: gaps::Book::default(),
        gaps_read: false,
        mine: None,
        unread: None,
        unread_said: None,
        unsaved: Vec::new(),
        gaps_said: None,
        max,
        file: None,
        size: 0,
        failing: None,
        since: clock(),
        held: VecDeque::new(),
        lost: 0,
        said: None,
        rotate_said: None,
        again: saying.again,
        watch: saying.watch,
        say,
        clock: Box::new(clock),
        exists: Box::new(exists),
    };
    // `since` is the clock's first moment: the writer's start.
    let started = stamp(out.since);
    out.watch.set(|h| h.started = Some(started));
    out.start_gaps();
    out.reopen().await;
    let mut tended = Instant::now();
    loop {
        // Under steady traffic the wait below never times out: the gaps are
        // tended each `retry` all the same, so one reconciled is let go.
        if !out.idle() && tended.elapsed() >= saying.retry {
            out.tend_gaps();
            tended = Instant::now();
        }
        let next = if out.idle() {
            records.recv().await
        } else {
            match tokio::time::timeout(saying.retry, records.recv()).await {
                Ok(next) => next,
                Err(_) => {
                    out.flush().await;
                    out.tend_gaps();
                    tended = Instant::now();
                    handled();
                    continue;
                }
            }
        };
        let Some(r) = next else { break };
        let mut line = serde_json::to_vec(&r).expect("a record serializes");
        line.push(b'\n');
        if out.held.len() >= HELD {
            out.held.pop_front();
            out.lose();
        }
        out.held.push_back(line);
        out.flush().await;
        handled();
    }
}

/// The records file being written, and what has been said of its failure.
struct Out<'a, S: FnMut(&str)> {
    path: &'a Path,
    /// The gaps as `gaps.jsonl` holds them, with the lines not yet written.
    book: gaps::Book,
    /// Why `gaps.jsonl` did not read when last read, as said.
    unread: Option<String>,
    /// When that was last said.
    unread_said: Option<Instant>,
    /// Whether `gaps.jsonl` has been read since the start. Until it is, it
    /// is read again each `retry`, and nothing is appended to it.
    gaps_read: bool,
    /// When the gap this writer opened began, while it is open. Another
    /// gap open in the file is not its own: a person wrote it, as in a
    /// mend, and it is closed as a start closes one.
    mine: Option<String>,
    /// Lines of `gaps.jsonl` not yet written, oldest first: the disk that
    /// loses records may lose these too.
    unsaved: Vec<Event>,
    /// When a failure to write `gaps.jsonl` was last said.
    gaps_said: Option<Instant>,
    /// The size past which the file is rotated.
    max: u64,
    file: Option<tokio::fs::File>,
    /// The file's size as this writer knows it: what it found plus what it
    /// wrote.
    size: u64,
    /// The failure said last, until a write works again.
    failing: Option<String>,
    /// When the failure began.
    since: DateTime<Utc>,
    /// Records not yet written, oldest first: the one in hand, and those a
    /// failure holds.
    held: VecDeque<Vec<u8>>,
    /// Records lost since the failure began, past [`HELD`].
    lost: u64,
    /// When the failure was last said.
    said: Option<Instant>,
    /// When a rotation that failed was last said. A file that cannot be
    /// rotated is tried each record, and is said once each `again`.
    rotate_said: Option<Instant>,
    again: Duration,
    watch: Watch,
    say: S,
    /// The wall-clock moments, from the caller. How often a failure is said
    /// again still goes by [`Instant`].
    clock: Box<dyn Fn() -> DateTime<Utc> + Send + Sync>,
    /// Whether a path is taken, from the caller: `rotated_name` decides on
    /// it, not on the filesystem itself.
    exists: Box<dyn Fn(&Path) -> bool + Send + Sync>,
}

impl<S: FnMut(&str)> Out<'_, S> {
    async fn reopen(&mut self) {
        let opened = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path)
            .await;
        match opened {
            Ok(f) => {
                self.size = f.metadata().await.map_or(0, |m| m.len());
                self.file = Some(f);
            }
            Err(e) => {
                self.file = None;
                self.fail(&format!("cannot open {}: {e}", self.path.display()));
            }
        }
    }

    async fn append(&mut self, line: &[u8]) -> std::io::Result<()> {
        let Some(file) = self.file.as_mut() else {
            return Err(std::io::Error::other("not open"));
        };
        file.write_all(line).await?;
        // tokio writes a file in the background: flush, or the last records
        // are lost when the gateway stops.
        file.flush().await
    }

    /// Write the held records, oldest first, until one fails. A file that
    /// did not open, with nothing held, is opened again.
    async fn flush(&mut self) {
        if self.file.is_none() && self.held.is_empty() {
            self.reopen().await;
            if self.file.is_some() {
                self.written(false);
            }
            return;
        }
        let mut wrote = false;
        while let Some(line) = self.held.pop_front() {
            match self.put(&line).await {
                Ok(()) => wrote = true,
                Err(e) => {
                    self.held.push_front(line);
                    self.fail(&e);
                    self.open_gap();
                    return;
                }
            }
        }
        if wrote || self.failing.is_some() {
            self.written(wrote);
        }
    }

    /// Write one line, rotating the file first when it would pass its size.
    async fn put(&mut self, line: &[u8]) -> Result<(), String> {
        let len = line.len() as u64;
        if self.size > 0 && self.size.saturating_add(len) > self.max {
            self.rotate().await;
        }
        // A rotation that failed leaves the file growing: past twice its
        // size a record is held, said and counted, and the disk is spared.
        if self.size > 0 && self.size.saturating_add(len) > self.max.saturating_mul(2) {
            return Err(format!(
                "cannot write {}: it is past twice its rotation size and was not rotated",
                self.path.display()
            ));
        }
        let mut done = self.append(line).await;
        if done.is_err() {
            self.reopen().await;
            done = self.append(line).await;
        }
        match done {
            Ok(()) => {
                self.size = self.size.saturating_add(len);
                Ok(())
            }
            Err(e) => Err(format!("cannot write {}: {e}", self.path.display())),
        }
    }

    /// Rename the file and start a new one. A rename that fails keeps the
    /// file, up to the writer's bound, rather than losing a record.
    async fn rotate(&mut self) {
        if let Some(mut f) = self.file.take() {
            let _ = f.flush().await;
        }
        let to = rotated_name(self.path, (self.clock)(), &*self.exists);
        match tokio::fs::rename(self.path, &to).await {
            Ok(()) => self.rotate_said = None,
            Err(e) => {
                if due(self.rotate_said, self.again) {
                    (self.say)(&format!(
                        "cannot rotate {} to {}: {e}",
                        self.path.display(),
                        to.display()
                    ));
                    self.rotate_said = Some(Instant::now());
                }
            }
        }
        self.reopen().await;
    }

    /// Every held record written, `wrote` when any was: a failure that was
    /// said is said to be over.
    fn written(&mut self, wrote: bool) {
        self.close_gap();
        self.save();
        if self.failing.take().is_some() {
            (self.say)(&format!(
                "writing {} again: {} lost since {}",
                self.path.display(),
                records(self.lost),
                stamp(self.since)
            ));
        }
        self.lost = 0;
        self.said = None;
        let now = wrote.then(|| stamp((self.clock)()));
        let gaps = self.gaps();
        self.watch.set(|h| {
            *h = Health {
                written: now.or(h.written.take()),
                gaps,
                started: h.started.take(),
                unsaved: h.unsaved,
                ..Health::default()
            }
        });
    }

    /// Nothing to do until the next record: nothing held, no failure, no
    /// gap waiting and the gaps file read and written.
    fn idle(&self) -> bool {
        self.held.is_empty()
            && self.failing.is_none()
            && self.gaps_read
            && self.unsaved.is_empty()
            && self.book.unreconciled().is_empty()
    }

    /// The gaps waiting to be reconciled, as [`Health`] shows them: the
    /// open one with the records lost so far.
    fn gaps(&self) -> Vec<Gap> {
        let mut gaps = self.book.unreconciled();
        if let Some(open) = gaps.last_mut().filter(|g| g.to.is_none()) {
            open.lost = self.lost;
        }
        gaps
    }

    fn show_gaps(&self) {
        let gaps = self.gaps();
        self.watch.set(|h| h.gaps = gaps);
    }

    /// A line for `gaps.jsonl`, in the book at once and written by `save`.
    fn note(&mut self, event: Event) {
        self.book.apply(event.clone());
        self.unsaved.push(event);
        self.show_unsaved();
    }

    fn show_unsaved(&self) {
        let n = self.unsaved.len() as u64;
        self.watch.set(|h| h.unsaved = n);
    }

    /// The open gap, the writer's own.
    fn open(&self) -> Option<Gap> {
        let mine = self.mine.as_deref()?;
        self.book
            .unreconciled()
            .into_iter()
            .rev()
            .find(|g| g.to.is_none() && g.from == mine)
    }

    /// Read `gaps.jsonl`, made first if it is missing. One left open by a
    /// gateway that stopped is closed now: what it lost after its last line
    /// is not known. A file that does not read is said, and read again each
    /// `retry` until it does; the loop holds the budgets while it does not.
    fn start_gaps(&mut self) {
        let book = match gaps::prepare_gaps(self.path)
            .and_then(|()| gaps::read(self.path, Duration::ZERO))
        {
            Ok(book) => book,
            Err(e) => {
                self.unread(e);
                return;
            }
        };
        self.gaps_read = true;
        self.unread = None;
        let open: Vec<Gap> = book
            .unreconciled()
            .into_iter()
            .filter(|g| g.to.is_none())
            .collect();
        let mut events: Vec<Event> = Vec::new();
        if !open.is_empty() {
            let to = stamp((self.clock)());
            events.extend(open.into_iter().map(|g| Event::Closed {
                from: g.from,
                to: to.clone(),
                lost: g.lost,
                stopped: true,
            }));
        }
        // Lines noted while the file did not read follow those.
        events.append(&mut self.unsaved);
        self.book = book;
        for event in events {
            self.note(event);
        }
        self.save();
        self.show_gaps();
    }

    /// The first record held opens a gap from when the failure began,
    /// written at once: a stop or a crash before it closes leaves it open.
    fn open_gap(&mut self) {
        if self.open().is_some() {
            return;
        }
        let from = stamp(self.since);
        self.mine = Some(from.clone());
        self.note(Event::Opened {
            from,
            lost: self.lost,
        });
        self.save();
        self.show_gaps();
    }

    /// One more record lost, past those held.
    fn lose(&mut self) {
        self.lost = self.lost.saturating_add(1);
        self.open_gap();
        let (gaps, lost) = (self.gaps(), self.lost);
        self.watch.set(|h| {
            h.gaps = gaps;
            h.lost = lost;
        });
    }

    /// Every held record written: the open gap ends now. With nothing lost
    /// it holds nothing.
    fn close_gap(&mut self) {
        let Some(gap) = self.open() else {
            return;
        };
        let to = stamp((self.clock)());
        self.mine = None;
        self.note(Event::Closed {
            from: gap.from,
            to,
            lost: self.lost,
            stopped: false,
        });
    }

    /// Write the lines of `gaps.jsonl` not yet written, oldest first, until
    /// one fails. A failure is said once each `again`. Nothing is written
    /// to a file not yet read.
    fn save(&mut self) {
        if !self.gaps_read {
            return;
        }
        while let Some(event) = self.unsaved.first() {
            if let Err(e) = gaps::append(self.path, event) {
                if due(self.gaps_said, self.again) {
                    (self.say)(&format!("cannot write the gaps: {e}"));
                    self.gaps_said = Some(Instant::now());
                }
                self.show_unsaved();
                return;
            }
            self.unsaved.remove(0);
        }
        self.gaps_said = None;
        self.show_unsaved();
    }

    /// Read `gaps.jsonl` again, or for the first time, with the lines not
    /// yet written on top: a gap a person reconciled since is let go.
    fn tend_gaps(&mut self) {
        if !self.gaps_read {
            self.start_gaps();
            return;
        }
        self.save();
        if self.book.unreconciled().is_empty() {
            return;
        }
        let mut book = match gaps::read(self.path, Duration::ZERO) {
            Ok(book) => book,
            Err(e) => {
                self.unread(e);
                return;
            }
        };
        self.unread = None;
        for event in &self.unsaved {
            book.apply(event.clone());
        }
        self.book = book;
        self.close_others();
        self.show_gaps();
    }

    /// Close every gap open in the file that is not this writer's own, as
    /// a start closes one: a person wrote it while the gateway ran, as in a
    /// mend, and what it lost is not known, so it waits to be reconciled.
    fn close_others(&mut self) {
        let others: Vec<Gap> = self
            .book
            .unreconciled()
            .into_iter()
            .filter(|g| g.to.is_none() && self.mine.as_deref() != Some(g.from.as_str()))
            .collect();
        if others.is_empty() {
            return;
        }
        let to = stamp((self.clock)());
        for g in others {
            self.note(Event::Closed {
                from: g.from,
                to: to.clone(),
                lost: g.lost,
                stopped: true,
            });
        }
        self.save();
    }

    /// `gaps.jsonl` does not read, for `why`: said when the failure begins
    /// or changes, and again each `again` while it lasts. The gaps known
    /// are kept meanwhile.
    fn unread(&mut self, why: String) {
        if self.unread.as_ref() != Some(&why) || due(self.unread_said, self.again) {
            (self.say)(&format!("cannot read the gaps: {why}"));
            self.unread_said = Some(Instant::now());
            self.unread = Some(why);
        }
    }

    /// Say `what` when the failure begins, and again each `again` while it
    /// lasts, with what it holds and has lost.
    fn fail(&mut self, what: &str) {
        if self.failing.is_none() {
            self.since = (self.clock)();
        }
        let held = self.held.len() as u64;
        if self.failing.is_none() || due(self.said, self.again) {
            let since = if held == 0 && self.lost == 0 {
                String::new()
            } else {
                format!(
                    "; {} held and {} lost since {}",
                    records(held),
                    records(self.lost),
                    stamp(self.since)
                )
            };
            (self.say)(&format!("{what}{since}"));
            self.said = Some(Instant::now());
        }
        self.failing = Some(what.to_owned());
        let (since, lost) = (stamp(self.since), self.lost);
        self.watch.set(|h| {
            h.failing = Some(what.to_owned());
            h.since = Some(since);
            h.held = held;
            h.lost = lost;
        });
    }
}

/// Whether something last said at `said` is due to be said again.
fn due(said: Option<Instant>, again: Duration) -> bool {
    said.is_none_or(|at| at.elapsed() >= again)
}

fn records(n: u64) -> String {
    if n == 1 {
        "1 record".to_owned()
    } else {
        format!("{n} records")
    }
}

pub(crate) fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Where a rotated file goes: `records-20261103T120007.123Z.jsonl` beside
/// `records.jsonl`. The stamp is when it was rotated, so names sort by age
/// and a reader can tell which files may hold a given day. A name that is
/// taken moves on a millisecond, which keeps that order. `exists` says
/// whether a name is taken: the caller answers it, so the name is decided
/// without a filesystem here.
pub fn rotated_name(
    path: &Path,
    at: DateTime<Utc>,
    exists: &dyn Fn(&Path) -> bool,
) -> std::path::PathBuf {
    let stem = path
        .file_stem()
        .map_or("records".into(), |s| s.to_string_lossy());
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut at = at;
    loop {
        let to = dir.join(format!("{stem}-{}.jsonl", at.format("%Y%m%dT%H%M%S%.3fZ")));
        if !exists(&to) {
            return to;
        }
        at += chrono::TimeDelta::milliseconds(1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Minute,
    Hour,
    Day,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    /// The minute, the hour or the day, UTC, as `span_at` names it.
    pub at: String,
    pub caller: String,
    pub pool: String,
    pub model: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub requests: u64,
    /// Requests whose usage could not be read.
    pub unknown: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// Requests with a speed: streamed, counted, with output and an end
    /// after the headers.
    pub timed: u64,
    /// The speeds of those requests added up, each its output tokens per
    /// second from the answer's headers to its end, in thousandths. Kept per
    /// request so a mean of requests can be told apart from tokens over time.
    pub rate_sum: u64,
}

impl Record {
    /// This request's output tokens per second, in thousandths, from the
    /// answer's headers to its end. Only a streamed answer has one: a whole
    /// answer's headers come with its end, so its time says nothing.
    pub fn rate(&self) -> Option<u64> {
        let Tokens::Counted(u) = self.tokens else {
            return None;
        };
        let ms = (self.ended? - self.time).num_milliseconds();
        if !self.stream || u.output == 0 || ms <= 0 {
            return None;
        }
        let ms = u64::try_from(ms).ok()?;
        Some(u.output.saturating_mul(1_000_000) / ms)
    }
}

/// The span `when` falls in, as `totals` names it: the minute
/// (`2026-10-17T13:05`), the hour (`2026-10-17T13`) or the day
/// (`2026-10-17`). The one source of the key that `Key::at` holds, so a
/// reader that picks out one span asks rather than slicing the stamp itself.
pub fn span_at(when: &DateTime<Utc>, span: Span) -> String {
    let stamp = when.to_rfc3339_opts(SecondsFormat::Secs, true);
    match span {
        Span::Minute => &stamp[..16],
        Span::Hour => &stamp[..13],
        Span::Day => &stamp[..10],
    }
    .to_owned()
}

/// Totals per minute, hour or day, caller, pool and model.
pub fn totals<'a>(
    records: impl IntoIterator<Item = &'a Record>,
    span: Span,
) -> BTreeMap<Key, Total> {
    let mut out: BTreeMap<Key, Total> = BTreeMap::new();
    for r in records {
        let at = span_at(&r.time, span);
        let t = out
            .entry(Key {
                at,
                caller: r.caller.clone(),
                pool: r.pool.clone(),
                model: r.model.clone().unwrap_or_default(),
            })
            .or_default();
        t.requests += 1;
        match r.tokens {
            Tokens::Counted(u) => {
                t.input += u.input;
                t.output += u.output;
                t.cached += u.cached.unwrap_or(0);
            }
            Tokens::Unknown { .. } => t.unknown += 1,
            Tokens::None => {}
        }
        if let Some(rate) = r.rate() {
            t.timed += 1;
            t.rate_sum = t.rate_sum.saturating_add(rate);
        }
    }
    out
}
