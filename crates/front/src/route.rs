//! Which name is which: the routing table, a pure function of the Host
//! header, the domain and the factories.

use std::collections::BTreeMap;

use settings::{Exposed, LOGIN_NAME};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// `login.<domain>`: the sign-in service.
    Login,
    /// `<project>.<domain>`: the factory's dashboard, its docs server.
    Dashboard { project: String },
    /// A name under `<project>.<domain>` that the factory's edge router
    /// answers.
    Edge { project: String, name: EdgeName },
    /// Anything else: a 404.
    Unknown,
}

/// The names tehas's edge router answers (tehas `host/edge/router.Caddyfile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeName {
    /// `uat-<pr>`: the preview of that pull request.
    Preview(u32),
    /// `lab-<issue>`: that ticket's page in the Protolab.
    Ticket(u32),
    /// `lab`: the Protolab's list.
    Lab,
}

impl Route {
    pub fn project(&self) -> Option<&str> {
        match self {
            Route::Dashboard { project } | Route::Edge { project, .. } => Some(project),
            _ => None,
        }
    }
}

/// The name a Host header asks for: lowercase, without a port or a final dot.
pub fn host_name(host: &str) -> String {
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// A number as the edge router takes one: no leading zero, up to nine digits.
fn number(s: &str) -> Option<u32> {
    let ok =
        (1..=9).contains(&s.len()) && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| s.parse().ok()).flatten()
}

pub fn route(host: &str, domain: &str, factories: &BTreeMap<String, Exposed>) -> Route {
    let host = host_name(host);
    let Some(below) = host.strip_suffix(domain).and_then(|h| h.strip_suffix('.')) else {
        return Route::Unknown;
    };
    let (first, project) = match below.rsplit_once('.') {
        Some((first, project)) => (Some(first), project),
        None => (None, below),
    };
    if first.is_none() && project == LOGIN_NAME {
        return Route::Login;
    }
    if !factories.contains_key(project) {
        return Route::Unknown;
    }
    let project = project.to_owned();
    let Some(first) = first else {
        return Route::Dashboard { project };
    };
    let name = if first == "lab" {
        EdgeName::Lab
    } else if let Some(n) = first.strip_prefix("uat-").and_then(number) {
        EdgeName::Preview(n)
    } else if let Some(n) = first.strip_prefix("lab-").and_then(number) {
        EdgeName::Ticket(n)
    } else {
        return Route::Unknown;
    };
    Route::Edge { project, name }
}
