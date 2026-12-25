//! Where a sign-in's code is traded: on a thread of its own, so that a
//! trade that waits takes none of the pool the passes to the code host run
//! on. How many there are is the sign-in's own bound
//! ([`workshop_auth::TRADES_MAX`], and [`workshop_auth::TRADES_EACH`] for
//! one address).

use workshop_auth::Trade;

/// What `work` answers, run on a thread of its own that holds `place` until
/// `work` ends, also when nobody waits for it any more. None when it ended
/// in a panic or no thread was to be had.
pub(super) async fn run<T: Send + 'static>(
    place: Trade,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (answer, answered) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("sign-in".to_owned())
        .spawn(move || {
            let got = work();
            // Given back first: whoever reads the answer finds it free.
            drop(place);
            let _ = answer.send(got);
        })
        .ok()?;
    answered.await.ok()
}
