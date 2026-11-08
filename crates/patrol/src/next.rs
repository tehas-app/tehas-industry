//! Which target to patrol next (spec, "The record a patrol keeps"). Pure:
//! the targets, their records, the copy's index and the lockfile hashes
//! are read outside and passed in. No network, clock or files.
//!
//! A target is due when it was never patrolled, when its lockfiles at its
//! newest tag differ from the record (one changed, added or removed), when
//! they could not be read, or when the copy has an advisory new or changed
//! since the record's copy that names one of its packages. Never patrolled
//! comes first, then the most such advisories, then the name.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::copy::Advisory;
use crate::record::Record;

/// A target that passed `targets::check`, and its lockfiles now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    /// A sha256 per lockfile at its newest tag, by path. None when they
    /// could not be read: then it counts as changed.
    pub lockfiles: Option<BTreeMap<String, String>>,
}

/// How a due target's lockfiles compare with its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lockfiles {
    Same,
    Changed,
    Unread,
}

/// The target to patrol next, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    pub target: String,
    pub never_patrolled: bool,
    pub lockfiles: Lockfiles,
    /// The advisories new or changed since its last patrol that name one
    /// of its packages, by id.
    pub advisories: Vec<String>,
}

impl Due {
    /// Why it is due, in a line.
    pub fn why(&self) -> String {
        if self.never_patrolled {
            return "never patrolled".to_owned();
        }
        let mut parts = Vec::new();
        match self.lockfiles {
            Lockfiles::Same => {}
            Lockfiles::Changed => parts.push("its lockfiles changed".to_owned()),
            Lockfiles::Unread => parts.push("its lockfiles were not read".to_owned()),
        }
        if !self.advisories.is_empty() {
            parts.push(format!(
                "{} advisories new or changed name its packages ({})",
                self.advisories.len(),
                self.advisories.join(", ")
            ));
        }
        format!("{} since its last patrol", parts.join("; "))
    }
}

/// The advisories in `index` that name a package of `record` and are new
/// or changed since its copy. One whose modified time does not read counts
/// as changed.
pub fn new_advisories(record: &Record, index: &BTreeMap<String, Advisory>) -> Vec<String> {
    index
        .iter()
        .filter(|(_, a)| a.packages.iter().any(|p| record.packages.contains(p)))
        .filter(|(_, a)| {
            chrono::DateTime::parse_from_rfc3339(&a.modified)
                .map_or(true, |m| m.timestamp() > record.copy_synced_at)
        })
        .map(|(id, _)| id.clone())
        .collect()
}

/// Whether `target` is due, and why. None when it is not.
pub fn check(
    target: &Target,
    record: Option<&Record>,
    index: &BTreeMap<String, Advisory>,
) -> Option<Due> {
    let Some(r) = record else {
        return Some(Due {
            target: target.name.clone(),
            never_patrolled: true,
            lockfiles: Lockfiles::Unread,
            advisories: Vec::new(),
        });
    };
    // A lockfile the scanner does not read is in the record by name only,
    // so its contents are not compared; one newly found still counts.
    let lockfiles = match &target.lockfiles {
        None => Lockfiles::Unread,
        Some(now) => {
            let read: BTreeMap<&String, &String> = now
                .iter()
                .filter(|(p, _)| !r.not_covered.contains(*p))
                .collect();
            let recorded: BTreeMap<&String, &String> = r.lockfiles.iter().collect();
            if read == recorded {
                Lockfiles::Same
            } else {
                Lockfiles::Changed
            }
        }
    };
    let advisories = new_advisories(r, index);
    (lockfiles != Lockfiles::Same || !advisories.is_empty()).then(|| Due {
        target: target.name.clone(),
        never_patrolled: false,
        lockfiles,
        advisories,
    })
}

/// The target to patrol next, or None when nothing is due.
pub fn due(
    targets: &[Target],
    records: &BTreeMap<String, Record>,
    index: &BTreeMap<String, Advisory>,
) -> Option<Due> {
    targets
        .iter()
        .filter_map(|t| check(t, records.get(&t.name), index))
        .min_by(|a, b| {
            let key = |d: &Due| (!d.never_patrolled, Reverse(d.advisories.len()));
            key(a).cmp(&key(b)).then_with(|| a.target.cmp(&b.target))
        })
}
