//! A page takes a 409 at a read as the word that somebody else is signed in, and
//! loads anew. So that is all that a read says 409 for.
//!
//! This law goes by the names of the functions, so that a new 409 is looked at. It
//! does not see a read that calls a press's function. What the reads answer is
//! held by `inside_routes.rs`, which asks every route as the right person, and by
//! `inside_reads.rs`, where the code host answers with a conflict.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Who names a 409 for a press: nothing here is part of a read's answer.
const PRESSES: &[&str] = &[
    "ticket_acts.rs append",
    "ticket_acts.rs change",
    "ticket_acts.rs file",
    // A read goes by `not_read`, which has no 409.
    "ticket_acts.rs refused",
    "ticket_acts.rs withdraw",
    "web.rs answer_on",
    "web.rs answer_routed",
    "web.rs close_on",
    "web.rs move_queue_as",
    "web.rs on_top",
    "web.rs post_message",
    "web.rs press_local_refusal",
    "web.rs press_milestone_as",
    "web.rs press_on",
    "web.rs press_wait_as",
    "web.rs state_refusal",
    "web.rs still_shown",
    "web.rs take_cut",
    "web.rs to_top",
    "web/obeya.rs file_target",
    "web/obeya.rs may_pull",
    "web/obeya.rs obeya_act",
    "web/obeya.rs obeya_apply",
    "web/obeya.rs obeya_comment",
    "web/obeya.rs obeya_file",
    "web/obeya.rs obeya_move",
    "web/obeya.rs obeya_place",
    "web/obeya.rs obeya_prepare",
    "web/obeya.rs obeya_release",
    "web/obeya.rs place_of",
    "web/obeya.rs settle_filed",
    "web/obeya.rs synced_view",
    "web/obeya.rs unfrozen",
];

/// Who names one that a read can meet, and why it says no such thing.
const READS: &[&str] = &[
    // The word itself: the one place that says who is signed in.
    "web.rs check_named",
    // `reload`, in the relay's own header, which the page tells apart.
    "web/relay.rs answer_of",
    // An annex's list of releases, which says a 409 of these two as a 200
    // with an `error`.
    "web/obeya.rs obeya_releases",
    "web/obeya.rs offers",
    "web/obeya.rs plans",
];

fn sources(folder: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        match path.is_dir() {
            true => sources(&path, into),
            false => into.push(path),
        }
    }
}

/// The name of the function that `line` begins, if it begins one.
fn begins(line: &str) -> Option<&str> {
    let (before, after) = line.split_once("fn ")?;
    let words = ["async", "const", "pub", "pub(crate)", "pub(super)"];
    let name = after.split(['(', '<']).next()?;
    let of_one = before.split_whitespace().all(|w| words.contains(&w));
    of_one.then_some(name)
}

/// Every function of the workshop that names a 409 is on one of the two lists. A
/// new one is a press, or it is no 409: a read says what it does not know with
/// another status, or with a 200 and its `error`.
#[test]
fn a_409_is_named_for_presses_alone() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut found = BTreeSet::new();
    for path in files {
        let file = path.strip_prefix(&src).unwrap().display().to_string();
        // Tests in a file of their own.
        if file == "web/late_press.rs" || !file.ends_with(".rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let (mut within, mut tests) = ("", false);
        for line in text.lines() {
            // The tests of a file are at its end.
            tests |= line.contains("mod tests {");
            within = begins(line).unwrap_or(within);
            let code = line.split("//").next().unwrap_or_default();
            let mut words = code.split(|c: char| !c.is_alphanumeric() && c != '_');
            if !tests && words.any(|w| ["CONFLICT", "409"].contains(&w)) {
                found.insert(format!("{file} {within}"));
            }
        }
    }
    let known = PRESSES.iter().chain(READS).map(|at| (*at).to_owned());
    assert_eq!(found, known.collect::<BTreeSet<_>>());
}
