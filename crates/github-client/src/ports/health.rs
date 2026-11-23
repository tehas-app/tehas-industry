//! How the adapter keeps a host's health in the `Ledger` and says each
//! change once through `Notices`: `Watch`, one per site.
//!
//! A call asks `Watch::before` first. Past the pass's deadline, or on a
//! pool the ledger holds spent for its holder, it answers at once, with no
//! request, and nothing of that answer reaches the ledger. Otherwise it
//! hands back an `Attempt`, and only an attempt that went out to GitHub is
//! given back with its answer (`Watch::went_out`): the answer goes to
//! `next` once for each key `keys` names, and a notice is said only when its
//! `swap_health` wins, so many processes say one change once. An answer the
//! adapter made without sending (a kept token, a refused set) is never
//! given. `Unavailable(Broken)` is GitHub answering that a job it reports
//! ended in error: the host is up, so it counts as no outage and is kept
//! as no failure.
//!
//! A ledger that cannot be read or written never reads as healthy: the
//! check reads it as failing (`Checked::Down`), and a change seen while it
//! is down is still said (its notice as if the swap had won, from
//! `Healthy`), with one `LedgerDown` notice. A call is not held because
//! the ledger is down: GitHub answers a spent pool itself.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tehas_ports::{
    At, Budget, Failure, Got, Health, HealthState, Holder, HostId, Ledger, LedgerDown, Notice,
    Notices, Outcome, Passing, Pool, Realm, Sent, SiteId, Whose, keys, next,
};

use crate::HeaderMap;
use crate::meter::Headers;

/// How many seconds of failed calls the ledger keeps: the check's window.
pub(crate) const FAILURES_KEPT: u32 = 600;

/// The time, from the caller: the laws and the tests give their own.
pub(crate) type Clock = Arc<dyn Fn() -> At + Send + Sync>;

/// What one site keeps its health through: the host and realm its notices
/// name, the project its failures are kept for, the ledger and the sink
/// shared with the rest of the program, and the clock.
pub(crate) struct Watch {
    host: HostId,
    realm: Realm,
    site: SiteId,
    ledger: Arc<dyn Ledger>,
    notices: Arc<dyn Notices>,
    clock: Clock,
    told_down: AtomicBool,
}

/// A call `Watch::before` let through: whose it is and the pools it draws
/// on. Given back to `Watch::went_out` only when its request went out.
#[must_use = "an attempt that went out is given back to `Watch::went_out`"]
pub(crate) struct Attempt {
    holder: Holder,
    drew: Vec<Pool>,
}

/// The host's health as a reader of the ledger sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Checked {
    /// Calls go through.
    Healthy,
    /// The ledger keeps an outage of the host.
    Failing(HealthState),
    /// The ledger cannot be read: read as failing, never as healthy.
    Down,
}

impl Checked {
    pub(crate) fn is_healthy(&self) -> bool {
        matches!(self, Checked::Healthy)
    }
}

impl Watch {
    pub(crate) fn new(
        host: HostId,
        realm: Realm,
        site: SiteId,
        ledger: Arc<dyn Ledger>,
        notices: Arc<dyn Notices>,
        clock: Clock,
    ) -> Watch {
        Watch {
            host,
            realm,
            site,
            ledger,
            notices,
            clock,
            told_down: AtomicBool::new(false),
        }
    }

