//! The fakes every caller's tests run on, in tehas's words: `World`, an
//! in-memory site with a clock the test moves; `FakeSite`, a `Site` over a
//! `World`; `Faulty`, which wraps any site and answers chosen calls with an
//! outcome; `NoticeLog`, a sink that keeps what it was told; `MemoryLedger`
//! and `MemoryTokens`, a `Ledger` and a `TokenStore` in memory.
//!
//! Compiled always, std only, no effects: the clock is the test's, and no
//! answer depends on the machine it runs on.

mod blueprints;
mod code_host;
mod faulty;
mod ledger;
mod model;
mod notices;
mod part_links;
mod runs;
mod site;
mod spec;
mod state;
mod tickets;
mod tokens;
mod world;

pub use faulty::*;
pub use ledger::*;
pub use model::*;
pub use notices::*;
pub use site::*;
pub use spec::*;
pub use tokens::*;
pub use world::*;

/// One label name as the site compares them: whatever the case.
fn same_label(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Two marks the site would hold as one label: the same name whatever
/// the case. A mark that names no word matches itself alone.
fn same_mark(a: &crate::Mark, b: &crate::Mark) -> bool {
    let (na, nb) = (site::mark_name(a), site::mark_name(b));
    if na.is_empty() || nb.is_empty() {
        a == b
    } else {
        same_label(&na, &nb)
    }
}

// Here, not in `state`, so that every port of the fake may call them
// and nothing outside the fake may.
impl state::ItemRec {
    /// The raw text a read gives, whole at every depth: the one a spec
    /// set, else the text with its markers. A blueprint read
    /// (`blueprint`) gives none after a spec's `no_raw`.
    fn raw_text(&self, blueprint: bool) -> Option<String> {
        if blueprint && self.no_body {
            return None;
        }
        Some(self.raw.clone().unwrap_or_else(|| self.whole_text()))
    }

    /// The text, then a blank line and each marker on its line, in the
    /// fake's own words: the site's are the adapter's.
    fn whole_text(&self) -> String {
        let markers: Vec<String> = (self.markers.iter())
            .map(|m| format!("<!-- {m:?} -->"))
            .collect();
        match (self.text.is_empty(), markers.is_empty()) {
            (_, true) => self.text.clone(),
            (true, false) => markers.join("\n"),
            (false, false) => format!("{}\n\n{}", self.text, markers.join("\n")),
        }
    }

    /// The text or the markers changed, so a raw text a spec set is gone.
    fn text_changed(&mut self) {
        self.raw = None;
    }

    /// Whether the ticket holds a label of this name, by a mark or by
    /// name alone. The site holds a name once.
    fn holds_label(&self, name: &str) -> bool {
        let marks = self.marks.iter().map(site::mark_name);
        (self.labels.iter().map(|(_, n)| n.clone()))
            .chain(marks)
            .any(|n| same_label(&n, name))
    }

    /// Put a label on by name alone, after the marks the ticket carries
    /// now. An empty name or one held already changes nothing.
    fn label(&mut self, name: &str) {
        if !name.is_empty() && !self.holds_label(name) {
            self.labels.push((self.marks.len(), name.to_string()));
        }
    }

    /// Where this mark sits among the ticket's, as the site counts one
    /// label: by name whatever the case; a mark naming no word sits by
    /// its whole self.
    fn mark_at(&self, m: &crate::Mark) -> Option<usize> {
        self.marks.iter().position(|x| same_mark(x, m))
    }

    /// Put a mark on, once: whether it was not on before. A label of its
    /// name put on by name alone becomes the mark, where it stood.
    fn put_mark(&mut self, m: &crate::Mark) -> bool {
        if self.mark_at(m).is_some() {
            return false;
        }
        let name = site::mark_name(m);
        let raw = (self.labels.iter()).position(|(_, n)| !name.is_empty() && same_label(n, &name));
        let Some(r) = raw else {
            self.marks.push(m.clone());
            return true;
        };
        let (k, _) = self.labels.remove(r);
        self.marks.insert(k, m.clone());
        for (i, (after, _)) in self.labels.iter_mut().enumerate() {
            if *after > k || (*after == k && i >= r) {
                *after += 1;
            }
        }
        true
    }

    /// Take a mark off: whether it was on. The labels put on by name
    /// alone keep their places.
    fn take_mark(&mut self, m: &crate::Mark) -> bool {
        let Some(i) = self.mark_at(m) else {
            return false;
        };
        self.marks.remove(i);
        for (after, _) in &mut self.labels {
            if *after > i {
                *after -= 1;
            }
        }
        true
    }
}
