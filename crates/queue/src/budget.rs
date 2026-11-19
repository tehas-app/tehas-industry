//! How many writes one pass makes to the tracker. The factories of an
//! industry share one GitHub App, and its rate limit is shared too: turning
//! a project's tickets managed would otherwise write a milestone, a type or
//! a link on every open ticket in one pass. Each pass writes the first part
//! of what it would, and the next pass, reading the tracker again, writes
//! more.
//!
//! Pure (AGENTS.md rule 4).

/// The most writes one pass of one factory makes, of each kind: the
/// milestones pass's strays, and the issue fields after a sync. At one pass
/// in five minutes, a few hundred strays are placed within the hour.
pub const WRITES_PER_PASS: usize = 20;

/// The first of `writes`, in their order, whose costs add up to at most
/// `budget`. A write that alone costs more than the budget is taken when it
/// comes first, so it is never put off for good. The rest wait for the next
/// pass.
pub fn first<T>(writes: Vec<T>, cost: impl Fn(&T) -> usize, budget: usize) -> Vec<T> {
    let mut spent = 0;
    let mut out = Vec::new();
    for w in writes {
        let c = cost(&w);
        if !out.is_empty() && spent + c > budget {
            break;
        }
        spent += c;
        out.push(w);
        if spent >= budget {
            break;
        }
    }
    out
}
