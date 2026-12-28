//! The network's rules every client shares, each with one definition: the
//! connector, which sends plain http only to a local address ([`https`]
//! and the others beside it), where a key may travel ([`safe_hosts`]), the
//! limits a listener serves within ([`serve`]), the clock ([`now`]) until
//! the clocks are injected, and the runner ([`blocking`]) that takes a
//! future to its end for a program that is not async.

mod connect;
mod listen;
pub mod safe_hosts;
mod unread;

pub use connect::{Addrs, Https, Resolver, Tuning, host_of, https, https_only, https_tuned};
pub use listen::{
    CONNECTIONS_LEAST, HEAD_TIME, IDLE_TIME, Limits, MODEL_EACH, MODEL_MOST, Place, Places,
    REFUSAL_TIME, REFUSALS_MOST, RELAY_KEPT, RELAY_MOST, Seen, TOO_MANY, WORKSHOP_KEPT,
    WORKSHOP_MOST, accepted, refusal, serve,
};

pub use unread::{LEAST, PERIOD, Unread, small_send_buffer};

/// Runs `work` to its end, for a program that is not async: on a thread and a
/// runtime of its own, so it may be called from inside another runtime too.
/// Nothing is kept between calls, so a connection never outlives the runtime
/// it was made on. None when no runtime could be made or `work` panicked.
/// Public for `provision::downloads::fetch`, which must run its GET the
/// same way: from a `#[tokio::main]` program, where building a runtime of
/// one's own panics.
pub fn blocking<T: Send>(work: impl Future<Output = T> + Send) -> Option<T> {
    std::thread::scope(|s| {
        s.spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            Some(rt.block_on(work))
        })
        .join()
        .ok()
        .flatten()
    })
}

/// Seconds since the epoch, 0 before it.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
