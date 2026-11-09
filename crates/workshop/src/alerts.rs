//! Industry's alerts as workshop shows them (tehas-industry#470): a banner per
//! factory on the landing page, and a line in the factory's chat when an
//! alert starts and when it ends. Both read the `alerts` of each factory in
//! `industry status --json`, which the loop decides; nothing here decides
//! one.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde_json::Value;

use crate::pages::{escape, when};

/// The kind as a person reads it.
fn kind_word(kind: &str) -> &str {
    match kind {
        "paused" => "Paused",
        "frozen" => "Frozen",
        "held-by-one" => "Held by one ticket",
        other => other,
    }
}

/// Each factory of the status with its alerts, in the status's order.
fn factories(status: &Value) -> Vec<(&str, &[Value])> {
    let pools = status["pools"].as_array().map_or(&[][..], Vec::as_slice);
    pools
        .iter()
        .flat_map(|p| p["factories"].as_array().map_or(&[][..], Vec::as_slice))
        .filter_map(|f| {
            let name = f["name"].as_str()?;
            let alerts = f["alerts"].as_array().map_or(&[][..], Vec::as_slice);
            Some((name, alerts))
        })
        .collect()
}

/// A link of an alert, kept only when it is one this page may draw: https.
fn safe_link(link: &str) -> Option<&str> {
    link.starts_with("https://").then_some(link)
}

/// The disk guard's banner: its hold or its pause on, or its word on them
/// incomplete, with a link to the Disk panel at the foot of the page, which
/// says why. Nothing with both off, or from a loop that says nothing of the
/// disk. A hold sets every limit to 0, so the allowances below it would read
/// wrong without this.
fn disk(status: &Value) -> String {
    let d = &status["disk"];
    if d.is_null() {
        return String::new();
    }
    let mut lines = Vec::new();
    match crate::pages::disk_hold(d) {
        None => lines.push(
            "<li><b class=\"alert-kind\">Not known</b>: the loop's word on the disk \
             guard is incomplete, so whether a hold or a pause is on is not known.</li>"
                .to_owned(),
        ),
        Some(h) => {
            if h.holding {
                lines.push(
                    "<li><b class=\"alert-kind\">Hold</b>: every factory has a limit of 0. \
                     Running cycles go on; no new one starts.</li>"
                        .to_owned(),
                );
            }
            let n = h.frozen.len();
            let cycles = if n == 1 { "cycle" } else { "cycles" };
            let pause = match (h.pause, n) {
                (Some("unknown"), _) => Some(
                    "the guard could not read the disk, so whether it pauses the cycle \
                     that writes most is not known."
                        .to_owned(),
                ),
                (Some("on"), 0) => Some(
                    "the guard pauses the cycle that writes most; none is frozen yet.".to_owned(),
                ),
                (Some("on"), _) => Some(format!(
                    "the guard froze {n} {cycles}. Each holds its slot and goes on once thawed."
                )),
                // Off: what it froze is thawed on its next turn, and the
                // Disk panel lists it until then.
                _ => None,
            };
            if let Some(p) = pause {
                lines.push(format!("<li><b class=\"alert-kind\">Pause</b>: {p}</li>"));
            }
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "<section class=\"panel alerts\" role=\"alert\"><div class=\"panel-head\">\
         <h2>The disk guard is on</h2><a href=\"#disk\">Disk panel ↓</a></div>\n\
         <ul>{}</ul></section>\n",
        lines.concat()
    )
}

/// The banners of the landing page: the disk guard's (`disk`), then one per
/// factory with alerts, each alert newest first with its kind, since, text
/// and link. Nothing at all when the guard is off and no factory has one.
pub fn banners(status: Option<&Value>, now: i64) -> String {
    let Some(status) = status else {
        return String::new();
    };
    let mut out = disk(status);
    for (name, alerts) in factories(status) {
        if alerts.is_empty() {
            continue;
        }
        let mut sorted: Vec<&Value> = alerts.iter().collect();
        sorted.sort_by_key(|a| std::cmp::Reverse(a["since"].as_i64().unwrap_or(0)));
        let _ = write!(
            out,
            "<section class=\"panel alerts\" role=\"alert\"><div class=\"panel-head\">\
             <h2>{} needs a look</h2><span>Industry's alerts</span></div>\n<ul>",
            escape(name)
        );
        for a in sorted {
            let since = a["since"]
                .as_i64()
                .map_or_else(String::new, |s| format!(" since {}", when(s, now)));
            let link = a["link"]
                .as_str()
                .and_then(safe_link)
                .map_or_else(String::new, |l| {
                    format!(
                        " <a href=\"{}\" target=\"_blank\" rel=\"noopener\">open ↗</a>",
                        escape(l)
                    )
                });
            let _ = write!(
                out,
                "<li><b class=\"alert-kind\">{}</b>{since}: {}{link}</li>",
                escape(kind_word(a["kind"].as_str().unwrap_or(""))),
                escape(a["text"].as_str().unwrap_or("")),
            );
        }
        out.push_str("</ul></section>\n");
    }
    out
}

/// An alert as a chat compares it: its factory, kind and link. Its text may
/// change from turn to turn; it is the same alert.
fn keys(status: &Value) -> BTreeSet<(String, String, String)> {
    factories(status)
        .into_iter()
        .flat_map(|(name, alerts)| {
            alerts.iter().map(move |a| {
                (
                    name.to_owned(),
                    a["kind"].as_str().unwrap_or("").to_owned(),
                    a["link"].as_str().unwrap_or("").to_owned(),
                )
            })
        })
        .collect()
}

/// The chat lines from one status read to the next, as (factory, line): an
/// alert that started, and one that ended. With no read before, nothing: the
/// alerts that held before workshop ran are on the page, and are not news.
pub fn said(prev: Option<&Value>, next: &Value) -> Vec<(String, String)> {
    let Some(prev) = prev else {
        return Vec::new();
    };
    let before = keys(prev);
    let after = keys(next);
    let mut out = Vec::new();
    for (name, alerts) in factories(next) {
        for a in alerts {
            let kind = a["kind"].as_str().unwrap_or("");
            let key = (
                name.to_owned(),
                kind.to_owned(),
                a["link"].as_str().unwrap_or("").to_owned(),
            );
            if !before.contains(&key) {
                out.push((
                    name.to_owned(),
                    format!(
                        "Alert, {}: {}",
                        kind_word(kind),
                        a["text"].as_str().unwrap_or("")
                    ),
                ));
            }
        }
    }
    for (name, kind, link) in before.difference(&after) {
        // The ticket is worth naming; the factory's own page is where the
        // line is read.
        let what = if kind != "held-by-one" || link.is_empty() {
            String::new()
        } else {
            format!(" ({link})")
        };
        out.push((
            name.clone(),
            format!("Alert ended, {}{what}.", kind_word(kind)),
        ));
    }
    out
}
