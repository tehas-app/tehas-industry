//! How long the event streams of a factory last: each goes on while its person
//! is signed in and may read the factory ([`App::read_gate`]).
//!
//! The route of a frame session's stream hands it over ([`App::watched`]). A
//! [`Watch`] passes its blocks on whole, and looks before each block and every
//! [`STREAM_TICK`] whether the stream goes on. That look reads memory alone
//! and does not count as a use of the session. When the answer is no the
//! stream ends between two blocks, and who had it asks for it again.
//!
//! What the code host said of a person is asked again once it is
//! [`ticket_acts::KEEP`] old, beside the stream, at most once in
//! [`ASK_EVERY`] for all streams of one sign-in on one factory. While it
//! cannot be read, the last answer counts for [`CANNOT_TELL`].
//!
//! The streams of a factory that the Interface's program opens on its socket
//! are held in the same way ([`App::held_for`]), each by the handle it was
//! opened with. For them an answer counts for [`ticket_acts::KEEP`] and no
//! longer, as for every call of the program, so it is asked again from
//! [`AHEAD`] on.

use std::collections::HashMap;

use tokio::time::Instant;

use super::*;
use ticket_acts::{CANNOT_TELL, within};

/// The least time from one ask about a person and a factory to the next.
const ASK_EVERY: Duration = Duration::from_secs(60);

/// How old an answer is when a stream of the program asks again: two asks fit
/// in before it ends.
const AHEAD: i64 = ticket_acts::KEEP - 2 * ASK_EVERY.as_secs().cast_signed();

/// The asks of the last [`ASK_EVERY`] by factory and sign-in: when each
/// began, and its answer where it failed.
#[derive(Default)]
pub(super) struct Asked(Mutex<HashMap<(String, String), (Instant, Failed)>>);
type Failed = Arc<tokio::sync::Mutex<Option<ticket_acts::Reply>>>;

impl Asked {
    /// The ask about the sign-in `key` and `factory`, and whether it begins
    /// with this call.
    fn ask(&self, factory: &str, key: &str) -> (bool, Failed) {
        let mut asked = lock(&self.0);
        asked.retain(|_, (at, _)| at.elapsed() < ASK_EVERY);
        let before = asked.len();
        let of = (factory.to_owned(), key.to_owned());
        let (_, failed) = asked
            .entry(of)
            .or_insert_with(|| (Instant::now(), Failed::default()));
        let failed = Arc::clone(failed);
        (asked.len() > before, failed)
    }
}

/// The session that a stream was opened with.
pub(super) enum Session {
    /// Obeya's frame session of this id.
    Frame(String),
    /// A sign-in of the program: whether its handle still names somebody.
    Handle(Box<dyn Fn() -> bool + Send + Sync>),
}

impl Session {
    /// How old, in seconds, what the code host said of the person is when it
    /// is asked again, and when it counts no more.
    fn ages(&self) -> (i64, i64) {
        match self {
            Session::Frame(_) => (ticket_acts::KEEP, CANNOT_TELL),
            Session::Handle(_) => (AHEAD, ticket_acts::KEEP),
        }
    }
}

/// The last word of a frame session's stream whose session is over.
pub(super) fn signed_out() -> Bytes {
    event("signed_out", None, &json!({ "error": "sign in first" }))
}

/// Whom a stream is for, and of which factory it is.
struct Watch {
    app: Arc<App>,
    person: auth::Person,
    session: Session,
    factory: String,
}

impl App {
    /// [`App::right_to`] for an open stream, by an answer that is not `old` seconds
    /// old yet, or else asked now: all of a sign-in and a factory share one ask in
    /// [`ASK_EVERY`], and each hears of its failure. It runs in a task of its own,
    /// so it goes on when who began it leaves.
    async fn right_ahead(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        let word = self.obeya_kept.may_read(f, person.key());
        if word.is_some_and(|(at, _)| within(at, now(), old)) {
            return self.right_to(person, f).await;
        }
        let (_, failed) = self.asked.ask(f, person.key());
        let (app, person, f) = (Arc::clone(self), person.clone(), f.to_owned());
        let ask = tokio::spawn(async move {
            let mut failed = failed.lock().await;
            if let Some(r) = &*failed {
                return Err(r.clone());
            }
            let got = app.right_asked(&person, &f, old).await;
            *failed = got.as_ref().err().cloned();
            got
        });
        ask.await.expect("the ask runs to its end")
    }

    /// `answer`, an event stream of factory `f` for `person`, under a [`Watch`].
    pub(super) fn watched(
        self: Arc<Self>,
        answer: Response<Out>,
        person: auth::Person,
        session: Session,
        f: &str,
    ) -> Response<Out> {
        let (parts, body) = answer.into_parts();
        let (tx, rx) = mpsc::channel(1);
        let watch = Watch {
            app: self,
            person,
            session,
            factory: f.to_owned(),
        };
        tokio::spawn(Arc::new(watch).pass_on(body, tx));
        Response::from_parts(parts, Out::new(Sse(rx)))
    }

    /// `answer` to a call of the program, an event stream of factory `f`, for
    /// as long as its caller may read it: `person` while `lives` says that the
    /// handle of the call names them. Nobody has one: a chat and a ticket's
    /// data are a person's.
    pub(crate) fn held_for(
        self: Arc<Self>,
        answer: Response<Out>,
        person: auth::Person,
        lives: impl Fn() -> bool + Send + Sync + 'static,
        f: &str,
    ) -> Response<Out> {
        if answer.status() != StatusCode::OK {
            return answer;
        }
        let watch = Arc::new(Watch {
            app: Arc::clone(&self),
            person,
            session: Session::Handle(Box::new(lives)),
            factory: f.to_owned(),
        });
        let (parts, body) = answer.into_parts();
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(Arc::clone(&watch).pass_on(body, tx));
        let last = Sse(rx);
        Response::from_parts(parts, Out::new(LastLook { last, watch }))
    }
}