    /// The answer made with no request, or the attempt to send. Past
    /// `deadline` it is `Unavailable { Timeout, sent: No }`; on a pool of
    /// `drew` the ledger holds spent for `holder` until later, that
    /// `Spent`.
    pub(crate) fn before(
        &self,
        holder: &Holder,
        drew: &[Pool],
        deadline: Option<At>,
    ) -> Result<Attempt, Outcome> {
        let now = (self.clock)();
        if deadline.is_some_and(|d| now >= d) {
            return Err(Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::No,
            });
        }
        for &pool in drew {
            let whose = Whose::Pool(holder.clone(), pool);
            match self.ledger.health(&self.host, &whose) {
                Ok(HealthState::Spent { pool: p, until }) if p == pool && now < until => {
                    return Err(Outcome::Spent { pool, until });
                }
                Ok(_) => {}
                Err(LedgerDown) => self.ledger_down(now),
            }
        }
        Ok(Attempt {
            holder: holder.clone(),
            drew: drew.to_vec(),
        })
    }

    /// Give the answer of an attempt that went out to each state `keys`
    /// names, say each notice whose swap wins, and keep a failure of the
    /// supplier.
    pub(crate) fn went_out(&self, attempt: Attempt, seen: &Result<(), Outcome>) {
        let now = (self.clock)();
        for whose in keys(&attempt.holder, seen, &attempt.drew) {
            match self.ledger.health(&self.host, &whose) {
                Ok(was) => {
                    let (new, notice) = next(&self.host, &whose, self.realm, now, &was, seen);
                    if new == was {
                        continue;
                    }
                    match self.ledger.swap_health(&self.host, &whose, &was, &new) {
                        Ok(true) => self.say(notice),
                        // Another process changed it first, and says its own.
                        Ok(false) => {}
                        Err(LedgerDown) => {
                            self.say(notice);
                            self.ledger_down(now);
                        }
                    }
                }
                Err(LedgerDown) => {
                    let healthy = HealthState::Healthy;
                    let (_, notice) = next(&self.host, &whose, self.realm, now, &healthy, seen);
                    self.say(notice);
                    self.ledger_down(now);
                }
            }
        }
        if let Err(o) = seen
            && kept_failure(o, &attempt.holder)
        {
            let f = Failure::new(now, self.site.clone(), o.clone());
            if self.ledger.failed(&self.host, f, FAILURES_KEPT).is_err() {
                self.ledger_down(now);
            }
        }
    }

    /// Keep what GitHub's rate-limit headers on an answer say is left of
    /// `holder`'s `pool`. False when the answer has no such headers.
    pub(crate) fn budget_seen(
        &self,
        holder: &Holder,
        pool: Pool,
        headers: &HeaderMap,
    ) -> Result<bool, LedgerDown> {
        let Some(h) = Headers::of(headers) else {
            return Ok(false);
        };
        let left = u32::try_from(h.remaining.max(0)).unwrap_or(u32::MAX);
        let b = Budget::new(left, At::new(h.reset));
        match self.ledger.put_budget(&self.host, holder, pool, b) {
            Ok(()) => Ok(true),
            Err(LedgerDown) => {
                self.ledger_down((self.clock)());
                Err(LedgerDown)
            }
        }
    }

    /// The host's health in the ledger.
    pub(crate) fn check(&self) -> Checked {
        match self.ledger.health(&self.host, &Whose::Host) {
            Ok(HealthState::Healthy) => Checked::Healthy,
            Ok(s) => Checked::Failing(s),
            Err(LedgerDown) => Checked::Down,
        }
    }

    fn say(&self, notice: Option<Notice>) {
        if let Some(n) = notice {
            self.notices.notice(n);
        }
    }

    /// `Health::LedgerDown`, once for this watch; the sink says it once a
    /// program.
    fn ledger_down(&self, now: At) {
        if self.told_down.swap(true, Ordering::Relaxed) {
            return;
        }
        self.notices.notice(Notice::new(
            self.host.clone(),
            Whose::Host,
            self.realm,
            Health::LedgerDown,
            now,
        ));
    }
}

impl Attempt {
    /// The call answered without sending after all: nothing is seen.
    pub(crate) fn unsent(self) {}
}

/// A failure of the supplier, kept for the check: an outage, a spent pool,
/// or the factory's own sign-out. An odd answer, `Unavailable(Broken)` (the
/// host answered) and another holder's sign-out are not.
fn kept_failure(o: &Outcome, holder: &Holder) -> bool {
    match o {
        Outcome::Unavailable { why, .. } => *why != Passing::Broken,
        Outcome::Spent { .. } => true,
        Outcome::SignedOut => matches!(holder, Holder::Ours(_)),
        _ => false,
    }
}

