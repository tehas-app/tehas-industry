//! Industry's alerts as workshop shows them (tehas-industry#470): a banner per
//! factory on the landing page, and a line in the factory's chat when an
//! alert starts and when it ends. Both read the `alerts` of each factory in
//! `industry status --json`, which the loop decides; nothing here decides
//! one.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use wire::alerts::{Alert, Kind};
use wire::disk::State;
use wire::status::Snapshot;

use crate::pages::{escape, when};

/// The kind as a person reads it.
fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Paused => "Paused",
        Kind::Frozen => "Frozen",
        Kind::HeldByOne => "Held by one ticket",
        other => other.word(),
    }
}

/// Each factory of the status with its alerts, in the status's order.
fn factories(status: &Snapshot) -> impl Iterator<Item = (&str, &[Alert])> {
    status
        .pools
        .iter()
        .flat_map(|p| &p.factories)
        .map(|f| (f.name.as_str(), f.alerts.as_slice()))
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
fn disk(status: &Snapshot) -> String {
    let Some(d) = &status.disk else {
        return String::new();
    };
    let h = &d.hold;
    let mut lines = Vec::new();
    if h.holding {
        lines.push(
            "<li><b class=\"alert-kind\">Hold</b>: every factory has a limit of 0. \
             Running cycles go on; no new one starts.</li>"
                .to_owned(),
        );
    }
    let n = h.frozen.len();
    let cycles = if n == 1 { "cycle" } else { "cycles" };
    // A loop older than the pause step says nothing of it, and what it froze
    // says the step is on.
    let step = h.pause.or((n > 0).then_some(State::On));
    let pause = match (step, n) {
        (Some(State::Unknown), _) => Some(
            "the guard could not read the disk, so whether it pauses the cycle \
             that writes most is not known."
                .to_owned(),
        ),
        (Some(State::On), 0) => {
            Some("the guard pauses the cycle that writes most; none is frozen yet.".to_owned())
        }
        (Some(State::On), _) => Some(format!(
            "the guard froze {n} {cycles}. Each holds its slot and goes on once thawed."
        )),
        // Off: what it froze is thawed on its next turn, and the
        // Disk panel lists it until then.
        _ => None,
    };
    if let Some(p) = pause {
        lines.push(format!("<li><b class=\"alert-kind\">Pause</b>: {p}</li>"));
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
pub fn banners(status: Option<&Snapshot>, now: i64) -> String {
    let Some(status) = status else {
        return String::new();
    };
    let mut out = disk(status);
    for (name, alerts) in factories(status) {
        if alerts.is_empty() {
            continue;
        }
        let mut sorted: Vec<&Alert> = alerts.iter().collect();
        sorted.sort_by_key(|a| std::cmp::Reverse(a.since));
        let _ = write!(
            out,
            "<section class=\"panel alerts\" role=\"alert\"><div class=\"panel-head\">\
             <h2>{} needs a look</h2><span>Industry's alerts</span></div>\n<ul>",
            escape(name)
        );
        for a in sorted {
            let since = format!(" since {}", when(a.since, now));
            let link = safe_link(&a.link).map_or_else(String::new, |l| {
                format!(
                    " <a href=\"{}\" target=\"_blank\" rel=\"noopener\">open ↗</a>",
                    escape(l)
                )
            });
            let _ = write!(
                out,
                "<li><b class=\"alert-kind\">{}</b>{since}: {}{link}</li>",
                escape(kind_word(a.kind)),
                escape(&a.text),
            );
        }
        out.push_str("</ul></section>\n");
    }
    out
}

/// An alert as a chat compares it: its factory, kind and link. Its text may
/// change from turn to turn; it is the same alert.
fn keys(status: &Snapshot) -> BTreeSet<(String, Kind, String)> {
    factories(status)
        .flat_map(|(name, alerts)| {
            alerts
                .iter()
                .map(move |a| (name.to_owned(), a.kind, a.link.clone()))
        })
        .collect()
}

/// The chat lines from one status read to the next, as (factory, line): an
/// alert that started, and one that ended. With no read before, nothing: the
/// alerts that held before workshop ran are on the page, and are not news.
pub fn said(prev: Option<&Snapshot>, next: &Snapshot) -> Vec<(String, String)> {
    let Some(prev) = prev else {
        return Vec::new();
    };
    let before = keys(prev);
    let after = keys(next);
    let mut out = Vec::new();
    for (name, alerts) in factories(next) {
        for a in alerts {
            let key = (name.to_owned(), a.kind, a.link.clone());
            if !before.contains(&key) {
                out.push((
                    name.to_owned(),
                    format!("Alert, {}: {}", kind_word(a.kind), a.text),
                ));
            }
        }
    }
    for (name, kind, link) in before.difference(&after) {
        // The ticket is worth naming; the factory's own page is where the
        // line is read.
        let what = if *kind != Kind::HeldByOne || link.is_empty() {
            String::new()
        } else {
            format!(" ({link})")
        };
        out.push((
            name.clone(),
            format!("Alert ended, {}{what}.", kind_word(*kind)),
        ));
    }
    out
}
