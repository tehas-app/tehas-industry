//! The workshop's read gate (tehas-app/tehas-industry#2943): what is read of a
//! factory follows that factory's repository, the way the Obeya room's check
//! does. What is shown of a public repository is for anybody, but for the chat,
//! which is for people signed in whatever the repository is. Of a private one
//! only a person hears who may read the repository. What the code host cannot
//! tell refuses as well, so nothing is answered on a guess.
//!
//! A press follows it as well ([`App::press_gate`]).

use std::collections::{BTreeSet, HashMap};

use super::*;
#[cfg(test)]
use tests::now;
use ticket_acts::KEEP;
use tokio::sync::watch;
use workshop_auth::Served;
use workshop_sync::obeya::NOT_A_READER;

/// The factories this workshop is on for, as the gate's [`ticket_acts::Env`]
/// sees them: the board's word, never Obeya's, since the pages stand
/// whether or not Obeya is on for a factory (#2943).
struct OnFor(BTreeSet<String>);

impl Served for OnFor {
    fn serves(&self, factory: &str) -> bool {
        self.0.contains(factory)
    }
    fn not_on(&self) -> &'static str {
        NOTHING_HERE
    }
}

/// Whether somebody may read a factory's repository, as [`App::reads`] says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reads {
    Yes,
    No,
    /// It could not be found out about a person.
    Unsure,
    /// There is no factory of this name. Only a person hears it.
    NoFactory,
    /// It cannot be found out, and asking again tells no more: the code host
    /// refuses the question, or nothing reaches it. [`App::reads`] says
    /// `Unsure` of it, and [`App::shut`] why.
    Shut,
    /// The code host takes the person's token no more, and the sign-in that
    /// held it has ended.
    SignedOut,
}

/// How long [`App::reads`] waits for the code host.
const READS_WAIT: Duration = Duration::from_secs(8);
/// How long one question of it may take. Its answer is kept for the next.
pub(super) const READS_ASKING: Duration = Duration::from_secs(30);

/// Who a question is about, by [`auth::Person::key`], and the factory.
type About = (String, String);

/// Marks the refusal of a page of which nobody could find out who may read it:
/// it says nothing of the person. It stays in the server.
#[derive(Clone, Copy)]
struct InDoubt;

pub(super) fn is_doubt(r: &Response<Out>) -> bool {
    r.extensions().get::<InDoubt>().is_some()
}

/// `r` as the refusal of who is not known to read, or not to read.
pub(super) fn in_doubt(mut r: Response<Out>) -> Response<Out> {
    r.extensions_mut().insert(InDoubt);
    r
}

/// What a question stands for that got no yes and no no, by the status of its
/// answer. The code host lets the person ask for nothing there, the repository
/// has no name, or nothing reaches it: asking again tells no more.
fn doubt_of(status: u16) -> Reads {
    match status {
        403 | 404 | 503 => Reads::Shut,
        _ => Reads::Unsure,
    }
}

/// The questions of [`App::reads`] under way, each with its answer to come.
#[derive(Default)]
pub(super) struct Asking(Mutex<HashMap<About, watch::Receiver<Option<Reads>>>>);

/// One question under way: it leaves [`Asking`] however it ends.
struct Question {
    app: Arc<App>,
    about: About,
}

impl Drop for Question {
    fn drop(&mut self) {
        lock(&self.app.asking.0).remove(&self.about);
    }
}

/// How long a text for a logbook may take: the longest, of [`LOG_MAX`]
/// characters at three bytes each, is 180 KB, which is 29 s at 50 kbit/s.
pub(super) const LOG_TIME: Duration = Duration::from_secs(30);

