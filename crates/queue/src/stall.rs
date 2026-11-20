//! The issues the factory keeps skipping (#1411). The queue ranks an issue
//! it reads as startable, but the dispatcher may refuse it for a reason the
//! queue cannot see: a question it cannot read, a spec it cannot fetch, a
//! park whose body has not changed. Ranked first, such an issue holds the
//! overlap hold and `next` on itself while nothing behind it moves.
//!
//! Until tehas reports why it does not start an issue (tehas#2442, v1.1.0),
//! the rule learns that from what the dispatcher did: an issue is stalled
//! when it is first in the ranking, a lane is free, and the dispatcher
//! refused it (a `skip` or a `hold` decision) on two syncs running, each time
//! a refusal newer than the last one counted. [`crate::rank`] leaves a
//! stalled issue out, so it shadows nothing behind it.
//!
//! Out of the start order, the dispatcher logs only a `wait` for it. So a
//! stall stands while its newest decision is a refusal or a wait, and the
//! issue is unchanged on GitHub. It is readmitted when the dispatcher decides
//! something else of it (a start), says nothing of it, or the issue changed:
//! the change may be the fix, and the next two syncs try it again.
//!
//! An unread decision means not stalled (rule 2): with no decisions read the
//! rule forgets every stall and every count, and the queue ranks as it did
//! before this rule.
//!
//! Pure (AGENTS.md rule 4): the caller reads `factory_decisions` and the
//! issues, and passes the times as seconds.

use std::collections::BTreeMap;

/// What the dispatcher decided last of one issue, as the rule needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decided {
    /// When, in seconds since the epoch.
    pub at: i64,
    pub said: Said,
    /// The dispatcher's reason, as it logged it.
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// It would not start the issue: a `skip` or a `hold`.
    Refused,
    /// A `wait`, such as for an issue not in the start order.
    Waits,
    /// Anything else: a start, or a word the rule does not know.
    Other,
}

/// What one sync saw.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// The newest decision of each issue in the read; `None` when the
    /// decisions could not be read.
    pub decided: Option<BTreeMap<u64, Decided>>,
    /// The first issue of the ranking, stalled issues left out.
    pub first: Option<u64>,
    /// Whether a lane is free.
    pub free: bool,
    /// When each open issue last changed on GitHub (its `updatedAt`), as
    /// the read gives it.
    pub updated: BTreeMap<u64, String>,
}

/// A stalled issue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stall {
    /// The dispatcher's reason for the last refusal counted.
    pub reason: String,
    /// The newest refusal seen of it.
    pub at: i64,
    /// Its `updatedAt` when it stalled.
    pub updated: Option<String>,
}

/// Refusals counted of an issue that is not stalled yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Count {
    /// Syncs running that saw a new refusal while it was first and a lane
    /// was free.
    syncs: u32,
    /// The newest refusal counted: only a later one counts again.
    at: i64,
}

/// The rule's memory from one sync to the next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stalls {
    stalled: BTreeMap<u64, Stall>,
    counts: BTreeMap<u64, Count>,
}

/// How many syncs running must see a new refusal.
pub const SYNCS: u32 = 2;

impl Stalls {
    /// The stalled issues, each with the dispatcher's reason, as
    /// [`crate::rank`] takes them.
    pub fn stalled(&self) -> BTreeMap<u64, String> {
        self.stalled
            .iter()
            .map(|(&n, s)| (n, s.reason.clone()))
            .collect()
    }

    pub fn get(&self, issue: u64) -> Option<&Stall> {
        self.stalled.get(&issue)
    }

    /// The memory after a sync that saw `seen`.
    pub fn step(&self, seen: &Seen) -> Stalls {
        let Some(decided) = &seen.decided else {
            return Stalls::default();
        };
        let mut next = Stalls::default();
        for (&n, s) in &self.stalled {
            let d = decided.get(&n);
            let holds = d.is_some_and(|d| matches!(d.said, Said::Refused | Said::Waits));
            let unchanged = seen.updated.get(&n) == s.updated.as_ref();
            if holds && unchanged {
                let mut s = s.clone();
                if let Some(d) = d.filter(|d| d.said == Said::Refused && d.at > s.at) {
                    s.at = d.at;
                    s.reason.clone_from(&d.reason);
                }
                next.stalled.insert(n, s);
            } else {
                // A refusal from before the readmission is not counted again.
                next.counts.insert(n, Count { syncs: 0, at: s.at });
            }
        }
        for (&n, d) in decided {
            if d.said != Said::Refused || next.stalled.contains_key(&n) {
                continue;
            }
            let mut c = next
                .counts
                .get(&n)
                .or_else(|| self.counts.get(&n))
                .copied()
                .unwrap_or(Count {
                    syncs: 0,
                    at: i64::MIN,
                });
            if seen.first != Some(n) || !seen.free {
                c.syncs = 0;
            } else if d.at > c.at {
                c.syncs += 1;
                c.at = d.at;
            }
            if c.syncs >= SYNCS {
                next.counts.remove(&n);
                next.stalled.insert(
                    n,
                    Stall {
                        reason: d.reason.clone(),
                        at: d.at,
                        updated: seen.updated.get(&n).cloned(),
                    },
                );
            } else {
                next.counts.insert(n, c);
            }
        }
        // A count lasts while the issue's newest decision is a refusal: any
        // other decision ends the run of refusals.
        next.counts
            .retain(|n, _| decided.get(n).is_some_and(|d| d.said == Said::Refused));
        next
    }
}
