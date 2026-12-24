//! A paused clock beside real sockets.

use std::future::Future;
use std::time::Duration;

/// What `io` gives, with the paused clock of the runtime standing still
/// meanwhile.
///
/// A paused clock goes on to its next time as soon as no task has work, and
/// the bytes under way in a real socket are no work it knows of. On a busy
/// host it so passes a time the other end would have kept. It stands while a
/// blocking task runs, so one runs as long as `io` does. After a minute of
/// real time the clock goes on again, so that a time inside `io` ends a test
/// whose bytes never come.
pub async fn standing<T>(io: impl Future<Output = T>) -> T {
    let (end, ended) = std::sync::mpsc::channel::<()>();
    let held = tokio::task::spawn_blocking(move || {
        let _ = ended.recv_timeout(Duration::from_secs(60));
    });
    let got = io.await;
    drop(end);
    held.await.expect("the clock stood");
    got
}
