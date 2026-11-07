//! What the loop's liveness check found (spec
//! `docs/specs/2026-11-06-liveness.md`), as the workshop shows it: a panel on the
//! landing page with each part working or failing and for how long, and each
//! change as a note in the chat of the factory it is about, at once and not
//! in the hourly report. The loop decides; the workshop only shows what
//! `industry status --json` says, so one change is one note.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::pages::escape;

/// The file in the workshop's state that holds the time of the last change put
/// in the chat, so a restart of the workshop does not say it again.
pub const NOTED: &str = "liveness-noted";

fn duration(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..=119 => format!("{s} s"),
        120..=7199 => format!("{} min", s / 60),
        7200..=172_799 => format!("{} h", s / 3600),
        _ => format!("{} days", s / 86_400),
    }
}

/// The landing page's panel, from the status read at `now`. Nothing without
/// parts: industry checks none without `[workshop]`, and an older loop says
/// nothing of them.
pub fn panel(status: Option<&Value>, now: i64) -> String {
    let parts = status
        .and_then(|s| s["liveness"].as_array())
        .map_or(&[][..], Vec::as_slice);
    if parts.is_empty() {
        return String::new();
    }
    let failing = parts.iter().filter(|p| p["failing_since"].is_i64()).count();
    let head = if failing == 0 {
        "every part working".to_owned()
    } else {
        format!("{failing} of {} failing", parts.len())
    };
    let mut rows = String::new();
    for p in parts {
        let name = escape(p["name"].as_str().unwrap_or(""));
        let state = match p["failing_since"].as_i64() {
            Some(since) => format!(
                "<span class=\"problem\">failing for {}: {}</span>",
                duration(now - since),
                escape(p["why"].as_str().unwrap_or(""))
            ),
            None => "working".to_owned(),
        };
        let _ = writeln!(rows, "<tr><td>{name}</td><td>{state}</td></tr>");
    }
    format!(
        "<section class=\"panel\" id=\"liveness\">\n<div class=\"panel-head\"><h2>Liveness</h2>\
         <span>{head}</span></div>\n<div class=\"table-wrap\"><table>\n\
         <thead><tr><th>Part</th><th>State</th></tr></thead>\n<tbody>\n{rows}</tbody></table></div>\n</section>\n"
    )
}

/// The changes in `status` after `mark` to put in the chat: each as the
/// factory's chat and its text. A change about no one factory goes to every
/// one of `factories`, and one about a factory not among them to none. Also
/// the new mark: the latest change's time.
pub fn due(status: &Value, mark: i64, factories: &[String]) -> (Vec<(String, String)>, i64) {
    let mut out = Vec::new();
    let mut latest = mark;
    for a in status["alerts"].as_array().map_or(&[][..], Vec::as_slice) {
        let Some(at) = a["at"].as_i64().filter(|at| *at > mark) else {
            continue;
        };
        latest = latest.max(at);
        let text = a["text"].as_str().unwrap_or("");
        let text = if a["failing"].as_bool() == Some(true) {
            format!("Liveness: {text}. A person needs to look at it.")
        } else {
            format!("Liveness: {text}.")
        };
        match a["factory"].as_str() {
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
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, format!("{mark}\n"))?;
    std::fs::rename(&tmp, path)
}
