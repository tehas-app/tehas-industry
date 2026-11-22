//! The landing page's liveness panel: each part of the loop's liveness
//! check working or failing, and for how long, as `industry status --json`
//! says (spec `docs/specs/2026-11-06-liveness.md`).

use std::fmt::Write;

use wire::status::View;

use crate::pages::escape;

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
pub fn panel(status: Option<&View>, now: i64) -> String {
    let parts = status.map_or(&[][..], |s| s.liveness.as_slice());
    if parts.is_empty() {
        return String::new();
    }
    let failing = parts.iter().filter(|p| p.failing_since.is_some()).count();
    let head = if failing == 0 {
        "every part working".to_owned()
    } else {
        format!("{failing} of {} failing", parts.len())
    };
    let mut rows = String::new();
    for p in parts {
        let name = escape(&p.name);
        let state = match p.failing_since {
            Some(since) => format!(
                "<span class=\"problem\">failing for {}: {}</span>",
                duration(now - since),
                escape(p.why.as_deref().unwrap_or(""))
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
