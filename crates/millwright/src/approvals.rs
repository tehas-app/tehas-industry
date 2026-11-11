//! One approval digest a pass (issue #407): the first few issues that wait
//! for the owner's `tehas:ready`, in the order the queue would start them,
//! each with its link, in one message instead of one ask an issue.
//!
//! [`query`] and [`waiting`] read GitHub; [`digest`] decides, with no
//! network, clock or files (rule 4). The record of what the last digest
//! listed is a file the verb keeps: [`parse_record`] reads it and
//! [`Digest::record`] is what it becomes.
//!
//! The millwright never applies the label itself: the digest asks, and the
//! owner approves on GitHub.

use std::collections::{BTreeMap, BTreeSet};

use queue::ticket::label;
use serde_json::Value;

/// The most issues one digest lists. Enough for the owner to clear in one
/// sitting; the rest wait for the next pass in the same order.
pub const SHOWN_MAX: usize = 5;

/// The most issues one read asks GitHub about. The queue's view can be
/// minutes old, so some of the first may already carry the label or be
/// closed; this many is more than a digest skips in practice, and one query.
pub const READ_MAX: usize = 30;

/// The labels that approve an issue as it is. One of them on the issue means
/// the owner already answered, so it is not asked again.
pub const APPROVED: [&str; 2] = [label::READY, label::REFINE];

/// What the record keeps for an issue that was never edited.
pub const NEVER_EDITED: &str = "-";

/// An issue the queue says waits for approval, as GitHub has it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub open: bool,
    pub labels: Vec<String>,
    /// When its body was last edited, as GitHub says (`lastEditedAt`), or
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
        let approved = w.labels.iter().any(|l| APPROVED.contains(&l.as_str()));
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

/// The issues to read, in queue order, at most [`READ_MAX`], and the rest.
pub fn split(awaiting: &[u64]) -> (&[u64], &[u64]) {
    awaiting.split_at(awaiting.len().min(READ_MAX))
}

/// One GraphQL query for `numbers`, each issue under its own alias.
pub fn query(numbers: &[u64]) -> String {
    let issues: String = numbers
        .iter()
        .map(|n| {
            format!(
                "    i{n}: issue(number: {n}) {{ number title url state lastEditedAt labels(first: 100) {{ nodes {{ name }} }} }}\n"
            )
        })
        .collect();
    format!(
        "query($owner: String!, $name: String!) {{\n  repository(owner: $owner, name: $name) {{\n{issues}  }}\n}}\n"
    )
}

/// GitHub's answer to [`query`], in the order of `numbers`. An issue the
/// answer does not carry is an error: one left out would move every issue
/// after it up the digest on a guess.
pub fn waiting(answer: &Value, numbers: &[u64]) -> Result<Vec<Waiting>, String> {
    let repo = &answer["data"]["repository"];
    numbers
        .iter()
        .map(|&n| {
            let i = &repo[format!("i{n}")];
            if i["number"].as_u64() != Some(n) {
                return Err(format!("issue {n} is not in the answer"));
            }
            let text = |k: &str| i[k].as_str().map(str::to_owned);
            let labels = i["labels"]["nodes"]
                .as_array()
                .ok_or_else(|| format!("issue {n}: no labels in the answer"))?
                .iter()
                .filter_map(|l| l["name"].as_str().map(str::to_owned))
                .collect();
            let edited = match &i["lastEditedAt"] {
                Value::Null => NEVER_EDITED.to_owned(),
                Value::String(s) if !s.is_empty() && !s.contains(char::is_whitespace) => s.clone(),
                _ => return Err(format!("issue {n}: lastEditedAt does not read")),
            };
            Ok(Waiting {
                number: n,
                title: text("title").unwrap_or_default(),
                url: text("url").ok_or_else(|| format!("issue {n}: no url"))?,
                open: text("state").as_deref() == Some("OPEN"),
                labels,
                edited,
            })
        })
        .collect()
}
