//! Industry's alerts as the chats say them (tehas-industry#470): a line in
//! the factory's chat when an alert starts and when it ends, from the
//! `alerts` of each factory in `industry status --json`, which the loop
//! decides; nothing here decides one. The landing page's banners are the
//! Interface's.

use std::collections::BTreeSet;

use wire::View;
use wire::alerts::{Alert, Kind};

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
fn factories(status: &View) -> impl Iterator<Item = (&str, &[Alert])> {
    status
        .pools
        .iter()
        .flat_map(|p| &p.factories)
        .map(|f| (f.name.as_str(), f.alerts.as_slice()))
}

/// An alert as a chat compares it: its factory, kind and link. Its text may
/// change from turn to turn; it is the same alert.
fn keys(status: &View) -> BTreeSet<(String, Kind, String)> {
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
pub fn said(prev: Option<&View>, next: &View) -> Vec<(String, String)> {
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