impl App {
    /// What the gate's questions of the code host are asked with.
    fn read_env<'a>(
        &'a self,
        repos: &'a BTreeMap<String, String>,
        on: &'a OnFor,
    ) -> ticket_acts::Env<'a> {
        ticket_acts::Env {
            kept: &self.obeya_kept,
            store: &self.store,
            repos,
            board: &self.board,
            sites: self.tickets.get().map(|t| &t.sites),
            access: on,
            now: now(),
        }
    }

    /// What a person is told where the code host said `read` of them: nothing
    /// where they may read. A page refuses one who may not as Obeya's gate
    /// refuses. The question is the one Obeya's door asks, by the same call: a
    /// person it answers None for may not read, and its error of what GitHub
    /// cannot tell is no page either, fail closed, as the Obeya gate's. A
    /// refused sign-in was ended by [`App::right_to`], which knows when it asked.
    pub(super) fn shown(
        read: Result<Option<bool>, ticket_acts::Reply>,
    ) -> Result<(), Box<Response<Out>>> {
        match read {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(refuse(StatusCode::FORBIDDEN, NOT_A_READER)),
            Err(r) => {
                let refused = replied(r.status, StatusCode::BAD_GATEWAY, &r.body);
                Err(Box::new(match r.signed_out {
                    true => refused,
                    false => in_doubt(refused),
                }))
            }
        }
    }

    /// What the code host says of `person` and the repository of `f`, as
    /// [`ticket_acts::triage`] keeps it for [`ticket_acts::KEEP`]: None when
    /// they may not read it. One question is asked at a time for each sign-in
    /// and factory: whoever comes meanwhile waits for it and takes how it
    /// ended. One without an answer after [`READS_ASKING`] is a doubt.
    ///
    /// Who leaves gives up their place in the line. A question that is under way
    /// goes on, and its answer is there for who asks next.
    pub(super) async fn right_to(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        // Not in line behind who asks again before the kept word ends.
        let known = lock(&self.board.known).clone();
        let on = OnFor(known.factories);
        match ticket_acts::kept_triage(&self.read_env(&known.repos, &on), person, f) {
            Some(kept) => Ok(kept),
            None => self.right_asked(person, f, KEEP).await,
        }
    }

    /// [`App::right_within`], with an end: a question without an answer after
    /// [`READS_ASKING`] is a doubt.
    pub(super) async fn right_asked(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        let asked = self.right_within(person, f, old);
        let said = tokio::time::timeout(READS_ASKING, asked).await;
        said.unwrap_or_else(|_| Err(self.rights.ran_out(f, person)))
    }

    /// [`App::right_to`], by a word that is not `old` seconds old yet, or else
    /// asked now, in a task of its own that has the turn until it ends, after
    /// [`READS_ASKING`] at the latest.
    async fn right_within(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        let came = tokio::time::Instant::now();
        let turn = self.rights.turn(f, person).await;
        if let Some(r) = self.rights.unsure(f, person, came.elapsed()) {
            return Err(r);
        }
        let (app, person, f) = (Arc::clone(self), person.clone(), f.to_owned());
        let question = tokio::spawn(async move {
            let _turn = turn;
            let said = tokio::time::timeout(READS_ASKING, app.right_now(&person, &f, old)).await;
            said.unwrap_or_else(|_| Err(app.rights.ran_out(&f, &person)))
        });
        question.await.expect("the question runs to its end")
    }

    /// The question of [`App::right_within`], for who has the turn.
    async fn right_now(
        &self,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        let known = lock(&self.board.known).clone();
        let on = OnFor(known.factories);
        let env = self.read_env(&known.repos, &on);
        let person = &person.looked_up();
        let began = tokio::time::Instant::now();
        let got = ticket_acts::triage_within(&env, person, f, old).await;
        // Ended here, by whom this question was asked for, before any who
        // share its answer have it: they came later, as other sign-ins may.
        if let Err(r) = &got
            && r.signed_out
            && let Some(auth) = self.auth.get()
        {
            self.refused_by_provider(auth, person);
        }
        let ended = got.as_ref().map(|_| ());
        self.rights.ended(f, person, began.elapsed(), ended);
        got
    }

    /// Whether `person`, or anybody where it is None, may read `f`'s
    /// repository, for annex `access` or, where that is None, for the
    /// workshop itself. The one answer for whoever asks before it shows or
    /// sends something of a factory.
    ///
    /// Nobody signed in hears `Yes` of a public repository and `No` of
    /// everything else, a name that is no factory among it. That `Yes` is of the
    /// pages that follow the repository. Its chat is none of them
    /// ([`needs_a_sign_in`]): whoever answers a chat asks for a person first, as
    /// `Inside::reader` does. A person hears
    /// `No` only where the code host says so, or the annex is not on for `f`,
    /// and `NoFactory` of a name that is none; what cannot be found out in
    /// [`READS_WAIT`] is `Unsure`, and so is everything while the workshop has
    /// not read which factories there are.
    ///
    /// Those who ask the same at once share one question of the code host. It
    /// goes on when none of them waits any more, so a slow answer is there
    /// for the next one. One that got no word is asked again after
    /// [`readable::UNSURE`].
    ///
    /// For the workshop itself a person hears `Yes` of a public repository
    /// whatever the code host says of them, as nobody signed in does. That `Yes`
    /// is of the same pages: the chat, a ticket and every press ask for the
    /// person's own right ([`App::press_gate`]).
    pub(crate) async fn reads(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
        f: &str,
        access: Option<&AnnexAccess>,
    ) -> Reads {
        match self.own_right(person, f, access).await {
            Reads::No | Reads::Unsure if access.is_none() && self.open_to_anyone(f) => Reads::Yes,
            own => own,
        }
    }

    /// [`App::reads`] by the code host's word on the person alone.
    pub(super) async fn own_right(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
        f: &str,
        access: Option<&AnnexAccess>,
    ) -> Reads {
        if access.is_some_and(|access| !access.serves(f)) {
            return Reads::No;
        }
        let Some(person) = person else {
            return match self.open_to_anyone(f) {
                true => Reads::Yes,
                false => Reads::No,
            };
        };
        {
            let known = lock(&self.board.known);
            if !known.factories.contains(f) {
                return match known.factories.is_empty() {
                    true => Reads::Unsure,
                    false => Reads::NoFactory,
                };
            }
            if !known.repos.contains_key(f) {
                // One without a chat answers its labellers.
                return match self.shows_labeller(f, &person.login) {
                    true => Reads::Yes,
                    false => Reads::No,
                };
            }
        }
        if let Some((_, may)) = self.word(person, f) {
            return if may { Reads::Yes } else { Reads::No };
        }
        let mut answer = self.asking_of(person, f, KEEP);
        let said = answer.wait_for(Option::is_some);
        match tokio::time::timeout(READS_WAIT, said).await {
            Ok(Ok(said)) => said.filter(|r| *r != Reads::Shut).unwrap_or(Reads::Unsure),
            Ok(Err(_)) | Err(_) => Reads::Unsure,
        }
    }

    /// The question of the code host about `person` and `f`: the one under
    /// way, the last one where it got no word a moment ago or its word is not
    /// `old` seconds old yet, or a new one.
    pub(super) fn asking_of(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> watch::Receiver<Option<Reads>> {
        if let Some((at, may)) = self.word(person, f)
            && ticket_acts::within(at, now(), old)
        {
            return watch::channel(Some(if may { Reads::Yes } else { Reads::No })).1;
        }
        if let Some(r) = self.rights.unsure(f, person, readable::UNSURE) {
            return watch::channel(Some(doubt_of(r.status))).1;
        }
        let about = (person.key().to_owned(), f.to_owned());
        let mut asking = lock(&self.asking.0);
        if let Some(answer) = asking.get(&about) {
            return answer.clone();
        }
        let (tell, answer) = watch::channel(None);
        asking.insert(about.clone(), answer.clone());
        let question = Question {
            app: Arc::clone(self),
            about,
        };
        let person = person.clone();
        tokio::spawn(async move {
            let (app, f) = (&question.app, question.about.1.as_str());
            let asked = app.right_within(&person, f, old);
            let said = match tokio::time::timeout(READS_ASKING, asked).await {
                Ok(Ok(Some(_))) => Reads::Yes,
                Ok(Ok(None)) => Reads::No,
                Ok(Err(r)) if r.signed_out => Reads::SignedOut,
                Ok(Err(r)) => doubt_of(r.status),
                Err(_) => {
                    app.rights.ran_out(f, &person);
                    Reads::Unsure
                }
            };
            tell.send_replace(Some(said));
        });
        answer
    }

    /// The refusal of `f`'s page where the last question about `person` told
    /// that asking again does not help ([`Reads::Shut`]).
    pub(super) fn shut_page(&self, person: &auth::Person, f: &str) -> Option<Response<Out>> {
        let last = self.rights.unsure(f, person, readable::UNSURE)?;
        if doubt_of(last.status) != Reads::Shut {
            return None;
        }
        Self::shown(Err(last)).err().map(|r| *r)
    }

    /// What a read of `f` on the program's socket is refused with where `f` has
    /// no chat and `person` is not on its list.
    pub(crate) fn not_a_labeller(&self, person: &auth::Person, f: &str) -> Option<Response<Out>> {
        let chatless = {
            let known = lock(&self.board.known);
            known.factories.contains(f) && !known.repos.contains_key(f)
        };
        (chatless && !self.shows_labeller(f, &person.login))
            .then(|| error(StatusCode::FORBIDDEN, NOT_A_LABELLER))
    }

    /// The rule for a read of a person, and for a press under
    /// [`App::press_gate`]: the refusal of a person who may not read `f`'s
    /// repository, or of anybody but the labellers where the workshop knows none.
    /// What the code host said of the person is kept for [`KEEP`], so a press costs
    /// no question of its own.
    pub(super) async fn read_gate(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
    ) -> Option<Response<Out>> {
        self.auth.get()?;
        let known = lock(&self.board.known).clone();
        if !known.repos.contains_key(f) {
            let theirs = known.factories.contains(f) && self.shows_labeller(f, &person.login);
            return (!theirs).then(|| error(StatusCode::NOT_FOUND, NOTHING_HERE));
        }
        let read = self.right_to(person, f).await;
        Self::shown(read).err().map(|r| *r)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::Cell;

    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Gate, Op, World};

    use super::*;

    thread_local! {
        /// The time a test set for [`now`], on its own thread.
        static TIME: Cell<Option<i64>> = const { Cell::new(None) };
    }

    /// From now on in this test the time is `at`, for [`now`] alone.
    pub(in crate::web) fn set_now(at: i64) {
        TIME.set(Some(at));
    }

    /// The gate's clock in this file's tests: the time one set, else the
    /// clock's.
    pub(in crate::web) fn now() -> i64 {
        TIME.get().unwrap_or_else(net::now)
    }

    /// An answer about a person is kept five minutes from its question, and
    /// then the code host is asked again.
    #[tokio::test]
    async fn an_answer_is_asked_again_after_five_minutes() {
        let dir = testing::TestDir::new("reader-age");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(1);
        let app = App::new(store, notify, Vec::new());
        let (f, repo) = ("acme-web".to_owned(), "acme/web".to_owned());
        app.set_known(Known {
            factories: BTreeSet::from([f.clone()]),
            repos: BTreeMap::from([(f.clone(), repo.clone())]),
            endpoints: Vec::new(),
        });
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let world = World::new().person(person.key(), "person-1");
        // It says two times and refuses to say the next.
        let once = Faulty::new(FakeSite::new(&world))
            .on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
            .after(2);
        let site: Arc<dyn tehas_ports::Site> = Arc::new(once);
        let setup = TicketSetup {
            factory: f.clone(),
            repo,
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        };
        app.keep_tickets(vec![setup], BTreeMap::from([(f.clone(), site)]));
        let person = Some(&person);

        // A word is as old as its question: this one's is over already.
        TIME.set(Some(net::now() - 1000));
        assert_eq!(app.reads(person, &f, None).await, Reads::Yes);
        TIME.set(None);
        assert_eq!(app.reads(person, &f, None).await, Reads::Yes);
        app.obeya_kept.age(ticket_acts::KEEP - 10);
        assert_eq!(app.reads(person, &f, None).await, Reads::Yes);
        app.obeya_kept.age(10);
        assert_eq!(app.reads(person, &f, None).await, Reads::Unsure);
    }

    /// Opens with the end of the test, also of one that fails: the runtime
    /// waits for the call the gate holds.
    struct Opened(Gate);
    impl Drop for Opened {
        fn drop(&mut self) {
            self.0.open();
        }
    }

    /// A question that has no answer in its time is kept as one that ended
    /// so, for the lists to go by, and nobody asks it again at once.
    #[tokio::test(start_paused = true)]
    async fn a_question_without_an_answer_is_kept_as_not_known() {
        let dir = testing::TestDir::new("reader-late");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(1);
        let app = App::new(store, notify, Vec::new());
        let (f, repo) = ("acme-web".to_owned(), "acme/web".to_owned());
        app.set_known(Known {
            factories: BTreeSet::from([f.clone()]),
            repos: BTreeMap::from([(f.clone(), repo.clone())]),
            endpoints: Vec::new(),
        });
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let world = World::new().person(person.key(), "person-1");
        let gate = Opened(Gate::new());
        let held = gate.0;
        let site: Arc<dyn tehas_ports::Site> = Arc::new(
            Faulty::new(FakeSite::new(&world))
                .on(Op::CodeHost(CodeHostOp::Facts), Fault::Held(held)),
        );
        let setup = TicketSetup {
            factory: f.clone(),
            repo,
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        };
        app.keep_tickets(vec![setup], BTreeMap::from([(f.clone(), site)]));
        let kept = |app: &App| {
            app.rights
                .unsure(&f, &person, READS_ASKING)
                .map(|r| r.status)
        };

        let asks = tokio::spawn({
            let (app, person, f) = (Arc::clone(&app), person.clone(), f.clone());
            async move { app.reads(Some(&person), &f, None).await }
        });
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        tokio::time::advance(READS_WAIT).await;
        assert_eq!(asks.await.unwrap(), Reads::Unsure);
        assert_eq!(kept(&app), None, "it is still being asked");
        tokio::time::advance(READS_ASKING - READS_WAIT).await;
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
        assert_eq!(kept(&app), Some(504));
    }

    /// A question of a gate that has no answer in its time lets nobody by. It is
    /// a doubt, and says nothing of the person.
    #[tokio::test(start_paused = true)]
    async fn a_question_out_of_time_is_a_doubt() {
        let d = testing::TestDir::new("reader-out-of-time");
        let jules = auth::Person::new("jules".into(), "made-up".into());
        let world = World::new().person(jules.key(), "jules");
        let gate = Opened(Gate::new());
        let held = gate.0;
        let site = Faulty::new(FakeSite::new(&world))
            .on(Op::CodeHost(CodeHostOp::Facts), Fault::Held(held));
        let (app, _) = shop(&d, site);
        let asks = tokio::spawn({
            let (app, jules) = (Arc::clone(&app), jules.clone());
            async move { app.read_gate(&jules, "acme-web").await }
        });
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        tokio::time::advance(READS_ASKING).await;
        let refused = asks.await.unwrap().expect("nobody is let by");
        assert_eq!(refused.status(), StatusCode::GATEWAY_TIMEOUT);
        assert!(is_doubt(&refused));
    }

    /// A workshop with one factory, a person the code host knows in two
    /// sign-ins, and the site whose questions about them wait for the gate.
    fn slow_factory(
        d: &testing::TestDir,
    ) -> (Arc<App>, [auth::Person; 2], Faulty<FakeSite>, Opened) {
        let gate = Gate::new();
        let again = auth::Person::new("person-1".into(), "made-up-too".into());
        let site = OnceLock::new();
        let (app, person) = one_factory(d, |world| {
            let world = world.clone().person(again.key(), "person-1");
            let held = Fault::Held(gate);
            let slow = Faulty::new(FakeSite::new(&world));
            let slow = slow.on(Op::CodeHost(CodeHostOp::Facts), held);
            site.get_or_init(|| slow).clone()
        });
        let site = site.into_inner().unwrap();
        (app, [person, again], site, Opened(gate))
    }

    /// Asks for `person` whether they may read `f`, and leaves.
    async fn asks_and_leaves(app: &Arc<App>, person: &auth::Person, f: &str) {
        let (app, person, f) = (Arc::clone(app), person.clone(), f.to_owned());
        let asks = tokio::spawn(async move { app.press_gate(&person, &f).await });
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        asks.abort();
        let _ = asks.await;
    }

    /// However often somebody asks and leaves, one question of each sign-in and
    /// factory goes on without them. For a name that is no factory there is none.
    #[tokio::test]
    async fn who_asks_and_leaves_leaves_one_question_running() {
        let d = testing::TestDir::new("reader-leaves");
        let (app, sign_ins, site, _gate) = slow_factory(&d);
        let asked = || site.calls(Op::CodeHost(CodeHostOp::Facts));
        let running = || {
            tokio::runtime::Handle::current()
                .metrics()
                .num_alive_tasks()
        };
        for (n, person) in (1..).zip(&sign_ins) {
            for _ in 0..50 {
                asks_and_leaves(&app, person, "acme-web").await;
                asks_and_leaves(&app, person, "no-such").await;
            }
            let began = std::time::Instant::now();
            while asked() < n {
                assert!(began.elapsed() < Duration::from_secs(10), "not asked");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            assert_eq!((asked(), running()), (n, n as usize), "sign-in {n}");
        }
    }

    /// A question that goes on alone ends in its time, and the next one has its
    /// turn.
    #[tokio::test(start_paused = true)]
    async fn a_question_left_alone_ends_in_its_time() {
        let d = testing::TestDir::new("reader-alone");
        let (app, [person, _], _, gate) = slow_factory(&d);
        let running = || {
            tokio::runtime::Handle::current()
                .metrics()
                .num_alive_tasks()
        };
        asks_and_leaves(&app, &person, "acme-web").await;
        let held = gate.0;
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        tokio::time::advance(READS_ASKING - Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(running(), 1, "before its end");
        tokio::time::advance(Duration::from_millis(2)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        assert_eq!(running(), 0, "after its end");
        let turn = app.rights.turn("acme-web", &person);
        let turn = tokio::time::timeout(Duration::ZERO, turn).await;
        assert!(turn.is_ok(), "its turn is still taken");
    }

    /// A question that its own time ends is a doubt, for who asked it and for
    /// who waits behind them: no yes, no no, and no second question.
    #[tokio::test(start_paused = true)]
    async fn a_question_that_its_time_ends_is_a_doubt() {
        let d = testing::TestDir::new("reader-ran-out");
        let (app, [person, _], site, gate) = slow_factory(&d);
        let asks = || {
            let (app, person) = (Arc::clone(&app), person.clone());
            tokio::spawn(async move { app.right_within(&person, "acme-web", KEEP).await })
        };
        let first = asks();
        let held = gate.0;
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        let sooner = Duration::from_secs(10);
        tokio::time::advance(sooner).await;
        let behind = asks();
        tokio::task::yield_now().await;
        tokio::time::advance(READS_ASKING - sooner + Duration::from_millis(1)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        for (who, asked) in [("first", first), ("behind", behind)] {
            assert!(asked.is_finished(), "{who} still waits");
            let said = asked.await.unwrap();
            let said = said.map_err(|r| (r.status, r.signed_out));
            assert_eq!(said, Err((504, false)), "{who}");
        }
        assert_eq!(site.calls(Op::CodeHost(CodeHostOp::Facts)), 1);
        assert_eq!(app.word(&person, "acme-web"), None);
    }

    /// An answer that was long in coming counts from the moment of its question.
    #[tokio::test]
    async fn a_late_answer_is_as_old_as_its_question() {
        let d = testing::TestDir::new("reader-late-answer");
        let (app, [person, _], _, gate) = slow_factory(&d);
        let start = net::now() - 100;
        TIME.set(Some(start));
        asks_and_leaves(&app, &person, "acme-web").await;
        let held = gate.0;
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        TIME.set(Some(start + 25));
        gate.0.open();
        assert_eq!(app.reads(Some(&person), "acme-web", None).await, Reads::Yes);
        assert_eq!(app.word(&person, "acme-web"), Some((start, true)));
    }

    /// Calls at once of one person wait for one question of the code host, and
    /// another person's call waits for a question about them.
    #[tokio::test]
    async fn a_question_under_way_is_one_for_each_person() {
        let d = testing::TestDir::new("reader-each");
        let site = OnceLock::new();
        let (app, person) = one_factory(&d, |world| {
            let counts = site.get_or_init(|| Faulty::new(FakeSite::new(world)));
            counts.clone()
        });
        // The site knows the first person alone.
        let other = auth::Person::new("person-2".into(), "made-up-too".into());
        let reads = |person| app.reads(Some(person), "acme-web", None);
        let (one, same, another) = tokio::join!(reads(&person), reads(&person), reads(&other));
        assert_eq!([one, same], [Reads::Yes, Reads::Yes]);
        assert_eq!(another, Reads::SignedOut);
        let asked = site.get().unwrap().calls(Op::CodeHost(CodeHostOp::Facts));
        assert_eq!(asked, 1, "of the two calls of one person");
    }

    /// An annex that is not on for the factory is a no, and nobody is asked.
    /// One that is on is no answer yet.
    #[tokio::test]
    async fn an_annex_that_is_not_on_reads_nothing() {
        let dir = testing::TestDir::new("reader-annex");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(1);
        let app = App::new(store, notify, Vec::new());
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let access = |on: &[&str]| {
            let on: Vec<String> = on.iter().map(|f| (*f).to_owned()).collect();
            AnnexAccess::new("https://annex.example.org".into(), on)
        };
        for (on, said) in [
            (&["acme-api"][..], Reads::No),
            (&["acme-web"], Reads::Unsure),
        ] {
            let got = app
                .reads(Some(&person), "acme-web", Some(&access(on)))
                .await;
            assert_eq!(got, said, "{on:?}");
        }
    }

    /// A body whose next byte comes each time its clock ticks, without an end.
    struct Endless(tokio::time::Interval);

    impl Body for Endless {
        type Data = Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, Self::Error>>> {
            let byte = || Some(Ok(hyper::body::Frame::data(Bytes::from_static(b" "))));
            self.0.poll_tick(cx).map(|_| byte())
        }
    }

    pub(in crate::web) fn endless(every: Duration) -> axum::body::Body {
        let start = tokio::time::Instant::now() + every;
        axum::body::Body::new(Endless(tokio::time::interval_at(start, every)))
    }

    /// Any other body may take longer as long as it goes on.
    #[tokio::test(start_paused = true)]
    async fn a_body_that_goes_on_has_its_time() {
        for (every, seconds) in [(1, 600), (29, 600), (31, 30), (3600, 30)] {
            let req = Request::new(endless(Duration::from_secs(every)));
            let from = tokio::time::Instant::now();
            let late = read_body(req).await.unwrap_err();
            assert_eq!(from.elapsed().as_secs(), seconds, "each {every} s");
            assert_eq!(late.headers()[header::CONNECTION], "close");
        }
    }

    /// The workshop of the one factory acme-web, reached through `site`.
    pub(in crate::web) fn shop(
        d: &testing::TestDir,
        site: impl tehas_ports::Site + 'static,
    ) -> (Arc<App>, Arc<Auth>) {
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let app = App::new(store, broadcast::channel(16).0, Vec::new());
        let auth = Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        }));
        app.sign_in_with(Arc::clone(&auth));
        app.set_known(Known {
            factories: BTreeSet::from(["acme-web".to_owned()]),
            repos: BTreeMap::from([("acme-web".to_owned(), "acme/acme-web".to_owned())]),
            endpoints: Vec::new(),
        });
        app.keep_tickets(
            vec![TicketSetup {
                factory: "acme-web".into(),
                repo: "acme/acme-web".into(),
                tickets: settings::Tickets::Labels,
                markers: Default::default(),
                machine: Default::default(),
            }],
            BTreeMap::from([(
                "acme-web".to_owned(),
                Arc::new(site) as Arc<dyn tehas_ports::Site>,
            )]),
        );
        (app, auth)
    }

    /// What GitHub said of a person counts for [`ticket_acts::KEEP`]: a
    /// right taken away between two messages is heard when that is over, and
    /// not before.
    #[tokio::test]
    async fn a_right_taken_away_counts_when_the_kept_word_is_over() {
        let d = testing::TestDir::new("workshop-press-gate");
        let jules = auth::Person::new("jules".into(), "gho_secret".into());
        let world = World::new().private().person(jules.key(), "jules");
        let facts = Op::CodeHost(CodeHostOp::Facts);
        let site = Faulty::new(FakeSite::new(&world))
            .on(facts, Fault::Forbidden)
            .after(1);
        let (app, auth) = shop(&d, site);
        auth.session_for(jules.clone(), now()).unwrap();
        let ask = || async {
            let got = app.read_gate(&jules, "acme-web").await;
            got.map_or(Ok(()), |r| Err(r.status()))
        };
        assert_eq!(ask().await, Ok(()));
        app.obeya_kept.age(ticket_acts::KEEP - 10);
        assert_eq!(ask().await, Ok(()));
        app.obeya_kept.age(10);
        assert_eq!(ask().await, Err(StatusCode::FORBIDDEN));
    }

    /// The word that a repository is public, read ahead, counts for
    /// [`ticket_acts::KEEP`]: once it is over, what the workshop did in a
    /// repository made private is told to its readers alone.
    #[tokio::test]
    async fn the_word_of_a_public_repository_runs_out() {
        let d = testing::TestDir::new("workshop-public-word");
        let kim = auth::Person::new("kim".into(), "gho_secret".into());
        let me = tehas_ports::Actor::Person(tehas_ports::PersonKey::new(kim.key()));
        let world = World::new().person(kim.key(), "kim");
        // Kim may not read it once it is private.
        let site = Faulty::new(FakeSite::new(&world))
            .on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
            .by(me);
        let app = shop(&d, site).0;
        app.board().set_activity(
            vec![workshop_sync::Act {
                seq: 1,
                at: now(),
                factory: "acme-web".to_owned(),
                issue: 7117,
                verb: "file".to_owned(),
                detail: "marmalade".to_owned(),
            }],
            now(),
        );
        let told = || async {
            let seen = app.seen(Some(&kim)).await.unwrap();
            let acts = seen.activity().last.unwrap().0;
            acts.iter().any(|act| act.issue == 7117)
        };
        app.read_public_words(&app.tickets.get().unwrap().sites)
            .await;
        assert_eq!(app.reads(None, "acme-web", None).await, Reads::Yes);
        assert!(told().await, "public shows to anyone");
        let _ = world.clone().private();
        app.public_words.age(ticket_acts::KEEP - 10);
        assert!(app.open_to_anyone("acme-web"), "the word still counts");
        assert!(told().await, "the word still counts");
        app.public_words.age(10);
        assert_eq!(app.reads(None, "acme-web", None).await, Reads::No);
        assert!(!told().await, "what it did, after the word");
        let refused = app.read_gate(&kim, "acme-web").await.map(|r| r.status());
        assert_eq!(refused, Some(StatusCode::FORBIDDEN));
    }

    /// A workshop with one factory, whose repository `site` reaches, and a
    /// person the code host knows.
    fn one_factory(
        d: &testing::TestDir,
        site: impl Fn(&World) -> Faulty<FakeSite>,
    ) -> (Arc<App>, auth::Person) {
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let world = World::new().private().person(person.key(), "person-1");
        (shop(d, site(&world)).0, person)
    }

    /// A question that got no word is asked again after half a minute.
    #[tokio::test]
    async fn no_word_is_kept_for_half_a_minute() {
        let d = testing::TestDir::new("reader-doubt");
        let (app, person) = one_factory(&d, |world| Faulty::new(FakeSite::new(world)));
        let late = ticket_acts::Reply {
            status: 502,
            body: Value::Null,
            signed_out: false,
        };
        let f = "acme-web";
        tokio::time::pause();
        app.rights.ended(f, &person, Duration::ZERO, Err(&late));
        for (more, said) in [(0, Reads::Unsure), (29, Reads::Unsure), (2, Reads::Yes)] {
            tokio::time::advance(Duration::from_secs(more)).await;
            assert_eq!(app.reads(Some(&person), f, None).await, said, "{more}");
        }
    }

    /// A page asks for a word again beside, a minute before its end, and shows
    /// the factory meanwhile. Before that minute it asks nothing.
    #[tokio::test]
    async fn a_page_has_a_word_asked_for_again_before_its_end() {
        let d = testing::TestDir::new("reader-beside");
        let site = OnceLock::new();
        let (app, person) = one_factory(&d, |world| {
            let counts = site.get_or_init(|| Faulty::new(FakeSite::new(world)));
            counts.clone()
        });
        let asked = || site.get().unwrap().calls(Op::CodeHost(CodeHostOp::Facts));
        let (f, start) = ("acme-web", net::now() - 1000);
        TIME.set(Some(start));
        assert!(app.readable(Some(&person)).await.unwrap().has(f));
        for (after, at, questions) in [(239, 0, 1), (240, 240, 2), (479, 240, 2), (480, 480, 3)] {
            TIME.set(Some(start + after));
            let began = std::time::Instant::now();
            loop {
                assert!(app.readable_now(Some(&person)).has(f), "{after}");
                // One is under way from the look that asks it.
                if at != after {
                    assert!(lock(&app.asking.0).is_empty(), "asked at {after}");
                }
                if app.word(&person, f).unwrap().0 == start + at {
                    break;
                }
                let waited = began.elapsed();
                assert!(waited < Duration::from_secs(10), "no new word at {after}");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            assert_eq!(asked(), questions, "{after}");
        }
    }

    /// Who needs a word that is still kept does not wait behind the question
    /// that asks for it again.
    #[tokio::test]
    async fn a_kept_word_is_not_waited_for() {
        let d = testing::TestDir::new("reader-turn");
        let (app, person) = one_factory(&d, |world| Faulty::new(FakeSite::new(world)));
        let auth = app.auth.get().unwrap();
        auth.session_for(person.clone(), now()).unwrap();
        assert!(app.press_gate(&person, "acme-web").await.is_none());
        let _asks_again = app.rights.turn("acme-web", &person).await;
        let gate = app.press_gate(&person, "acme-web");
        let soon = tokio::time::timeout(Duration::from_secs(5), gate).await;
        assert!(soon.expect("it waits for the question").is_none());
    }

    /// A token the code host refuses is no doubt that is kept: the same person
    /// may sign in again at once.
    #[tokio::test]
    async fn a_refused_token_is_not_kept_for_the_next_sign_in() {
        let d = testing::TestDir::new("reader-refused");
        let (app, person) = one_factory(&d, |world| {
            let refused = Faulty::new(FakeSite::new(world));
            refused.on(Op::CodeHost(CodeHostOp::Facts), Fault::SignedOut)
        });
        let f = "acme-web";
        assert_eq!(app.reads(Some(&person), f, None).await, Reads::SignedOut);
        let kept = app.rights.unsure(f, &person, Duration::MAX);
        assert!(kept.is_none());
    }

    /// A person whom the code host refuses the question is in doubt and no
    /// reader who was looked up. The program is told what the page says.
    #[tokio::test]
    async fn a_question_without_a_word_is_a_doubt() {
        let d = testing::TestDir::new("reader-second");
        let (app, person) = one_factory(&d, |world| {
            let no_word = Faulty::new(FakeSite::new(world));
            no_word.on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
        });
        let refused = app.read_gate(&person, "acme-web").await.unwrap();
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
        assert!(is_doubt(&refused));
        let told = app.program_gate(&person, "acme-web").await.unwrap();
        assert_eq!(told.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            logbook::sentence(told, "").await,
            logbook::sentence(refused, "none").await
        );
    }

    /// A name that is no factory is said to a person alone, and not before
    /// the factories are read.
    #[tokio::test]
    async fn a_name_that_is_no_factory_is_told_to_a_person() {
        let d = testing::TestDir::new("reader-none");
        let (app, person) = one_factory(&d, |world| Faulty::new(FakeSite::new(world)));
        let reads = async |who, f| app.reads(who, f, None).await;
        assert_eq!(reads(Some(&person), "no-such").await, Reads::NoFactory);
        assert_eq!(reads(None, "no-such").await, Reads::No);
        app.set_known(Known::default());
        for f in ["no-such", "acme-web"] {
            assert_eq!(reads(Some(&person), f).await, Reads::Unsure);
            assert_eq!(reads(None, f).await, Reads::No);
        }
    }

    /// Somebody not signed in is told that something is still to come while the
    /// word of a repository was not read yet, and not of a private one.
    #[tokio::test]
    async fn a_public_word_that_is_not_read_yet_is_still_to_come() {
        let d = testing::TestDir::new("reader-ahead");
        let (app, _) = one_factory(&d, |world| Faulty::new(FakeSite::new(world)));
        assert!(app.readable(None).await.unwrap().asking);
        let sites = &app.tickets.get().unwrap().sites;
        app.read_public_words(sites).await;
        let may = app.readable(None).await.unwrap();
        assert!(!may.asking && !may.has("acme-web"));
    }
}
