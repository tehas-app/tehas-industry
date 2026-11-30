//! Known secrets, taken out of what is written down. Moved from
//! workshop-sessions' scrub module, where it was `Scrub`.

use std::collections::VecDeque;
use std::sync::{Arc, PoisonError, RwLock};

use crate::REMOVED;

/// A line of a multi-line secret shorter than this is not matched alone: it
/// may be a line of anything.
const LINE_MIN: usize = 16;

/// How many of a rotating secret's values are kept. A token ends within the
/// hour and is renewed sooner, so the last few are all that still work.
/// pi's token and the settings pull's both rotate here.
const ROTATED: usize = 8;

#[derive(Default)]
struct Held {
    fixed: Vec<String>,
    rotated: VecDeque<Vec<String>>,
}

/// The secrets a session knows. Clones share them, so a token renewed in one
/// place is taken out everywhere. It holds secrets, so it has no `Debug`.
#[derive(Clone, Default)]
pub struct Known(Arc<RwLock<Held>>);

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
        let escaped = json_escaped(l);
        if escaped != l {
            out.push(escaped);
        }
    }
    out
}

/// `s` as the inside of a JSON string, escaped as serde_json writes it: `"`
/// and `\` with a backslash, the five control characters that have a short
/// form with it, the other control characters as `\u00xx`, and nothing else.
fn json_escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

impl Known {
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

    /// `text` with every known secret taken out, then what looks secret
    /// hidden ([`crate::mask`]).
    pub fn clean_and_mask(&self, text: &str) -> String {
        crate::mask(&self.clean(text))
    }
}