/// The body of a stream of the program. A block may wait here for a caller who
/// reads slowly, so there is one more look when it is taken.
struct LastLook {
    last: Sse,
    watch: Arc<Watch>,
}

impl Body for LastLook {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: StdPin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let block = std::task::ready!(StdPin::new(&mut self.last).poll_frame(cx));
        Poll::Ready(block.filter(|_| self.watch.goes_on()))
    }
}

impl Watch {
    /// Passes the blocks of `from` on to `to` until one of them ends or the
    /// stream may not go on.
    async fn pass_on(self: Arc<Self>, mut from: Out, to: mpsc::Sender<Bytes>) {
        let mut tick = tokio::time::interval(STREAM_TICK);
        let mut block: Option<Bytes> = None;
        // The ask under way; the lines go on beside it.
        let mut ask: Option<tokio::task::JoinHandle<()>> = None;
        loop {
            let room = tokio::select! {
                () = to.closed() => return,
                b = from.frame(), if block.is_none() => match b {
                    Some(Ok(b)) => {
                        block = b.into_data().ok();
                        continue;
                    }
                    _ => return,
                },
                room = to.reserve(), if block.is_some() => room.ok(),
                () = async { if let Some(a) = &mut ask { let _ = a.await; } }, if ask.is_some() => {
                    ask = None;
                    None
                }
                _ = tick.tick() => {
                    if ask.is_none() && self.goes_on() && self.asks() {
                        let watch = Arc::clone(&self);
                        ask = Some(tokio::spawn(async move { watch.ask().await }));
                    }
                    None
                }
            };
            if !self.goes_on() {
                drop((from, room));
                if matches!(self.session, Session::Frame(_)) && !self.signed_in() {
                    let _ = to.send(signed_out()).await;
                }
                return;
            }
            if let Some(room) = room
                && let Some(b) = block.take()
            {
                room.send(b);
            }
        }
    }

    /// Whether the session that the stream was opened with is live.
    fn signed_in(&self) -> bool {
        match &self.session {
            Session::Handle(lives) => lives(),
            Session::Frame(id) => self.app.auth.get().is_some_and(|a| {
                self.app.frame_alive(a, Seat::Obeya, id) && !self.person.ended(now())
            }),
        }
    }

    /// Whether the person may have this stream now, from memory.
    fn goes_on(&self) -> bool {
        if !self.signed_in() {
            return false;
        }
        let f = &self.factory;
        if !self.has_chat(f) {
            // A name the gate does not know keeps the sign-in alone.
            let named = lock(&self.app.board.known).factories.contains(f);
            return !named || self.app.shows_labeller(f, &self.person.login);
        }
        self.app
            .obeya_kept
            .may_read(f, self.person.key())
            .is_some_and(|(at, may)| may && within(at, now(), self.session.ages().1))
    }

    /// Whether the workshop knows the repository of `f`: it does for each
    /// factory with a chat.
    fn has_chat(&self, f: &str) -> bool {
        lock(&self.app.board.known).repos.contains_key(f)
    }

    /// Whether the code host is to be asked about the person now. A yes
    /// counts as the ask.
    fn asks(&self) -> bool {
        let (f, key) = (&self.factory, self.person.key());
        let word = self.app.obeya_kept.may_read(f, key);
        if !self.has_chat(f) || word.is_some_and(|(at, _)| within(at, now(), self.session.ages().0))
        {
            return false;
        }
        self.app.asked.ask(f, key).0
    }

    /// Asks the code host about the person, as their next call would, and
    /// leaves the answer where [`Watch::goes_on`] reads it. The question
    /// itself ends the sign-in of a token that is not taken.
    async fn ask(&self) {
        let old = self.session.ages().0;
        let _ = self.app.right_ahead(&self.person, &self.factory, old).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Gate, IdentityOp, Op, World};
    use tehas_ports::{
        AccountKind, Actor, At, Caller, CodeHost, Got, Mark, MeterRow, Named, Outcome, Realm, Site,
        SitePage, Standing, WebLink,
    };

    const WEB: &str = "acme-web";
    const FACTS: Op = Op::CodeHost(CodeHostOp::Facts);

    struct Still;
    impl Sink for Still {
        fn input(&self, _: Input) {}
    }

    /// What a person's questions are answered from now on, whichever wait at the
    /// site under it already.
    #[derive(Default)]
    struct Meanwhile {
        says: Mutex<Option<Outcome>>,
        /// Whether these answers wait, and how many questions there were.
        waits: Mutex<(bool, u32)>,
        goes: std::sync::Condvar,
    }

    impl Meanwhile {
        fn waits(&self, waits: bool) {
            lock(&self.waits).0 = waits;
            self.goes.notify_all();
        }
    }