/// The answer of a call, as `next` reads it.
pub(crate) fn seen<T>(answer: &Got<T>) -> Result<(), Outcome> {
    answer.as_ref().map(|_| ()).map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HeaderValue;
    use crate::ports::ledger::{DIR, FileLedger};
    use std::num::{NonZeroU32, NonZeroU64};
    use tehas_ports::fake::{FakeSite, MemoryTokens, NoticeLog, World};
    use tehas_ports::laws::{self, health::Wiring};
    use tehas_ports::*;
    use testing::TestDir;

    const C: Caller = Caller::new("test.health");

    /// The factory's holder on the host.
    fn ours() -> Holder {
        Holder::Ours(HolderId::new("app-1"))
    }

    fn ok(law: laws::Law) {
        if let Err(e) = law {
            panic!("{}: {}", e.law, e.what);
        }
    }

    /// A `Watch` over a file ledger in a folder of its own, a world's
    /// clock, and a sink the laws read.
    struct Wired {
        world: World,
        dir: TestDir,
        ledger: Arc<FileLedger>,
        sink: Arc<NoticeLog>,
        host: HostId,
        watch: Arc<Watch>,
    }

    impl Wired {
        fn new(world: World) -> Wired {
            let dir = TestDir::new("gh-health");
            let ledger = Arc::new(FileLedger::new(dir.path()));
            let sink = Arc::new(NoticeLog::new());
            let host = HostId::new("github.com");
            let clock = world.clock();
            let watch = Arc::new(Watch::new(
                host.clone(),
                Realm::CodeHost,
                SiteId::new("fake/project"),
                ledger.clone(),
                sink.clone(),
                Arc::new(move || clock.now()),
            ));
            Wired {
                world,
                dir,
                ledger,
                sink,
                host,
                watch,
            }
        }

        fn wiring<'a>(&'a self, requests: &'a dyn Fn() -> u32) -> Wiring<'a> {
            Wiring {
                ledger: self.ledger.as_ref(),
                sink: self.sink.as_ref(),
                host: &self.host,
                requests,
            }
        }

        fn requests(&self) -> u32 {
            u32::try_from(self.world.sent()).unwrap()
        }

        fn gated<H: ?Sized>(&self, inner: Box<H>, deadline: Option<At>) -> Gated<H> {
            Gated {
                inner,
                watch: self.watch.clone(),
                world: self.world.clone(),
                deadline,
            }
        }

        fn told(&self) -> Vec<Health> {
            self.sink.all().into_iter().map(|n| n.what).collect()
        }
    }

    /// A handle of the fake site behind a `Watch`, as the adapter's will
    /// be: the watch answers first, and an answer is given back only when
    /// the world logged a request for it. The laws call `ticket`, `token`
    /// and `token_over`; the rest pass straight through.
    struct Gated<H: ?Sized> {
        inner: Box<H>,
        watch: Arc<Watch>,
        world: World,
        deadline: Option<At>,
    }

    impl<H: ?Sized> Gated<H> {
        fn call<T>(&mut self, drew: &[Pool], f: impl FnOnce(&mut H) -> Got<T>) -> Got<T> {
            let attempt = self.watch.before(&ours(), drew, self.deadline)?;
            let sent = self.world.sent();
            let answer = f(&mut self.inner);
            if self.world.sent() == sent {
                attempt.unsent();
            } else {
                self.watch.went_out(attempt, &seen(&answer));
            }
            answer
        }
    }

    impl<H: Reports + ?Sized> Reports for Gated<H> {
        fn take_reports(&mut self) -> Vec<Report> {
            self.inner.take_reports()
        }
    }

    impl<H: Cites + ?Sized> Cites for Gated<H> {
        fn cite(&self, what: &Cite) -> String {
            self.inner.cite(what)
        }
    }

    impl Tickets for Gated<dyn Tickets + Send> {
        fn ticket(
            &mut self,
            key: &TicketKey,
            depth: Depth,
            history: Option<Window>,
        ) -> Got<Ticket> {
            // A ticket read is a GraphQL query: the priced pool.
            self.call(&[Pool::Priced], |h| h.ticket(key, depth, history))
        }
        fn what_is(&mut self, number: NonZeroU64) -> Got<Item> {
            self.inner.what_is(number)
        }
        fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
            self.inner.what_are(numbers)
        }
        fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
            self.inner.list(filter, bound)
        }
        fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
            self.inner.several(keys)
        }
        fn history(
            &mut self,
            key: &TicketKey,
            window: Window,
            only: Option<&[HappenedKind]>,
        ) -> Got<Took<TicketEvent>> {
            self.inner.history(key, window, only)
        }
        fn notes(&mut self, key: &TicketKey, window: Window) -> Got<Took<Comment>> {
            self.inner.notes(key, window)
        }
        fn note_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
            self.inner.note_edits(id, bound)
        }
        fn blockers(&mut self, key: &TicketKey) -> Got<Whole<Blocker>> {
            self.inner.blockers(key)
        }
        fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
            self.inner.parts(key)
        }
        fn closed_since(&mut self, since: At, bound: Bound) -> Got<Whole<ClosedTicket>> {
            self.inner.closed_since(since, bound)
        }
        fn search(
            &mut self,
            words: &str,
            within: Within,
            open: Option<bool>,
            first: NonZeroU32,
        ) -> Got<Took<TicketDigest>> {
            self.inner.search(words, within, open, first)
        }
        fn filed_by(&mut self, by: &AccountId, since: At, bound: Bound) -> Got<Whole<Filed>> {
            self.inner.filed_by(by, since, bound)
        }
        fn find_marked(
            &mut self,
            mark: &Mark,
            kind: &MarkerKind,
            key: &MarkerKey,
            open: Option<bool>,
        ) -> Got<Whole<TicketKey>> {
            self.inner.find_marked(mark, kind, key, open)
        }
        fn kinds(&mut self) -> Got<Whole<Kind>> {
            self.inner.kinds()
        }
        fn targets(&mut self, bound: Bound) -> Got<Whole<Target>> {
            self.inner.targets(bound)
        }
        fn members(&mut self, target: &TargetId, bound: Bound) -> Got<Whole<TicketDigest>> {
            self.inner.members(target, bound)
        }
        fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
            self.inner.changed(since)
        }
        fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
            self.inner.delta(from, bound)
        }
        fn new_ticket_link(&self, title: &str, text: &str) -> WebLink {
            self.inner.new_ticket_link(title, text)
        }
    }

    impl Identity for Gated<dyn Identity + Send> {
        fn me(&mut self) -> Got<Account> {
            self.inner.me()
        }
        fn standing(&mut self, who: &AccountId) -> Got<Standing> {
            self.inner.standing(who)
        }
        fn account(&mut self, who: &AccountId) -> Got<Account> {
            self.inner.account(who)
        }
        fn account_by_login(&mut self, login: &Login) -> Got<Account> {
            self.inner.account_by_login(login)
        }
        fn is_organisation(&mut self, name: &Login) -> Got<bool> {
            self.inner.is_organisation(name)
        }
        fn assignable(&mut self, who: &AccountId) -> Got<bool> {
            self.inner.assignable(who)
        }
        // A token is answered from the store first, with no pool drawn on;
        // a mint's request is the transport's to meter.
        fn token(&mut self, scope: Scope) -> Got<Token> {
            self.call(&[], |h| h.token(scope))
        }
        fn token_over(&mut self, scope: Scope, projects: &[ProjectName]) -> Got<Token> {
            self.call(&[], |h| h.token_over(scope, projects))
        }
        fn sign_in_link(&self, state: &SignInState) -> WebLink {
            self.inner.sign_in_link(state)
        }
        fn signed_in(&mut self, code: &SignInCode) -> Got<(Account, Secret)> {
            self.inner.signed_in(code)
        }
    }

    fn reader() -> Actor {
        Actor::Ours(Scope::Read)
    }

    #[test]
    fn health_held_calls_raise_no_recovered() {
        let wired = Wired::new(World::new().ticket(1, |t| t.title("a")));
        let site = FakeSite::new(&wired.world);
        let mut h = wired.gated(site.tickets(&reader(), C).unwrap(), None);
        ok(laws::health::held_calls_raise_no_recovered(
            &mut h,
            &wired.world.key(1),
            wired.wiring(&|| wired.requests()),
            &ours(),
            Pool::Priced,
            wired.world.now(),
        ));
        assert_eq!(wired.requests(), 0, "a held call sends nothing");
    }

    #[test]
    fn health_past_the_deadline_raises_no_unavailable() {
        let wired = Wired::new(World::new().ticket(1, |t| t.title("a")));
        let site = FakeSite::new(&wired.world);
        let now = wired.world.now();
        let mut h = wired.gated(site.tickets(&reader(), C).unwrap(), Some(now));
        ok(laws::health::past_the_deadline_raises_no_unavailable(
            &mut h,
            &wired.world.key(1),
            wired.wiring(&|| wired.requests()),
        ));
        assert_eq!(wired.requests(), 0);
    }

    fn good_token(w: &World, secret: &str) -> Token {
        Token::new(Secret::new(secret), At::new(w.now().secs() + 3600))
    }

    #[test]
    fn health_a_kept_token_raises_no_recovered() {
        let wired = Wired::new(World::new());
        let tokens = Arc::new(MemoryTokens::new(wired.world.clock()));
        let covers = Covers::Site(SiteId::new("fake/project"));
        tokens.seed(covers, Scope::Cycle, good_token(&wired.world, "kept"));
        let site = FakeSite::new(&wired.world).with_tokens(tokens);
        let mut h = wired.gated(site.identity(&Actor::Ours(Scope::Full), C).unwrap(), None);
        ok(laws::health::a_kept_token_raises_no_recovered(
            &mut h,
            wired.wiring(&|| wired.requests()),
            Scope::Cycle,
            wired.world.now(),
        ));
        assert_eq!(wired.requests(), 0);
    }

    #[test]
    fn health_an_expired_token_raises_no_recovered() {
        // A kept token past its time, on a site that cannot mint.
        let wired = Wired::new(World::new());
        let tokens = Arc::new(MemoryTokens::new(wired.world.clock()));
        let covers = Covers::Site(SiteId::new("fake/project"));
        let old = Token::new(Secret::new("old"), At::new(wired.world.now().secs() - 1));
        tokens.seed(covers, Scope::Cycle, old);
        let site = FakeSite::new(&wired.world).with_tokens(tokens).keyless();
        let mut h = wired.gated(site.identity(&Actor::Ours(Scope::Full), C).unwrap(), None);
        ok(laws::health::an_expired_token_raises_no_recovered(
            &mut h,
            wired.wiring(&|| wired.requests()),
            Scope::Cycle,
            wired.world.now(),
        ));
        assert_eq!(wired.requests(), 0);
        // A given token that ran out after its handle was made.
        let w = World::new();
        let soon = good_token(&w, "handed-in");
        let wired = Wired::new(w.given("soon", Scope::Cycle, soon));
        let site = FakeSite::new(&wired.world);
        let given = Actor::Given(PersonKey::new("soon"));
        let mut h = wired.gated(site.identity(&given, C).unwrap(), None);
        wired.world.advance(3601);
        ok(laws::health::an_expired_token_raises_no_recovered(
            &mut h,
            wired.wiring(&|| wired.requests()),
            Scope::Cycle,
            wired.world.now(),
        ));
        assert_eq!(wired.requests(), 0);
    }

    #[test]
    fn health_an_out_of_set_token_raises_no_recovered() {
        let wired = Wired::new(World::new().grant(&["fake/project", "fake/other"]));
        let site = FakeSite::new(&wired.world);
        let mut h = wired.gated(site.identity(&Actor::Ours(Scope::Full), C).unwrap(), None);
        let wider = [
            ProjectName::new("fake/project"),
            ProjectName::new("fake/elsewhere"),
        ];
        ok(laws::health::an_out_of_set_token_raises_no_recovered(
            &mut h,
            wired.wiring(&|| wired.requests()),
            Scope::Agent,
            &wider,
            wired.world.now(),
        ));
        assert_eq!(wired.requests(), 0);
    }

    fn down(why: Passing) -> Result<(), Outcome> {
        Err(Outcome::Unavailable {
            why,
            sent: Sent::Maybe,
        })
    }

    fn broken() -> Result<(), Outcome> {
        down(Passing::Broken)
    }

    /// One attempt by the factory's holder on `drew`, answered `seen`.
    fn attempt(wired: &Wired, drew: &[Pool], seen: &Result<(), Outcome>) {
        let a = wired.watch.before(&ours(), drew, None).unwrap();
        wired.watch.went_out(a, seen);
    }

    // An outage is said once, by its first attempt, and its end once.
    #[test]
    fn an_outage_and_its_end_are_said_once() {
        let wired = Wired::new(World::new());
        for _ in 0..3 {
            attempt(&wired, &[Pool::Calls], &down(Passing::Server));
        }
        assert_eq!(wired.told(), [Health::Unavailable(Passing::Server)]);
        assert!(matches!(wired.watch.check(), Checked::Failing(_)));
        attempt(&wired, &[Pool::Calls], &Ok(()));
        attempt(&wired, &[Pool::Calls], &Ok(()));
        assert_eq!(
            wired.told(),
            [Health::Unavailable(Passing::Server), Health::Recovered]
        );
        assert_eq!(wired.watch.check(), Checked::Healthy);
        let kept = wired.ledger.failures(&wired.host, At::new(0)).unwrap();
        assert_eq!(kept.len(), 3, "each failed attempt is kept: {kept:?}");
    }

    // `Unavailable(Broken)` is GitHub answering: the host is up. It starts
    // no outage, ends one, and is kept as no failure.
    #[test]
    fn broken_means_the_host_is_up() {
        let wired = Wired::new(World::new());
        attempt(&wired, &[Pool::Calls], &broken());
        assert!(wired.told().is_empty(), "{:?}", wired.told());
        assert_eq!(wired.watch.check(), Checked::Healthy);
        attempt(&wired, &[Pool::Calls], &down(Passing::Timeout));
        attempt(&wired, &[Pool::Calls], &broken());
        assert_eq!(
            wired.told(),
            [Health::Unavailable(Passing::Timeout), Health::Recovered]
        );
        assert_eq!(wired.watch.check(), Checked::Healthy);
        let kept = wired.ledger.failures(&wired.host, At::new(0)).unwrap();
        assert_eq!(kept.len(), 1, "only the timeout is kept: {kept:?}");
    }

    // A spent pool is the pool's, said once; its calls are then held with
    // no request until `until`, and a held call feeds nothing.
    #[test]
    fn a_spent_pool_holds_its_calls_until_it_resets() {
        let wired = Wired::new(World::new());
        let until = At::new(wired.world.now().secs() + 60);
        let spent = Err(Outcome::Spent {
            pool: Pool::Search,
            until,
        });
        attempt(&wired, &[Pool::Search], &spent);
        assert_eq!(
            wired.told(),
            [Health::Spent {
                pool: Pool::Search,
                until
            }]
        );
        let held = wired.watch.before(&ours(), &[Pool::Search], None).map(drop);
        assert_eq!(held, spent);
        // Another pool is not held.
        assert!(wired.watch.before(&ours(), &[Pool::Calls], None).is_ok());
        wired.world.advance(60);
        attempt(&wired, &[Pool::Search], &Ok(()));
        assert_eq!(wired.told().len(), 2);
        assert_eq!(wired.told()[1], Health::Recovered);
    }

    fn tear(wired: &Wired) {
        let dir = wired.dir.path();
        let _ = std::fs::create_dir(dir.join(DIR));
        std::fs::write(dir.join(DIR).join("github.com.json"), "{\"version\":1,").unwrap();
        assert_eq!(
            wired.ledger.health(&wired.host, &Whose::Host),
            Err(LedgerDown)
        );
    }

    // A ledger that cannot be read reads as failing, never healthy; an
    // outage seen meanwhile is still said, with one `LedgerDown`; the call
    // itself is not held.
    #[test]
    fn a_ledger_that_is_down_reads_as_failing_and_still_says_the_change() {
        let wired = Wired::new(World::new());
        tear(&wired);
        assert_eq!(wired.watch.check(), Checked::Down);
        assert!(!wired.watch.check().is_healthy());
        for _ in 0..2 {
            attempt(&wired, &[Pool::Calls], &down(Passing::Unreachable));
        }
        let told = wired.told();
        assert!(told.contains(&Health::Unavailable(Passing::Unreachable)));
        let n = told.iter().filter(|h| **h == Health::LedgerDown).count();
        assert_eq!(n, 1, "{told:?}");
        // A good answer while it is down says no recovery it cannot know.
        attempt(&wired, &[Pool::Calls], &Ok(()));
        assert!(!wired.told().contains(&Health::Recovered));
    }

    #[test]
    fn the_rate_limit_headers_feed_the_budget() {
        let wired = Wired::new(World::new());
        let mut headers = HeaderMap::new();
        for (k, v) in [
            ("x-ratelimit-used", "4990"),
            ("x-ratelimit-remaining", "10"),
            ("x-ratelimit-limit", "5000"),
            ("x-ratelimit-reset", "1800000000"),
        ] {
            headers.insert(k, HeaderValue::from_static(v));
        }
        assert_eq!(
            wired.watch.budget_seen(&ours(), Pool::Calls, &headers),
            Ok(true)
        );
        assert_eq!(
            wired.ledger.budget(&wired.host, &ours(), Pool::Calls),
            Ok(Some(Budget::new(10, At::new(1_800_000_000))))
        );
        assert_eq!(
            wired
                .watch
                .budget_seen(&ours(), Pool::Calls, &HeaderMap::new()),
            Ok(false)
        );
        tear(&wired);
        assert_eq!(
            wired.watch.budget_seen(&ours(), Pool::Calls, &headers),
            Err(LedgerDown)
        );
        assert_eq!(wired.told(), [Health::LedgerDown]);
    }
}
