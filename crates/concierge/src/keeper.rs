//! The gate's rounds, and what the operator sees of them. The gate lives in
//! the server and `stats` is another process, so what is not noted here is not
//! seen.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use crate::gate::{Rounds, State};
use crate::reach::Live;
use crate::store::Store;
use crate::web::{Log, wall_clock};

/// What a gate's state is called in the store and the log.
fn gate_word(state: &State) -> (bool, &str) {
    match state {
        State::Open { .. } => (true, "open"),
        State::Closed { why, .. } => (false, why),
    }
}

struct Keeper {
    live: Arc<Live>,
    store: Arc<Store>,
    factories: Vec<String>,
    log: Log,
    /// The word last logged for each factory, so a log line is a change.
    last: BTreeMap<String, String>,
}

impl Keeper {
    fn until_next(&self, rounds: Rounds, now: i64) -> Duration {
        let states: Vec<State> = self.factories.iter().map(|f| self.live.state(f)).collect();
        let secs = rounds.after(&states, self.live.renews(), now);
        Duration::from_secs(u64::try_from(secs).unwrap_or(0))
    }

    fn note(&mut self, now: i64) {
        for factory in &self.factories {
            let state = self.live.state(factory);
            let (open, word) = gate_word(&state);
            if self.last.get(factory).is_none_or(|w| w != word) {
                (self.log)(&format!("{factory} gate {word}"));
                self.last.insert(factory.clone(), word.to_owned());
            }
            if self.store.note_gate(factory, open, word, now).is_err() {
                (self.log)(&format!("{factory} store-failed"));
            }
        }
    }
}

/// The gate, at start and in `rounds`, and what a recheck closes between
/// rounds, so `stats` and the log cannot say open while requests hear closed.
/// Passes real times: `Live::state` holds them against the wall clock.
pub async fn keep_gate(
    live: Arc<Live>,
    store: Arc<Store>,
    factories: Vec<String>,
    rounds: Rounds,
    log: Log,
) {
    let mut keeper = Keeper {
        live,
        store,
        factories,
        log,
        last: BTreeMap::new(),
    };
    loop {
        let now = wall_clock()();
        keeper.live.check(now).await;
        keeper.note(now);
        let next = Instant::now() + keeper.until_next(rounds, now);
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(next) => break,
                () = keeper.live.closed_outside_a_round() => keeper.note(wall_clock()()),
            }
        }
    }
}
