//! Known secrets, taken out of what the chat writes down.
//!
//! This is the second layer. The first is that pi is not given a secret it
//! does not need. It does reach some by design: its adapter reads the MCP
//! key, gh reads the App's token and ssh the gate's key. A command that
//! prints one puts it in pi's output, and from there nothing should keep it.
//!
//! Matching finds a value only as it stands. A secret encoded or cut in two
//! is not found, so this narrows a leak and does not rule one out.

use std::collections::VecDeque;
use std::sync::{Arc, PoisonError, RwLock};

/// What stands where a secret was.
pub const REMOVED: &str = "[secret removed]";

/// A line of a multi-line secret shorter than this is not matched alone: it
/// may be a line of anything.
const LINE_MIN: usize = 16;

/// How many of a rotating secret's values are kept. A token ends within the
/// hour and is renewed sooner, so the last few are all that still work.
/// pi's token and the settings pull's both rotate here.
const ROTATED: usize = 8;

#[derive(Default)]
struct Known {
    fixed: Vec<String>,
    rotated: VecDeque<Vec<String>>,
}

/// The secrets a session knows. Clones share them, so a token renewed in one
/// place is taken out everywhere. It holds secrets, so it has no `Debug`.
#[derive(Clone, Default)]
pub struct Scrub(Arc<RwLock<Known>>);

/// What to look for: each value as it stands and as JSON writes it, since
/// pi's records are JSON. A secret of several lines is looked for line by
/// line, which finds it whole, escaped or cut at a line.
fn needles(secret: &str) -> Vec<String> {
    let lines: Vec<&str> = secret
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let single = lines.len() == 1;
    let mut out = Vec::new();
    for l in lines {
        if !single && l.len() < LINE_MIN {
            continue;
        }
        out.push(l.to_owned());
        if let Some(escaped) = serde_json::to_string(l)
            .ok()
            .and_then(|q| q.get(1..q.len() - 1).map(str::to_owned))
            && escaped != l
        {
            out.push(escaped);
        }
    }
    out
}

impl Scrub {
    /// Adds a secret that does not change.
    pub fn add(&self, secret: &str) {
        let mut known = self.0.write().unwrap_or_else(PoisonError::into_inner);
        known.fixed.extend(needles(secret));
    }

    /// Adds the new value of a secret that is renewed, and forgets the
    /// oldest once it has had its time.
    pub fn rotate(&self, secret: &str) {
        let mut known = self.0.write().unwrap_or_else(PoisonError::into_inner);
        known.rotated.push_back(needles(secret));
        while known.rotated.len() > ROTATED {
            known.rotated.pop_front();
        }
    }

    /// `text` with every known secret taken out.
    pub fn clean(&self, text: &str) -> String {
        let known = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let mut needles: Vec<&String> = known
            .fixed
            .iter()
            .chain(known.rotated.iter().flatten())
            .collect();
        // The longest first: one value can stand inside another.
        needles.sort_by_key(|n| std::cmp::Reverse(n.len()));
        let mut out = text.to_owned();
        for n in needles {
            if out.contains(n.as_str()) {
                out = out.replace(n.as_str(), REMOVED);
            }
        }
        out
    }
}
