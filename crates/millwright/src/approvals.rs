//! One approval digest a pass (issue #407): the first few issues that wait
//! for the owner's `tehas:ready`, in the order the queue would start them,
//! each with its link, in one message instead of one ask an issue.
//!
//! [`read`] reads GitHub, through tehas's ports as the operator (I4 slice
//! 16): the issues' blueprints (`Blueprints::several`) for the title, the
//! link, whether it is open and when its body was last edited, and their
//! tickets (`Tickets::several`) for the marks. [`digest`] decides, with no
//! network, clock or files (rule 4). The record of what the last digest
//! listed is a file the verb keeps: [`parse_record`] reads it and
//! [`Digest::record`] is what it becomes.
//!
//! The millwright never applies the label itself: the digest asks, and the
//! owner approves on GitHub.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::num::NonZeroU64;
use std::path::Path;
use std::sync::Arc;

use tehas_ports::{Act, BlueprintNo, Depth, Mark, Site, TicketKey};

use crate::pulls::iso;
use crate::site::{self, OPERATOR, Said};

/// The most issues one digest lists. Enough for the owner to clear in one
/// sitting; the rest wait for the next pass in the same order.
pub const SHOWN_MAX: usize = 5;

/// The most issues one read asks GitHub about. The queue's view can be
/// minutes old, so some of the first may already carry the label or be
/// closed; this many is more than a digest skips in practice, and one query.
pub const READ_MAX: usize = 30;

/// The marks that approve an issue as it is (`tehas:ready` and
/// `tehas:refine`). One of them on the issue means the owner already
/// answered, so it is not asked again.
pub const APPROVED: [Mark; 2] = [Mark::Act(Act::Approve), Mark::Act(Act::Refine)];

/// What the record keeps for an issue that was never edited.
pub const NEVER_EDITED: &str = "-";

/// An issue the queue says waits for approval, as GitHub has it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub open: bool,
    pub marks: Vec<Mark>,
    /// When its body was last edited, as GitHub says, to the second, or
    /// [`NEVER_EDITED`]. It stands for the body: an approval covers the body
    /// as it was, so an edit makes it another question.
    pub edited: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Ask the owner to approve it.
    Approve,
    /// A digest listed it before and its body changed since. It is not asked
    /// for approval in this digest: the millwright reads it again first.
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    pub number: u64,
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Digest {
    /// At most [`SHOWN_MAX`], in queue order.
    pub rows: Vec<Row>,
    /// How many still wait in all, those shown among them.
    pub waiting: usize,
    /// What the next digest compares with: each issue that still waits, by
    /// the body it had when a digest last listed it.
    pub record: BTreeMap<u64, String>,
}

impl Digest {
    /// The digest as the verb prints it, one line a row, then the count.
    pub fn lines(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .rows
            .iter()
            .map(|r| {
                let word = match r.kind {
                    Kind::Approve => "approve",
                    Kind::Changed => "changed",
                };
                format!("{word} #{} {} {}", r.number, r.url, one_line(&r.title))
            })
            .collect();
        out.push(format!(
            "waiting {} shown {}",
            self.waiting,
            self.rows.len()
        ));
        out
    }

    /// The record in the file's form: `<issue> <edited>` a line, by issue.
    pub fn record_text(&self) -> String {
        self.record
            .iter()
            .map(|(n, e)| format!("{n} {e}\n"))
            .collect()
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The digest of `waiting`, in the queue's order, against `asked`, the
/// record the last digest left. An issue closed or already approved is
/// left out; one whose body changed since a digest listed it is a
/// [`Kind::Changed`] row. Both kinds count toward [`SHOWN_MAX`], so the
/// message never names more than that.
///
/// `unread` are the issues the queue lists after the ones read (past
/// [`READ_MAX`]): counted as waiting, and kept in the record as they were.
///
/// The record keeps every issue that still waits. A listed issue takes its
/// body now; one not reached keeps the body it was last listed with, so a
/// change made while it waited further down is still seen when it comes up.
pub fn digest(waiting: &[Waiting], unread: &[u64], asked: &BTreeMap<u64, String>) -> Digest {
    let mut rows = Vec::new();
    let mut record = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for w in waiting {
        let approved = w.marks.iter().any(|m| APPROVED.contains(m));
        if !w.open || approved || !seen.insert(w.number) {
            continue;
        }
        let before = asked.get(&w.number);
        if rows.len() < SHOWN_MAX {
            let kind = match before {
                Some(e) if *e != w.edited => Kind::Changed,
                _ => Kind::Approve,
            };
            rows.push(Row {
                kind,
                number: w.number,
                url: w.url.clone(),
                title: w.title.clone(),
            });
            record.insert(w.number, w.edited.clone());
        } else if let Some(e) = before {
            record.insert(w.number, e.clone());
        }
    }
    for &n in unread {
        if seen.insert(n)
            && let Some(e) = asked.get(&n)
        {
            record.insert(n, e.clone());
        }
    }
    Digest {
        rows,
        waiting: seen.len(),
        record,
    }
}

/// The record file's text: `<issue> <edited>` a line. An empty text is no
/// record, which is the first pass. A line that does not read is an error,
/// never skipped: a record half read would ask again for a changed body.
pub fn parse_record(text: &str) -> Result<BTreeMap<u64, String>, String> {
    let mut out = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        let bad = || format!("line {}: not <issue> <edited>: {line:?}", i + 1);
        let mut parts = line.split(' ');
        let (Some(n), Some(e), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(bad());
        };
        let n: u64 = n.parse().ok().filter(|n| *n > 0).ok_or_else(bad)?;
        if e.is_empty() || e.chars().any(char::is_whitespace) {
            return Err(bad());
        }
        if out.insert(n, e.to_owned()).is_some() {
            return Err(format!("line {}: issue {n} twice", i + 1));
        }
    }
    Ok(out)
}

/// Why `industry-millwright approvals` stopped, each with its exit code
/// ([`Stop::code`]).
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// The record at its path did not read or could not be written: 78.
    Record(String, String),
    /// The queue on standard input did not read: 3.
    Queue(String),
    /// GitHub was not read: 2.
    NotRead(String),
}