    /// The site under it, which hides the repository from a person while
    /// the flag is set, as the code host does.
    struct Hiding(Arc<dyn Site>, Arc<AtomicBool>, Arc<Meanwhile>);
    impl Site for Hiding {
        fn code_host(&self, by: &Actor, c: Caller) -> Got<Box<dyn CodeHost + Send>> {
            if self.1.load(Relaxed) && matches!(by, Actor::Person(_)) {
                return Err(Outcome::NotFound);
            }
            let says = lock(&self.2.says).clone();
            if let Some(o) = says.filter(|_| matches!(by, Actor::Person(_))) {
                let mut waits = lock(&self.2.waits);
                waits.1 += 1;
                drop(self.2.goes.wait_while(waits, |(waits, _)| *waits).unwrap());
                return Err(o);
            }
            self.0.code_host(by, c)
        }
        fn until(&self, until: At) -> Arc<dyn Site> {
            Arc::new(Hiding(
                self.0.until(until),
                Arc::clone(&self.1),
                Arc::clone(&self.2),
            ))
        }
        fn tickets(&self, by: &Actor, c: Caller) -> Got<Box<dyn tehas_ports::Tickets + Send>> {
            self.0.tickets(by, c)
        }
        fn ticket_writes(
            &self,
            by: &Actor,
            c: Caller,
        ) -> Got<Box<dyn tehas_ports::TicketWrites + Send>> {
            self.0.ticket_writes(by, c)
        }
        fn blueprints(
            &self,
            by: &Actor,
            c: Caller,
        ) -> Got<Box<dyn tehas_ports::Blueprints + Send>> {
            self.0.blueprints(by, c)
        }
        fn blueprint_writes(
            &self,
            by: &Actor,
            c: Caller,
        ) -> Got<Box<dyn tehas_ports::BlueprintWrites + Send>> {
            self.0.blueprint_writes(by, c)
        }
        fn code_host_writes(
            &self,
            by: &Actor,
            c: Caller,
        ) -> Got<Box<dyn tehas_ports::CodeHostWrites + Send>> {
            self.0.code_host_writes(by, c)
        }
        fn identity(&self, by: &Actor, c: Caller) -> Got<Box<dyn tehas_ports::Identity + Send>> {
            self.0.identity(by, c)
        }
        fn board(&self, by: &Actor, c: Caller) -> Got<Box<dyn tehas_ports::Board + Send>> {
            self.0.board(by, c)
        }
        fn realms(&self) -> &[Realm] {
            self.0.realms()
        }
        fn meter(&self) -> Vec<MeterRow> {
            self.0.meter()
        }
        fn mark_name(&self, mark: &Mark) -> String {
            self.0.mark_name(mark)
        }
        fn read_names(&self, text: &str) -> Got<Vec<Named>> {
            self.0.read_names(text)
        }
        fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
            self.0.read_page(page)
        }
    }

    struct Rig {
        _d: testing::TestDir,
        app: Arc<App>,
        world: World,
        site: Arc<Faulty<FakeSite>>,
        hidden: Arc<AtomicBool>,
        meanwhile: Arc<Meanwhile>,
        /// The sign-in whose streams are opened.
        handle: String,
    }

    /// A workshop with one private factory, and jules signed in, who may
    /// read it. The code host answers the first `answers` asks, then it is
    /// away.
    async fn rig(answers: u32) -> Rig {
        rig_with(answers, FACTS, Fault::Unreachable).await
    }

    /// [`rig`], with `fault` for `op` after the first `answers`.
    async fn rig_with(answers: u32, op: Op, fault: Fault) -> Rig {
        let d = testing::TestDir::new("workshop-streams");
        let store = Arc::new(Store::open(&d.path().join("s.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let sink: Arc<dyn Sink> = Arc::new(Still);
        let app = App::new(store, notify, vec![(WEB.to_owned(), sink)]);
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.example.org".to_owned(),
        })));
        let access = workshop_sync::obeya::ObeyaAccess::new(String::new(), "key".into());
        app.obeya_with(access.with_factories([WEB.to_owned()]));
        app.set_known(Known {
            factories: [WEB.to_owned()].into(),
            repos: [(WEB.to_owned(), "acme/acme-web".to_owned())].into(),
            endpoints: Vec::new(),
        });
        let jules = auth::Person::new("jules".into(), "gho_fakeuser".into());
        let world = World::new()
            .private()
            .with_account("jules", AccountKind::Person, Standing::Read)
            .person(jules.key(), "jules");
        let site = Faulty::new(FakeSite::new(&world));
        let site = Arc::new(site.on(op, fault).after(answers));
        let hidden = Arc::new(AtomicBool::new(false));
        let meanwhile = Arc::<Meanwhile>::default();
        let port: Arc<dyn Site> = Arc::new(Hiding(
            site.clone(),
            Arc::clone(&hidden),
            Arc::clone(&meanwhile),
        ));
        app.keep_tickets(Vec::new(), [(WEB.to_owned(), port)].into());
        assert!(app.right_to(&jules, WEB).await.is_ok_and(|r| r.is_some()));
        let handle = app.people.open(jules, Moment::now()).unwrap();
        let handle = handle.expose().to_owned();
        Rig {
            _d: d,
            app,
            world,
            site,
            hidden,
            meanwhile,
            handle,
        }
    }

    impl Rig {
        /// jules signs in in another browser, as `account`, and the rig's
        /// streams are that sign-in's from now on.
        fn signs_in(&mut self, account: &str) -> auth::Person {
            let token = format!("gho_fake{account}");
            let who = auth::Person::signed_in("jules".into(), account.into(), token, i64::MAX);
            let _ = self.world.clone().person(who.key(), "jules");
            self.opens(who.clone(), Moment::now());
            who
        }

        /// The same for `who`, signed in at `then`.
        fn opens(&mut self, who: auth::Person, then: Moment) {
            let handle = self.app.people.open(who, then).unwrap();
            handle.expose().clone_into(&mut self.handle);
        }

        /// The person of `handle` while its sign-in lasts.
        fn person_of(&self, handle: &str) -> Option<auth::Person> {
            self.app.people.person(handle, Moment::now())
        }

        fn person(&self) -> auth::Person {
            self.person_of(&self.handle).unwrap()
        }

        /// A frame session of the sign-in at Obeya.
        fn frame(&self) -> String {
            let (verifier, now) = ("v".repeat(64), Moment::now());
            let (people, obeya) = (&self.app.people, Seat::Obeya.name());
            let asked = auth::challenge(&verifier);
            let code = people.frame_code(&self.handle, obeya, &asked, now).unwrap();
            let id = people.frame_take(obeya, code.expose(), &verifier, now);
            id.unwrap().expose().to_owned()
        }

        /// Obeya asks for the stream with the frame session `id` of `person`.
        async fn at_obeya(&self, person: auth::Person, id: String) -> Response<Out> {
            let (app, req) = (Arc::clone(&self.app), Request::new(Full::new(Bytes::new())));
            app.obeya_factory(&Method::GET, "acme-web/events", req, person, id)
                .await
        }

        /// A frame session's stream of the factory, past its first block.
        async fn open(&self) -> Out {
            let answer = self.at_obeya(self.person(), self.frame()).await;
            let mut body = answer.into_body();
            body.frame().await.expect("its first block").unwrap();
            body
        }

        /// A stream that says what the test sends.
        fn fed(&self) -> (mpsc::Sender<Bytes>, Out) {
            let (tx, rx) = mpsc::channel(1);
            let (app, answer) = (Arc::clone(&self.app), Response::new(Out::new(Sse(rx))));
            let held = app.watched(answer, self.person(), Session::Frame(self.frame()), WEB);
            (tx, held.into_body())
        }

        /// The program asks for the chat's stream: the status, or None where it
        /// is let in.
        fn chat(&self, handle: &str) -> impl Future<Output = Option<u16>> + Send + 'static {
            let req = Request::get("/v1/f/acme-web/events")
                .body(axum::body::Body::empty())
                .unwrap();
            let (app, handle) = (Arc::clone(&self.app), handle.to_owned());
            async move {
                let status = crate::inside::asked(&app, &handle, req)
                    .await
                    .status()
                    .as_u16();
                (status != 200).then_some(status)
            }
        }

        /// What the code host said is `secs` older from now on.
        fn older(&self, secs: i64) {
            self.app.obeya_kept.age(secs);
        }
    }

    /// Whether `body` ends within the next `secs` seconds.
    async fn ends(body: &mut Out, secs: u64) -> bool {
        let all = async { while body.frame().await.is_some_and(|b| b.is_ok()) {} };
        tokio::time::timeout(Duration::from_secs(secs), all)
            .await
            .is_ok()
    }

    /// While the code host cannot be reached, a stream goes on for 15
    /// minutes from the last answer about its person.
    #[tokio::test(start_paused = true)]
    async fn a_stream_outlasts_a_code_host_that_is_away_by_fifteen_minutes() {
        let r = rig(1).await;
        let mut body = r.open().await;
        r.older(CANNOT_TELL - 10);
        assert!(!ends(&mut body, 3).await, "it ended before");
        r.older(10);
        assert!(ends(&mut body, 16).await, "it went on after");
    }

    /// A clock set back by an hour or forward by one ends the last answer:
    /// for an open stream, for a page, for a stream asked for again, and for
    /// what is kept of others.
    #[tokio::test(start_paused = true)]
    async fn a_clock_set_by_an_hour_ends_what_is_kept_of_a_person() {
        for by in [-3600, 3600] {
            let r = rig(1).await;
            let jules = r.person();
            assert!(r.app.right_to(&jules, WEB).await.is_ok(), "{by}");
            let mut body = r.open().await;
            assert!(!ends(&mut body, 40).await, "{by}: it ended before");
            r.older(by);
            assert!(ends(&mut body, 16).await, "{by}: it went on");
            assert!(r.app.right_to(&jules, WEB).await.is_err(), "{by}");
            // Two that ask again share one ask. One of the very moment that
            // ask ended would take its end for its own.
            tokio::time::sleep(Duration::from_secs(1)).await;
            let before = r.site.calls(FACTS);
            for _ in 0..2 {
                let asked = r.app.right_ahead(&jules, WEB, ticket_acts::KEEP);
                assert!(asked.await.is_err(), "{by}");
            }
            assert_eq!(r.site.calls(FACTS) - before, 1, "{by}");

            let r = rig(9).await;
            r.app.obeya_kept.let_in(WEB, "another");
            r.older(by);
            assert!(r.app.right_to(&r.person(), WEB).await.is_ok(), "{by}");
            let other = r.app.obeya_kept.may_read(WEB, "another");
            assert!(other.is_none(), "{by}: the other's stayed");
        }
    }

    /// A slow read about one person ends nothing of what was answered of
    /// another while it was under way: their stream goes on and nobody asks
    /// again. Nor does a request that waited before it looked.
    #[tokio::test(start_paused = true)]
    async fn a_slow_read_ends_no_answer_that_came_meanwhile() {
        let gate = Gate::new();
        let mut r = rig_with(1, FACTS, Fault::Held(gate)).await;
        let slow = r.person();
        r.older(ticket_acts::KEEP);
        let app = Arc::clone(&r.app);
        let read = tokio::spawn(async move { app.right_to(&slow, WEB).await });
        tokio::task::spawn_blocking(move || gate.arrived())
            .await
            .unwrap();
        // The clock of the answers is the host's own.
        std::thread::sleep(Duration::from_millis(1100));
        let other = r.signs_in("2");
        r.app.obeya_kept.let_in(WEB, other.key());
        let mut body = r.open().await;
        let asked = r.site.calls(FACTS);
        gate.open();
        assert!(read.await.unwrap().is_ok());
        let kept = r.app.obeya_kept.may_read(WEB, other.key());
        assert!(kept.is_some_and(|(_, may)| may), "the answer went");
        assert!(!ends(&mut body, 40).await, "the stream ended");

        let access = workshop_sync::obeya::ObeyaAccess::new(String::new(), "key".into());
        let env = ticket_acts::Env {
            kept: &r.app.obeya_kept,
            store: &r.app.store,
            repos: &[(WEB.to_owned(), "acme/acme-web".to_owned())].into(),
            sites: r.app.tickets.get().map(|t| &t.sites),
            board: &r.app.board,
            access: &access.with_factories([WEB.to_owned()]),
            now: now() - 5,
        };
        assert!(ticket_acts::triage(&env, &other, WEB).await.is_ok());
        assert_eq!(r.site.calls(FACTS), asked, "it was asked again");
    }

    /// An answer that comes late no longer replaces a newer one.
    #[tokio::test(start_paused = true)]
    async fn an_answer_that_comes_late_no_longer_replaces_a_newer_one() {
        let away = Outcome::Unavailable {
            why: tehas_ports::Passing::Timeout,
            sent: tehas_ports::Sent::Maybe,
        };
        for (newer, waits, said) in [
            (Outcome::NotFound, false, Reads::No),
            (Outcome::NotFound, true, Reads::No),
            (Outcome::Forbidden, false, Reads::Unsure),
            (Outcome::Forbidden, true, Reads::Unsure),
            (away, false, Reads::Yes),
        ] {
            let case = format!("{newer:?}, {waits}");
            let gate = Gate::new();
            let r = rig_with(1, FACTS, Fault::Held(gate)).await;
            let jules = r.person();
            r.older(ticket_acts::KEEP);

            let (app, who) = (Arc::clone(&r.app), jules.clone());
            let first = tokio::spawn(async move { app.obeya_triage(&who, WEB).await });
            tokio::task::spawn_blocking(move || gate.arrived())
                .await
                .unwrap();
            *lock(&r.meanwhile.says) = Some(newer);
            r.meanwhile.waits(waits);
            let (app, who) = (Arc::clone(&r.app), jules.clone());
            let second = tokio::spawn(async move { app.right_to(&who, WEB).await });
            while lock(&r.meanwhile.waits).1 == 0 {
                tokio::task::yield_now().await;
            }
            if waits {
                gate.open();
                assert!(first.await.unwrap().is_some(), "{case}");
                r.meanwhile.waits(false);
                let _ = second.await.unwrap();
            } else {
                let _ = second.await.unwrap();
                gate.open();
                assert_eq!(first.await.unwrap().is_some(), said == Reads::Yes, "{case}");
            }
            let kept = r.app.obeya_kept.may_read(WEB, jules.key());
            assert_eq!(
                kept.is_some_and(|(_, may)| may),
                said == Reads::Yes,
                "{case}"
            );
            assert_eq!(r.app.reads(Some(&jules), WEB, None).await, said, "{case}");
        }
    }

    /// The windows of one sign-in ask the code host once between them when
    /// the answer is old, and go on with the new one.
    #[tokio::test(start_paused = true)]
    async fn the_windows_of_one_sign_in_share_an_ask() {
        let r = rig(9).await;
        let mut open = Vec::new();
        for _ in 0..5 {
            open.push(r.open().await);
        }
        let facts = || r.site.calls(FACTS);
        let before = facts();
        for body in &mut open {
            assert!(!ends(body, 20).await);
        }
        assert_eq!(facts(), before, "asked while the answer is new");
        r.older(ticket_acts::KEEP);
        for body in &mut open {
            assert!(!ends(body, 20).await);
        }
        assert_eq!(facts(), before + 1);
    }

    /// A frame session's stream of a factory goes on while its person may
    /// read the repository. It ends with no word of its own, and the next one is
    /// refused; the word that the session ended still comes when it did.
    #[tokio::test(start_paused = true)]
    async fn a_frame_sessions_stream_ends_with_the_right_to_read() {
        let r = rig(9).await;
        let open = |session: String| r.at_obeya(r.person(), session);
        let rest = async |body: Out| {
            let all = tokio::time::timeout(Duration::from_secs(16), body.collect());
            let all = all.await.expect("it went on").unwrap().to_bytes();
            String::from_utf8_lossy(&all).into_owned()
        };

        let mut body = open(r.frame()).await.into_body();
        body.frame().await.expect("the queue").unwrap();
        r.older(ticket_acts::KEEP);
        assert!(!ends(&mut body, 40).await, "it ended for a reader");

        r.app.obeya_kept.answered(false);
        let said = rest(body).await;
        assert!(!said.contains("signed_out"), "{said}");
        let next = open(r.frame()).await;
        assert_eq!(next.status(), StatusCode::FORBIDDEN);

        r.app.obeya_kept.answered(true);
        let id = r.frame();
        let body = open(id.clone()).await.into_body();
        assert!(r.app.people.frame_end(Seat::Obeya.name(), &id));
        let said = rest(body).await;
        assert_eq!(said.matches("event: signed_out").count(), 1, "{said}");
    }

    /// A stream of a factory without a chat, whose repository the workshop does
    /// not know, goes on for the people on the factory's own list alone.
    #[tokio::test(start_paused = true)]
    async fn a_chatless_factorys_stream_ends_for_who_leaves_its_list() {
        const API: &str = "acme-api";
        let r = rig(9).await;
        lock(&r.app.board.known).factories.insert(API.to_owned());
        let file = r._d.path().join("instance.env");
        let listed = |names: &str| {
            std::fs::write(&file, format!("TEHAS_ALLOWED_LABELERS=\"{names}\"\n")).unwrap();
            let setup = TicketSetup {
                factory: API.to_owned(),
                repo: String::new(),
                tickets: settings::Tickets::Managed,
                markers: Default::default(),
                machine: Default::default(),
            };
            let instance = file.clone();
            r.app
                .read_labellers(&[labellers::Chatless { setup, instance }]);
        };
        listed("jules mona");
        let (_tx, rx) = mpsc::channel(1);
        let (app, answer) = (Arc::clone(&r.app), Response::new(Out::new(Sse(rx))));
        let held = app.watched(answer, r.person(), Session::Frame(r.frame()), API);
        let mut body = held.into_body();
        assert!(!ends(&mut body, 40).await, "it ended for one on the list");
        listed("mona");
        assert!(ends(&mut body, 16).await, "it went on");
    }

    /// A sign-out ends the frame sessions of its sign-in. Their streams end with
    /// that word and ask nothing, and the person's sign-in in another browser
    /// stays.
    #[tokio::test(start_paused = true)]
    async fn a_sign_out_leaves_the_sign_in_of_another_browser() {
        let mut r = rig(9).await;
        let other = r.handle.clone();
        // The site knows no session of this browser once it is over.
        let jules = auth::Person::new("jules".into(), "gho_fakehere".into());
        r.app.obeya_kept.let_in(WEB, jules.key());
        r.opens(jules, Moment::now());
        let body = r.open().await;
        r.older(ticket_acts::KEEP);
        r.app.people.end(&r.handle);
        let rest = tokio::time::timeout(Duration::from_secs(16), body.collect());
        let rest = rest.await.expect("it went on").unwrap().to_bytes();
        let rest = String::from_utf8_lossy(&rest);
        assert_eq!(rest.matches("event: signed_out").count(), 1, "{rest}");
        assert!(lock(&r.app.asked.0).is_empty(), "it asked");
        assert!(r.person_of(&other).is_some(), "the other sign-in went");
    }

    /// Every stream of a person ends when the ask comes back with a no,
    /// also with a refusal of the person.
    #[tokio::test(start_paused = true)]
    async fn a_stream_ends_when_the_code_host_refuses_its_person() {
        let me = Op::Identity(IdentityOp::Me);
        for (op, fault) in [(FACTS, Fault::Forbidden), (me, Fault::Forbidden)] {
            let r = rig_with(1, op, fault).await;
            let (mut one, mut two) = (r.open().await, r.open().await);
            assert!(!ends(&mut one, 14).await, "it ended before");
            r.older(ticket_acts::KEEP);
            assert!(ends(&mut one, 2).await, "it went on: {op:?}");
            assert!(ends(&mut two, 16).await, "another went on: {op:?}");
        }
    }

    /// The same for a repository that is hidden from the person from now on.
    #[tokio::test(start_paused = true)]
    async fn a_stream_ends_when_the_ask_says_that_its_person_may_not_read() {
        let r = rig(9).await;
        let jules = r.person();
        let mut body = r.open().await;
        assert!(!ends(&mut body, 14).await, "it ended before");
        r.hidden.store(true, Relaxed);
        r.older(ticket_acts::KEEP);
        assert!(ends(&mut body, 2).await, "it went on");
        assert_eq!(
            r.app.obeya_kept.may_read(WEB, jules.key()).map(|w| w.1),
            Some(false)
        );
    }

    /// Each sign-in is asked about for itself: an ask about the one says
    /// nothing of the other.
    #[tokio::test(start_paused = true)]
    async fn an_ask_counts_for_its_own_sign_in_alone() {
        let mut r = rig(9).await;
        let mut one = r.open().await;
        let next = r.signs_in("2");
        assert!(r.app.right_to(&next, WEB).await.is_ok_and(|r| r.is_some()));
        let mut two = r.open().await;
        assert!(!ends(&mut two, 1).await, "it ended before");
        let before = r.site.calls(FACTS);
        r.older(ticket_acts::KEEP);
        for body in [&mut one, &mut two] {
            assert!(!ends(body, 20).await);
        }
        assert_eq!(r.site.calls(FACTS), before + 2);
    }

    /// What the code host said of somebody stays for as long as their stream
    /// may go by it, however many others it is asked about, and is dropped
    /// after.
    #[tokio::test(start_paused = true)]
    async fn an_answer_about_another_drops_none_that_a_stream_goes_by() {
        let mut r = rig(9).await;
        let mut body = r.open().await;
        assert!(!ends(&mut body, 1).await, "it ended before");
        let next = r.signs_in("2");
        r.older(CANNOT_TELL - 60);
        assert!(r.app.right_to(&next, WEB).await.is_ok_and(|r| r.is_some()));
        assert!(!ends(&mut body, 16).await, "it ended");
        drop(body);
        r.older(CANNOT_TELL);
        let last = r.signs_in("3");
        assert!(r.app.right_to(&last, WEB).await.is_ok_and(|r| r.is_some()));
        assert!(r.app.obeya_kept.may_read(WEB, next.key()).is_none());
    }

    /// While the asks fail there is one a minute.
    #[tokio::test(start_paused = true)]
    async fn asks_that_fail_stay_at_one_a_minute() {
        let r = rig(1).await;
        let (mut one, _two) = (r.open().await, r.open().await);
        r.older(ticket_acts::KEEP);
        let before = r.site.calls(FACTS);
        assert!(!ends(&mut one, 5 * 60 + 5).await, "it ended");
        assert_eq!(r.site.calls(FACTS) - before, 5);
    }

    /// An ask without an answer holds no line of its stream.
    #[tokio::test(start_paused = true)]
    async fn an_ask_without_an_answer_holds_no_lines() {
        let gate = Gate::new();
        let r = rig_with(1, FACTS, Fault::Held(gate)).await;
        let (tx, mut body) = r.fed();
        tokio::time::sleep(Duration::from_secs(1)).await;
        r.older(ticket_acts::KEEP);
        for n in 0..3 {
            tokio::time::advance(Duration::from_secs(15)).await;
            tokio::task::spawn_blocking(move || gate.arrived())
                .await
                .unwrap();
            let line = Bytes::from(format!("data: {n}\n\n"));
            tx.send(line.clone()).await.unwrap();
            let got = body.frame().await.expect("it goes on").unwrap();
            assert_eq!(got.into_data().unwrap(), line);
        }
        gate.open();
    }

    /// A read about a person ends within 28 seconds: the site's clock
    /// stands in for the time it takes.
    #[tokio::test]
    async fn a_read_about_a_person_has_a_deadline() {
        let r = rig(9).await;
        let jules = r.person();
        for (late, answers) in [(20, true), (29, false)] {
            r.older(ticket_acts::KEEP);
            r.world.set_now(At::new(now() + late));
            let got = r.app.right_to(&jules, WEB).await;
            assert_eq!(got.is_ok(), answers, "{late} s");
        }
    }

    /// A session whose token has run out ends its own stream and asks
    /// nothing; the person's other sign-in stays, also when the token runs
    /// out while an ask is under way. A token refused before its end ends
    /// each sign-in of the account.
    #[tokio::test(start_paused = true)]
    async fn a_session_that_ran_out_leaves_the_other_sign_in() {
        let mut r = rig(9).await;
        let other = r.handle.clone();
        // The site does not know this token. Whoever signs in has one that is good
        // for a minute at the least, so this sign-in is an older one.
        let ends_at = now() + 2;
        let token = "gho_fakeshort".to_owned();
        let short = auth::Person::signed_in("jules".into(), "1".into(), token, ends_at);
        r.app.obeya_kept.let_in(WEB, short.key());
        let mut then = Moment::now();
        then.wall -= 100;
        r.opens(short, then);
        let short = r.person();
        // It says nothing, so the look every 15 seconds alone ends it.
        let (_tx, mut body) = r.fed();
        assert!(!ends(&mut body, 1).await, "it ended before");
        let watch = |r: &Rig, person| Watch {
            app: Arc::clone(&r.app),
            person,
            session: Session::Handle(Box::new(|| true)),
            factory: WEB.to_owned(),
        };
        while now() < ends_at {
            std::thread::sleep(Duration::from_millis(50));
        }
        r.older(ticket_acts::KEEP);
        assert!(ends(&mut body, 16).await, "it went on");
        // An ask counts for all streams of the sign-in for a minute.
        assert!(lock(&r.app.asked.0).is_empty(), "it asked");
        watch(&r, short).ask().await;
        assert!(r.person_of(&other).is_some(), "the other sign-in went");

        let refused = auth::Person::new("jules".into(), "gho_fakegone".into());
        r.app.obeya_kept.let_in(WEB, refused.key());
        r.older(ticket_acts::KEEP);
        r.opens(refused, Moment::now());
        watch(&r, r.person()).ask().await;
        assert!(r.person_of(&other).is_none(), "the account stayed");
    }

    /// An ask beside a stream has nobody waiting for its answer. A token that
    /// it finds refused ends each sign-in of the account all the same, before
    /// the person asks for anything.
    #[tokio::test(start_paused = true)]
    async fn an_ask_beside_a_stream_ends_the_sign_ins_it_finds_refused() {
        let mut r = rig_with(1, FACTS, Fault::SignedOut).await;
        let mut body = r.open().await;
        let own = r.handle.clone();
        r.signs_in("1");
        let same = r.handle.clone();
        r.signs_in("2");
        assert!(!ends(&mut body, 14).await, "it ended before");
        r.older(ticket_acts::KEEP);
        assert!(ends(&mut body, 16).await, "it went on");
        assert!(r.person_of(&own).is_none(), "its own sign-in stayed");
        assert!(r.person_of(&same).is_none(), "the account's other stayed");
        assert!(
            r.person_of(&r.handle).is_some(),
            "another account's sign-in went"
        );
    }

    /// Several windows of a sign-in share one question, and each hears that it
    /// was refused. It counts from when the question began, also for a window
    /// that joined later and is the only one left to hear it: a sign-in that
    /// opened between stays, and ends once its own token is refused.
    #[tokio::test(start_paused = true)]
    async fn a_shared_question_counts_from_when_it_began() {
        for first_left in [false, true] {
            shared(first_left, false).await;
        }
    }

    /// So it does where the person signs out while it is asked: the refusal
    /// ends the account's older sign-ins, and none that opened since.
    #[tokio::test(start_paused = true)]
    async fn a_question_counts_where_its_person_signs_out_meanwhile() {
        for first_left in [false, true] {
            shared(first_left, true).await;
        }
    }

    /// A question that was lent no token, for its person had signed out, was
    /// refused nothing. What a stream's question was answered is told once: a second time would count as another question's, and end the
    /// person's other sign-in.
    #[tokio::test(start_paused = true)]
    async fn one_question_of_a_stream_of_the_program_counts_once() {
        let r = rig(1).await;
        let people = r.app.people();
        let open = || {
            let token = "gho_fakeprogram".to_owned();
            let who = auth::Person::signed_in("jules".into(), "7".into(), token, i64::MAX);
            people.open(who, Moment::now()).unwrap()
        };
        let (own, beside) = (open(), open());
        let named = |handle: &redact::Secret| people.person(handle.expose(), Moment::now());
        let person = named(&own).unwrap();
        let watch = Watch {
            app: Arc::clone(&r.app),
            person: person.clone(),
            session: Session::Handle(Box::new(|| true)),
            factory: WEB.to_owned(),
        };
        people.end(own.expose());
        // What the lender answers. The site knows no such person after it.
        assert!(people.person_by_key(person.key(), Moment::now()).is_none());
        watch.ask().await;
        assert!(named(&beside).is_some(), "the other sign-in went");
    }

    async fn shared(first_left: bool, signs_out: bool) {
        let gate = Gate::new();
        let mut r = rig_with(1, FACTS, Fault::Held(gate)).await;
        let key = |r: &Rig, handle: &str| {
            let who = r.person_of(handle).unwrap();
            tehas_ports::PersonKey::new(who.key().to_owned())
        };
        let old = r.handle.clone();
        r.signs_in("1");
        let beside = r.handle.clone();
        r.older(ticket_acts::KEEP);
        let first = tokio::spawn(r.chat(&old));
        tokio::task::spawn_blocking(move || gate.arrived())
            .await
            .unwrap();
        r.signs_in("1");
        let newer = r.handle.clone();
        let joined = tokio::spawn(r.chat(&old));
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        let its = key(&r, &old);
        if signs_out {
            r.app.people.end(&old);
        }
        r.world.sign_out(&its);
        if first_left {
            first.abort();
        }
        gate.open();
        let left = (!first_left).then_some(first);
        for window in std::iter::once(joined).chain(left) {
            assert_eq!(window.await.unwrap(), Some(401));
        }
        assert!(r.person_of(&old).is_none(), "its own stayed");
        assert!(r.person_of(&beside).is_none(), "an older one stayed");
        assert!(r.person_of(&newer).is_some(), "the newer one went");
        assert_eq!(r.chat(&newer).await, None);
        r.world.sign_out(&key(&r, &newer));
        r.older(ticket_acts::KEEP);
        assert_eq!(r.chat(&newer).await, Some(401));
        assert!(r.person_of(&newer).is_none(), "it stayed");
    }

    /// Where the repository is public a stream of a person is for its readers all
    /// the same: it ends for whom the code host refuses, and Obeya takes no ticket
    /// of theirs.
    #[tokio::test(start_paused = true)]
    async fn whom_the_code_host_refuses_has_no_stream_of_a_public_repository() {
        let r = rig_with(1, FACTS, Fault::Forbidden).await;
        let site: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
        r.app
            .read_public_words(&[(WEB.to_owned(), site)].into())
            .await;
        assert!(r.app.open_to_anyone(WEB));
        let (_tx, mut frames) = r.fed();
        let mut programs = OfProgram::open(&r).await;
        r.older(ticket_acts::KEEP);
        for body in [&mut frames, &mut programs.body] {
            assert!(ends(body, 60).await, "it went on");
        }
        let jules = r.person();
        for (method, rest) in [
            (Method::POST, "file"),
            (Method::POST, "ticket/9/act"),
            (Method::POST, "ticket/9/comment"),
            (Method::GET, "events"),
        ] {
            let body = json!({"factory": WEB, "draft": "d-1", "title": "A ticket",
                "body": "Its text.", "kind": "hold", "reason": "Wait.", "text": "A note."});
            let req = Request::new(Full::new(Bytes::from(body.to_string())));
            let path = format!("{WEB}/{rest}");
            let app = Arc::clone(&r.app);
            let got = app.obeya_factory(&method, &path, req, jules.clone(), String::new());
            assert_eq!(got.await.status(), StatusCode::FORBIDDEN, "{rest}");
        }
        assert_eq!(r.world.wrote(), World::new().wrote());
    }

    /// A stream of the program for the rig's person, whose handle lives until
    /// the test says otherwise.
    struct OfProgram {
        lives: Arc<AtomicBool>,
        says: mpsc::Sender<Bytes>,
        body: Out,
    }

    impl OfProgram {
        async fn open(r: &Rig) -> OfProgram {
            let person = r.person();
            let lives = Arc::new(AtomicBool::new(true));
            let (says, rx) = mpsc::channel(1);
            let answer = Response::new(Out::new(Sse(rx)));
            let still = Arc::clone(&lives);
            let app = Arc::clone(&r.app);
            let held = app.held_for(answer, person, move || still.load(Relaxed), WEB);
            let body = held.into_body();
            OfProgram { lives, says, body }
        }

        /// What it still says: the factory says `line` before the look.
        async fn after(mut self, line: &'static str) -> Vec<Bytes> {
            let _ = self.says.send(Bytes::from_static(line.as_bytes())).await;
            let mut said = Vec::new();
            while let Some(b) = self.body.frame().await {
                said.push(b.unwrap().into_data().unwrap());
            }
            said
        }
    }

    /// While the code host says nothing, a stream of the program goes on for
    /// five minutes from the last answer about its person, and has asked twice
    /// by then.
    #[tokio::test(start_paused = true)]
    async fn a_stream_of_the_program_ends_five_minutes_after_the_last_answer() {
        let r = rig(1).await;
        let mut s = OfProgram::open(&r).await;
        let before = r.site.calls(FACTS);
        r.older(AHEAD - 5);
        assert!(!ends(&mut s.body, 1).await, "it ended before");
        assert_eq!(r.site.calls(FACTS), before, "it asked too early");
        r.older(5);
        assert!(!ends(&mut s.body, 80).await, "it ended before");
        assert_eq!(r.site.calls(FACTS), before + 2);
        r.older(ticket_acts::KEEP - AHEAD - 5);
        assert!(!ends(&mut s.body, 1).await, "it ended before");
        r.older(5);
        assert!(ends(&mut s.body, 16).await, "it went on");
    }

    /// While the code host answers, it is asked again before the five minutes
    /// are over, and the stream goes on.
    #[tokio::test(start_paused = true)]
    async fn a_stream_of_the_program_goes_on_with_a_new_answer() {
        let r = rig(9).await;
        let mut s = OfProgram::open(&r).await;
        for _ in 0..3 {
            let before = r.site.calls(FACTS);
            r.older(AHEAD);
            assert!(!ends(&mut s.body, 70).await, "it ended");
            assert_eq!(r.site.calls(FACTS), before + 1);
        }
    }

    /// A call of the person does not wait for the question that a stream of
    /// theirs asks ahead, while the last answer still counts.
    #[tokio::test(start_paused = true)]
    async fn a_question_asked_ahead_holds_up_no_call() {
        let gate = Gate::new();
        let r = rig_with(1, FACTS, Fault::Held(gate)).await;
        let before = r.site.calls(FACTS);
        r.older(AHEAD);
        // Its first look comes at once.
        let _s = OfProgram::open(&r).await;
        let began = std::time::Instant::now();
        while r.site.calls(FACTS) == before {
            assert!(began.elapsed() < Duration::from_secs(10), "nothing asked");
            tokio::task::yield_now().await;
        }
        let (app, person) = (Arc::clone(&r.app), r.person());
        let call = tokio::spawn(async move { app.press_gate(&person, WEB).await.is_none() });
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        let waits = !call.is_finished();
        gate.open();
        assert!(!waits && call.await.unwrap());
    }

    /// Nothing is sent once the person may not read the factory or their
    /// handle has ended: not a line that comes then, and not one that was
    /// waiting to be taken.
    #[tokio::test(start_paused = true)]
    async fn a_stream_of_the_program_sends_nothing_after_its_end() {
        type End = fn(&Rig, &OfProgram);
        let ends: [(&str, End); 3] = [
            ("the right", |r, _| r.app.obeya_kept.answered(false)),
            ("the time", |r, _| r.older(ticket_acts::KEEP)),
            ("the handle", |_, s| s.lives.store(false, Relaxed)),
        ];
        for (what, end) in ends {
            for waiting in [0, 1, 3] {
                let r = rig(1).await;
                let mut s = OfProgram::open(&r).await;
                s.says.send(Bytes::from_static(b"one")).await.unwrap();
                let one = s.body.frame().await.unwrap().unwrap();
                assert_eq!(one.into_data().unwrap(), "one", "{what}");
                for _ in 0..waiting {
                    s.says.send(Bytes::from_static(b"waits")).await.unwrap();
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                end(&r, &s);
                let all = tokio::time::timeout(Duration::from_secs(16), s.after("late"));
                let all = all.await.expect("it went on");
                assert!(all.is_empty(), "{what}, {waiting} waiting: {all:?}");
            }
        }
    }
}
