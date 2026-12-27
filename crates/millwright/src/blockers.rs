//! What stands in the factory's queue, and what a person can free (#1410):
//! the report that the workshop's last sync made, as the millwright asks for
//! it. The factory does not know it, so it comes with the queue's answer
//! (`industry-workshop queue`).
//!
//! Pure (AGENTS.md rule 4): the caller gives the answer and the clock.

use std::collections::BTreeSet;

use serde::Deserialize;

/// The part of the queue's answer that is read here.
#[derive(Deserialize)]
struct Answer {
    /// None before the workshop's first sync, and from an older workshop.
    /// [`queue::checked`] reads it, so one that does not read is told as such.
    #[serde(default)]
    report: Option<serde_json::Value>,
}

/// The report on `factory` in `answer`, for a person, and the exit code of
/// the verb ([`queue::code`]). An answer that does not read, one without a
/// report and one whose report is too old at `now` say that the queue was not
/// read, with why, and never that it moves (rule 2).
pub fn blockers(factory: &str, answer: &str, now: i64) -> (String, u8) {
    let report = match serde_json::from_str::<Answer>(answer) {
        Ok(a) => queue::checked(factory, a.report.map(|r| r.to_string()).as_deref(), now),
        Err(e) => {
            let why = format!("the queue's answer does not read: {e}");
            queue::report(factory, now, &BTreeSet::new(), Err(why))
        }
    };
    (queue::text(&report), queue::code(&report))
}
