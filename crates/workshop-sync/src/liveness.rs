//! What the loop's liveness check found (spec
//! `docs/specs/2026-11-06-liveness.md`), as the workshop shows it: a panel on the
//! landing page with each part working or failing and for how long, and each
//! change as a note in the chat of the factory it is about, at once and not
//! in the hourly report. The loop decides; the workshop only shows what
//! `industry status --json` says, so one change is one note.
//!
//! This is the pure read: which changes of a status to note, and the time of
//! the latest of them. The mark that keeps a change said once, its file and
//! its clock belong to the watch shell that puts the notes in the chat
//! (`watch::keep_status`). The panel is drawn by `liveness_panel`.

use wire::status::View;

/// The changes in `status` after `mark` to put in the chat: each as the
/// factory's chat and its text. A change about no one factory goes to every
/// one of `factories`, and one about a factory not among them to none. Also
/// the new mark: the latest change's time.
pub fn due(status: &View, mark: i64, factories: &[String]) -> (Vec<(String, String)>, i64) {
    let mut out = Vec::new();
    let mut latest = mark;
    for a in status.alerts.iter().filter(|a| a.at > mark) {
        latest = latest.max(a.at);
        let text = &a.text;
        let text = if a.failing {
            format!("Liveness: {text}. A person needs to look at it.")
        } else {
            format!("Liveness: {text}.")
        };
        match a.factory.as_deref() {
            Some(f) if factories.iter().any(|n| n == f) => out.push((f.to_owned(), text)),
            Some(_) => {}
            None => out.extend(factories.iter().map(|f| (f.clone(), text.clone()))),
        }
    }
    (out, latest)
}
