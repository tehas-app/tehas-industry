//! What the workshop alone reads of the settings: the endpoints its landing
//! page lists, built from `[workshop] url`, `[gateway]` and the developers.
//!
//! The rest the workshop reads stays at the crate's root, each for another
//! reason. `[workshop]`, `[wizard]`, `[gateway]` and the pools are sections
//! other crates read too. `app_id_in` and its message `NO_GITHUB` are how
//! every command finds the app's ID. They stay beside `app_id`, which the
//! pushed form's view reaches, and the private `app_id_of` and
//! `app_id_with`, which the engineer's and Obeya's views reach.
//! `command_timeout` is a check the loader runs on each factory's
//! `millwright.env`, and the loader never imports from a view.

use crate::{GATEWAY_NAME, Models, Settings, dashboard_origin};

/// One pool as a person points a tool at it: the base URL on the tailnet
/// and the models there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub pool: String,
    pub url: String,
    pub models: Vec<String>,
}

/// The endpoints the landing page lists (spec
/// `2026-11-02-developer-callers.md`, "The endpoint list"): each pool with a
/// server, at `[workshop] url` with `industry` replaced by `gateway`. None
/// without `[workshop] url` or without a person to call it, since then no name
/// answers there.
pub fn endpoints(s: &Settings) -> Vec<Endpoint> {
    let (Some(url), Some(g)) = (
        s.workshop.as_ref().and_then(|c| c.url.as_deref()),
        &s.gateway,
    ) else {
        return Vec::new();
    };
    if s.developers.is_empty() {
        return Vec::new();
    }
    let Some(origin) = dashboard_origin(url, GATEWAY_NAME) else {
        return Vec::new();
    };
    let models = g.catalog.as_ref().map(Models::ids).unwrap_or_default();
    g.servers
        .iter()
        .filter(|(_, servers)| !servers.is_empty())
        .map(|(pool, _)| Endpoint {
            pool: pool.clone(),
            url: format!("{origin}/{pool}/v1"),
            models: models.clone(),
        })
        .collect()
}
