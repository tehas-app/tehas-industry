//! The landing page's liveness panel: each part of the loop's liveness
//! check working or failing, and for how long, as `industry status --json`
//! says (spec `docs/specs/2026-11-06-liveness.md`).

use std::fmt::Write;

use wire::View;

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

/// The state cell of one annex's row, read at `now` (#2272): the
/// factories it is on for, its release, whether it answered and the age
/// of its view list, in the text status's order. One that did not
/// answer is the panel's problem.
fn annex_state(a: &wire::Annex, now: i64) -> String {
    let fault = a.fault.as_deref().map(escape);
    let reached = match (a.reachable, fault) {
        (Some(true), None) => "reachable".to_owned(),
        (Some(true), Some(f)) => format!("reachable, its last ask {f}"),
        (Some(false), f) => format!(
            "<span class=\"problem\">not reachable: {}</span>",
            f.as_deref().unwrap_or("no answer")
        ),
        (None, Some(f)) => format!("reachable not known: {f}"),
        (None, None) => "reachable not known".to_owned(),
    };
    let list = match a.view_list_at {
        Some(at) => format!("view list {} old", duration(now - at)),
        None => "no view list read".to_owned(),
    };
    let release = match &a.release {
        Some(tag) => format!("release {}", escape(tag)),
        None => "no release run here".to_owned(),
    };
    let on = if a.factories.is_empty() {
        "on for no factory".to_owned()
    } else {
        let names: Vec<String> = a.factories.iter().map(String::as_str).map(escape).collect();
        format!("on for {}", names.join(", "))
    };
    format!("{on}; {release}; {reached}; {list}")
}

/// The landing page's panel, from the status read at `now`: each part
/// of the loop's liveness check, then each registered annex (#2272).
/// Nothing without either: industry checks no part without
/// `[workshop]`, and an older loop says nothing of them.
pub fn panel(status: Option<&View>, now: i64) -> String {
    let parts = status.map_or(&[][..], |s| s.liveness.as_slice());
    let annexes = status.map_or(&[][..], |s| s.annexes.as_slice());
    if parts.is_empty() && annexes.is_empty() {
        return String::new();
    }
    let failing = parts.iter().filter(|p| p.failing_since.is_some()).count()
        + annexes
            .iter()
            .filter(|a| a.reachable == Some(false))
            .count();
    let head = if failing == 0 {
        "every part working".to_owned()
    } else {
        format!("{failing} of {} failing", parts.len() + annexes.len())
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
    for a in annexes {
        let _ = writeln!(
            rows,
            "<tr><td>annex {}</td><td>{}</td></tr>",
            escape(&a.name),
            annex_state(a, now)
        );
    }
    format!(
        "<section class=\"panel\" id=\"liveness\">\n<div class=\"panel-head\"><h2>Liveness</h2>\
         <span>{head}</span></div>\n<div class=\"table-wrap\"><table>\n\
         <thead><tr><th>Part</th><th>State</th></tr></thead>\n<tbody>\n{rows}</tbody></table></div>\n</section>\n"
    )
}
