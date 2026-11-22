//! The network's rules every client shares, each with one definition: the
//! connector, which sends plain http only to a local address ([`https`]
//! and the others beside it), where a key may travel ([`safe_hosts`]), and
//! the clock ([`now`]) until the clocks are injected.

mod connect;
pub mod safe_hosts;

pub use connect::{Addrs, Https, Resolver, Tuning, https, https_only, https_tuned};

/// Seconds since the epoch, 0 before it.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