impl Stop {
    pub fn code(&self) -> u8 {
        match self {
            Stop::Record(..) => 78,
            Stop::Queue(_) => 3,
            Stop::NotRead(_) => 2,
        }
    }
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::Record(path, why) => write!(f, "{path}: {why}"),
            Stop::Queue(why) => write!(f, "the queue did not read: {why}"),
            Stop::NotRead(why) => write!(f, "GitHub not read: {why}"),
        }
    }
}

/// The verb: the record at `record`, the queue read from `input` (the
/// answer of `industry-workshop queue`), the waiting issues read by
/// `read` (none asked when none waits), and the digest's lines to print.
/// The record is written before the lines are given: a digest the record
/// does not hold would be asked again as if new.
pub fn verb(
    record: &Path,
    input: &mut dyn Read,
    read: impl FnOnce(&[u64]) -> Result<Vec<Waiting>, String>,
) -> Result<Vec<String>, Stop> {
    let shown = record.display().to_string();
    // A record that does not read stops the verb before it reads anything:
    // asking without it would ask again for a body that changed (rule 2).
    let asked = match std::fs::read_to_string(record) {
        Ok(text) => parse_record(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e.to_string()),
    }
    .map_err(|why| Stop::Record(shown.clone(), why))?;
    let mut text = String::new();
    let (order, view) = input
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())
        .and_then(|_| queue_of(&text))
        .map_err(Stop::Queue)?;
    let awaiting = queue::awaiting(&order, &view);
    let (numbers, unread) = split(&awaiting);
    let waiting = if numbers.is_empty() {
        Vec::new()
    } else {
        read(numbers).map_err(Stop::NotRead)?
    };
    let digest = digest(&waiting, unread, &asked);
    write_record(record, &digest.record_text()).map_err(|why| Stop::Record(shown, why))?;
    Ok(digest.lines())
}

/// The queue's order and view out of `industry-workshop queue`'s answer.
fn queue_of(text: &str) -> Result<(queue::Order, queue::View), String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let order = serde_json::from_value(v["order"].clone()).map_err(|e| format!("order: {e}"))?;
    // Null before the workshop's first read of GitHub: nothing is known yet,
    // which is not the same as nothing waiting.
    let view = serde_json::from_value(v["view"].clone()).map_err(|e| format!("view: {e}"))?;
    Ok((order, view))
}

/// Replaces `path` whole, through a file beside it, so a reader never sees
/// half a record.
fn write_record(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    settings::write_atomic(path, text.as_bytes(), 0o666).map_err(|e| e.to_string())
}

/// The issues to read, in queue order, at most [`READ_MAX`], and the rest.
pub fn split(awaiting: &[u64]) -> (&[u64], &[u64]) {
    awaiting.split_at(awaiting.len().min(READ_MAX))
}

/// The issues `numbers` as GitHub has them now, in their order. An issue
/// the answer does not carry, or that does not read, fails the read: one
/// left out would move every issue after it up the digest on a guess.
pub async fn read(
    site: &Arc<dyn Site>,
    said: &Said,
    numbers: &[u64],
) -> Result<Vec<Waiting>, String> {
    let nos: Vec<BlueprintNo> = numbers
        .iter()
        .map(|&n| BlueprintNo::new(n).ok_or_else(|| format!("{n} is no issue number")))
        .collect::<Result<_, _>>()?;
    let keys: Vec<TicketKey> = numbers
        .iter()
        .filter_map(|&n| NonZeroU64::new(n).map(TicketKey::Number))
        .collect();
    let (blueprints, tickets) = site::pass(site, said, move |h| {
        let mut reports = Vec::new();
        let got = (|| {
            let mut b = h.blueprints(&OPERATOR)?;
            let blueprints = b.several(&nos, Depth::Cut { notes: 0 });
            reports.extend(b.take_reports());
            let mut t = h.tickets(&OPERATOR)?;
            let tickets = t.several(&keys);
            reports.extend(t.take_reports());
            Ok((blueprints, tickets))
        })();
        (got, reports)
    })
    .await
    .map_err(|o| site::failed("the waiting issues", &o))?;
    numbers
        .iter()
        .map(|&n| {
            let b = blueprints
                .iter()
                .find(|(no, _)| no.get() == n)
                .ok_or_else(|| format!("issue {n} is not in the answer"))?
                .1
                .as_ref()
                .map_err(|o| site::failed(&format!("issue {n}"), o))?;
            let t = tickets
                .iter()
                .find(|(k, _)| k.same_item().is_some_and(|no| no.get() == n))
                .ok_or_else(|| format!("issue {n} is not in the answer"))?
                .1
                .as_ref()
                .map_err(|o| site::failed(&format!("issue {n}"), o))?;
            Ok(Waiting {
                number: n,
                title: b.title.clone(),
                url: b.link.as_str().to_owned(),
                open: b.open,
                marks: t.marks.clone(),
                edited: b
                    .edited
                    .map_or_else(|| NEVER_EDITED.to_owned(), |at| iso(at.secs())),
            })
        })
        .collect()
}
