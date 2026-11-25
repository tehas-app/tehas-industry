//! GitHub's own word on what is left of a budget: its `x-ratelimit-*`
//! headers on one answer, which the ledger's watch reads (`ports::health`).
//! The App client's count of its requests went with the client at I4 slice
//! 23; the ports' meter counts by caller (`Site::meter`).

use crate::HeaderMap;

/// GitHub's `x-ratelimit-*` headers on one answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Headers {
    pub used: i64,
    pub remaining: i64,
    pub limit: i64,
    /// When the window ends, in seconds since the epoch.
    pub reset: i64,
}

impl Headers {
    /// The four headers, when the answer has every one.
    pub fn of(headers: &HeaderMap) -> Option<Headers> {
        let n = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<i64>().ok())
        };
        Some(Headers {
            used: n("x-ratelimit-used")?,
            remaining: n("x-ratelimit-remaining")?,
            limit: n("x-ratelimit-limit")?,
            reset: n("x-ratelimit-reset")?,
        })
    }
}
