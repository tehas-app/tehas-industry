//! What the loop's liveness check found (spec
//! `docs/specs/2026-11-06-liveness.md`), as the workshop shows it: a panel on the
//! landing page with each part working or failing and for how long, and each
//! change as a note in the chat of the factory it is about, at once and not
//! in the hourly report. The loop decides; the workshop only shows what
//! `industry status --json` says, so one change is one note.
//!
//! This is the read: what to note and the mark that keeps it once. The
//! panel is drawn by `liveness_panel`.

use std::path::{Path, PathBuf};

use wire::status::View;

/// The file in the workshop's state that holds the time of the last change put
/// in the chat, so a restart of the workshop does not say it again.
pub const NOTED: &str = "liveness-noted";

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

/// Where the mark is kept under the workshop's `state`.
pub fn noted_path(state: &Path) -> PathBuf {
    state.join(NOTED)
}

/// The mark kept in `path`; `now` when there is none, so a first start puts
/// no old change in the chat.
pub fn read_mark(path: &Path, now: i64) -> i64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(now)
}

/// Keeps `mark` in `path`, moved into place whole.
pub fn write_mark(path: &Path, mark: i64) -> std::io::Result<()> {
    settings::write_atomic(path, format!("{mark}\n").as_bytes(), 0o666)
}
