//! The report that the workshop left for another program: where it stands,
//! whether it still counts, and what a command that prints it ends with
//! (#1410). A report that cannot be trusted is one that was not read, and
//! never one of a queue that moves (AGENTS.md rule 2).
//!
//! Pure (AGENTS.md rule 4): the caller reads the text and the clock.

use std::collections::BTreeSet;

use crate::report::{Report, Verdict, report};

/// How old a report may be, in seconds. A sync is due every two minutes, so
/// an older one is of a workshop that hangs or is gone.
pub const OLDEST_REPORT: u64 = 600;

/// The report's file, under the folder of the workshop's state.
pub fn report_file(factory: &str) -> String {
    format!("queue/{factory}.json")
}

/// The report on `factory` that `text` holds, at `now`. It is one that was
/// not read, with why, when there is no text, when it does not read or is of
/// another factory, and when it is more than [`OLDEST_REPORT`] old or ahead.
pub fn checked(factory: &str, text: Option<&str>, now: i64) -> Report {
    let not_read = |at: i64, why: String| report(factory, at, &BTreeSet::new(), Err(why));
    let Some(text) = text else {
        let why = "there is no report: no sync has ended yet, or the workshop is an older one";
        return not_read(now, why.into());
    };
    let read: Report = match serde_json::from_str(text) {
        Ok(read) => read,
        Err(e) => return not_read(now, format!("the report does not read: {e}")),
    };
    if read.factory != factory {
        return not_read(now, format!("the report is on {}", read.factory));
    }
    let apart = now.abs_diff(read.read_at);
    if apart > OLDEST_REPORT {
        let which = if read.read_at < now {
            "old"
        } else {
            "ahead of the clock"
        };
        let why = format!("the report is {apart} seconds {which}, and {OLDEST_REPORT} is the most");
        return not_read(read.read_at, why);
    }
    read
}

/// What a command that prints `report` ends with. The one place that says it.
pub fn code(report: &Report) -> u8 {
    match report.verdict {
        // A report that says both is not one that was made here.
        Verdict::Moving if report.not_read.is_some() => 2,
        Verdict::Moving => 0,
        Verdict::DeadEnds => 1,
        Verdict::NotRead => 2,
    }
}
