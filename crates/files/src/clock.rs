//! The time a [`Lock`](crate::Lock) waits by. In tests of this crate, and with
//! its feature `fakes`, a thread can pause it: a sleep then takes no time and
//! moves the clock on by as much.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

#[cfg(any(test, feature = "fakes"))]
thread_local! {
    static PAUSED: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// The time since some moment before the first ask.
pub(crate) fn now() -> Duration {
    #[cfg(any(test, feature = "fakes"))]
    if let Some(at) = PAUSED.get() {
        return at;
    }
    START.elapsed()
}

pub(crate) fn sleep(time: Duration) {
    #[cfg(any(test, feature = "fakes"))]
    if let Some(at) = PAUSED.get() {
        return PAUSED.set(Some(at + time));
    }
    std::thread::sleep(time);
}

/// What `run` answers with this thread's clock paused, and how long it slept by
/// that clock.
#[cfg(any(test, feature = "fakes"))]
pub fn paused<T>(run: impl FnOnce() -> T) -> (T, Duration) {
    PAUSED.set(Some(Duration::ZERO));
    let done = run();
    (done, PAUSED.take().unwrap_or_default())
}
