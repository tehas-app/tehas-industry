//! The rate-limit hold, on the ledger: these were the twins of
//! `tests/it/limit.rs`, the App's client's tests, which went at I4 slice 23
//! with these covering them. Once GitHub says a pool is spent, the holder's
//! calls on that pool are held with no request until the `until` GitHub
//! gave, each other pool and each other holder still asks, and the notice
//! says until when. Here the hold is the `Watch` over a file ledger, read
//! against a clock the test moves. `Watch` and `FileLedger` are the crate's
//! own, so these live beside the ports rather than in `tests/it`.
//!
//! Pools in the ports' words: REST is `Calls`, GraphQL is `Priced`.

use std::sync::{Arc, Mutex};

use tehas_ports::fake::Clock;
use tehas_ports::{
    AccountId, At, HealthState, Holder, HolderId, HostId, Ledger, Outcome, Pool, Realm, SiteId,
    Whose,
};
use testing::TestDir;

use super::super::health::Watch;
use super::super::ledger::FileLedger;
use super::super::notices::StderrNotices;

/// The factory's holder: the App's installation.
fn ours() -> Holder {
    Holder::Ours(HolderId::new("app-1"))
}

/// A person's token: a holder with budgets of its own.
fn person() -> Holder {
    Holder::Person(AccountId::new("p"))
}

/// What the watch's notices wrote.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Lines {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Lines {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

/// A watch over a file ledger in a folder of its own, its clock standing
/// still until the test moves it, and what its notices said.
struct Held {
    _dir: TestDir,
    clock: Clock,
    ledger: Arc<FileLedger>,
    host: HostId,
    watch: Watch,
    said: Lines,
}

impl Held {
    fn new() -> Held {
        let dir = TestDir::new("gh-ledger-holds");
        let clock = Clock::new(At::new(1_800_000_000));
        let now = clock.clone();
        let ledger = Arc::new(FileLedger::new(dir.path(), Arc::new(move || now.now())));
        let said = Lines::default();
        let host = HostId::new("github.com");
        let now = clock.clone();
        let watch = Watch::new(
            host.clone(),
            Realm::CodeHost,
            SiteId::new("acme/web"),
            ledger.clone(),
            Arc::new(StderrNotices::to(Box::new(said.clone()), Arc::default())),
            Arc::new(move || now.now()),
        );
        Held {
            _dir: dir,
            clock,
            ledger,
            host,
            watch,
            said,
        }
    }

    /// One call by `holder` on `pool` that went out and was answered `seen`.
    fn answered(&self, holder: &Holder, pool: Pool, seen: &Result<(), Outcome>) {
        let a = self.watch.before(holder, &[pool], None).unwrap();
        self.watch.went_out(a, seen);
    }

    /// The answer made with no request, if the call is held.
    fn held(&self, holder: &Holder, pool: Pool) -> Option<Outcome> {
        match self.watch.before(holder, &[pool], None) {
            Ok(a) => {
                a.unsent();
                None
            }
            Err(o) => Some(o),
        }
    }

    fn at(&self, secs: i64) {
        self.clock.set(At::new(secs));
    }
}

/// The twin of `a_spent_rest_budget_holds_rest_calls_until_the_reset`.
#[test]
fn a_spent_calls_pool_holds_its_calls_until_the_reset() {
    let h = Held::new();
    let reset = h.clock.now().secs() + 600;
    let spent = Outcome::Spent {
        pool: Pool::Calls,
        until: At::new(reset),
    };
    h.answered(&ours(), Pool::Calls, &Err(spent.clone()));

    // The ledger keeps it, and the notice says until when.
    assert!(matches!(
        h.ledger
            .health(&h.host, &Whose::Pool(ours(), Pool::Calls)),
        Ok(HealthState::Spent { pool: Pool::Calls, until }) if until.secs() == reset
    ));
    let said = h.said.text();
    assert!(said.contains("is spent until "), "{said}");
    assert!(said.ends_with(" UTC\n"), "{said}");

    // Held: answered with no attempt, so no request goes out.
    assert_eq!(h.held(&ours(), Pool::Calls), Some(spent.clone()));

    // GraphQL has a pool of its own and still asks; its good answer does
    // not end the hold.
    assert_eq!(h.held(&ours(), Pool::Priced), None);
    h.answered(&ours(), Pool::Priced, &Ok(()));
    assert_eq!(h.held(&ours(), Pool::Calls), Some(spent.clone()));

    // A person's token has a budget of its own too.
    assert_eq!(h.held(&person(), Pool::Calls), None);
    h.answered(&person(), Pool::Calls, &Ok(()));
    assert_eq!(h.held(&ours(), Pool::Calls), Some(spent.clone()));

    // A second before the reset the hold stands.
    h.at(reset - 1);
    assert_eq!(h.held(&ours(), Pool::Calls), Some(spent));

    // At the reset, the calls go out again.
    h.at(reset);
    h.answered(&ours(), Pool::Calls, &Ok(()));
    assert_eq!(h.held(&ours(), Pool::Calls), None);
}

/// The twin of `a_rate_limited_graphql_answer_holds_graphql_until_the_reset`.
#[test]
fn a_spent_priced_pool_holds_queries_until_the_reset() {
    let h = Held::new();
    let reset = h.clock.now().secs() + 600;
    let spent = Outcome::Spent {
        pool: Pool::Priced,
        until: At::new(reset),
    };
    h.answered(&ours(), Pool::Priced, &Err(spent.clone()));
    assert_eq!(h.held(&ours(), Pool::Priced), Some(spent.clone()));

    // REST still asks.
    assert_eq!(h.held(&ours(), Pool::Calls), None);
    h.answered(&ours(), Pool::Calls, &Ok(()));

    h.at(reset - 1);
    assert_eq!(h.held(&ours(), Pool::Priced), Some(spent));

    h.at(reset);
    assert_eq!(h.held(&ours(), Pool::Priced), None);
}
