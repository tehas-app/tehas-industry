//! How long the event streams of the workshop's own pages last: each goes on
//! while the page it belongs to would answer the same person
//! ([`App::page_gate`]).
//!
//! The door hands each such stream over ([`App::held`]), and the route of
//! a frame session's stream hands over its own ([`App::watched`]). A [`Watch`] passes
//! its blocks on whole, and looks before each block and every
//! [`STREAM_TICK`] whether the stream goes on. That look reads memory alone
//! and does not count as a use of the session. When the answer is no the
//! stream ends between two blocks, and the page asks for it again.
//!
//! What the code host said of a person is asked again once it is
//! [`ticket_acts::KEEP`] old, beside the stream, at most once in
//! [`ASK_EVERY`] for all windows of one sign-in on one factory. A stream
//! that is asked for again at the door shares that ask. While it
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
use reader::FactoryPage;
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
    /// The one that the `Cookie` header names on the site.
    Door { site: String, cookie: String },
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
            Session::Door { .. } | Session::Frame(_) => (ticket_acts::KEEP, CANNOT_TELL),
            Session::Handle(_) => (AHEAD, ticket_acts::KEEP),
        }
    }
}

/// The last word of a frame session's stream whose session is over.
pub(super) fn signed_out() -> Bytes {
    event("signed_out", None, &json!({ "error": "sign in first" }))
}

/// Whom a stream is for.
struct Watch {
    app: Arc<App>,
    /// The signed-in person and their session. None: nobody was signed in.
    person: Option<(auth::Person, Session)>,
    /// The page the stream belongs to; None when the session alone
    /// decides. The factory's live stream alone may be had without a sign-in.
    page: Option<FactoryPage>,
}

impl App {
    /// [`App::right_to`] for a stream, open or asked for: all of a sign-in and a
    /// factory share one ask in [`ASK_EVERY`], and each hears of its failure.
    /// It runs in a task of its own, so it goes on when who began it leaves.
    pub(super) async fn right_shared(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        self.right_ahead(person, f, ticket_acts::KEEP).await
    }

    /// [`App::right_shared`], by an answer that is not `old` seconds old yet,
    /// or else asked now.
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

    /// `answer` to a request of `headers` for `path`; an event stream of the
    /// workshop's own pages under a [`Watch`].
    pub(super) fn held(
        self: Arc<Self>,
        answer: Response<Out>,
        headers: &HeaderMap,
        path: &str,
        from: caller::CameFrom,
    ) -> Response<Out> {
        let kind = answer.headers().get(header::CONTENT_TYPE);
        if kind.is_none_or(|k| k != "text/event-stream") {
            return answer;
        }
        let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
        let Some(auth) = self.auth.get() else {
            return answer;
        };
        let Some(site) = self.site_of(host.unwrap_or(""), from) else {
            return answer;
        };
        let parts = site::segments(path);
        let page = reader::page_factory(&site, &parts);
        // Two streams belong to no factory and last as long as the session:
        // the landing page's, and a relayed one.
        let signed_in = site == Site::Industry && (parts == ["live"] || relay_route(path));
        if page.is_none() && !signed_in {
            return answer;
        }
        let cookie = cookies(headers);
        let person = self.tail_here(auth, &site).and_then(|here| {
            let person = auth.person_at(&here, cookie.as_deref(), now())?;
            let cookie = cookie?;
            Some((person, Session::Door { site: here, cookie }))
        });
        // Without a person the factory's live stream alone may go on, where
        // the repository is public: every other stream is for somebody.
        let live = site == Site::Industry && matches!(parts[..], ["factory", _, "live"]);
        let page = page.filter(|_| person.is_some() || live);
        let page = page.map(|page| FactoryPage {
            signed_in: !live,
            ..page
        });
        self.watched(answer, person, page)
    }

    /// `answer`, an event stream for `person`, under a [`Watch`].
    pub(super) fn watched(
        self: Arc<Self>,
        answer: Response<Out>,
        person: Option<(auth::Person, Session)>,
        page: Option<FactoryPage>,
    ) -> Response<Out> {
        let (parts, body) = answer.into_parts();
        let (tx, rx) = mpsc::channel(1);
        let watch = Watch {
            app: self,
            person,
            page,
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
            person: Some((person, Session::Handle(Box::new(lives)))),
            page: Some(FactoryPage {
                factory: f.to_owned(),
                signed_in: true,
            }),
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
                if let Some((person, session @ Session::Frame(_))) = &self.person
                    && !self.signed_in(person, session)
                {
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
    fn signed_in(&self, person: &auth::Person, session: &Session) -> bool {
        if let Session::Handle(lives) = session {
            return lives();
        }
        self.app.auth.get().is_some_and(|a| match session {
            Session::Door { site, cookie } => a.alive(site, cookie, now()),
            Session::Frame(id) => self.app.frame_alive(a, Seat::Obeya, id) && !person.ended(now()),
            Session::Handle(_) => false,
        })
    }

    /// Whether the page of this stream would answer now, from memory.
    fn goes_on(&self) -> bool {
        let Some((person, session)) = &self.person else {
            let page = self.page.as_ref();
            return page.is_some_and(|p| self.app.answers_anyone(p));
        };
        if !self.signed_in(person, session) {
            return false;
        }
        let Some(page) = &self.page else {
            return true;
        };
        // What anybody may have goes on for this person too, whatever the code
        // host says of them.
        if self.app.answers_anyone(page) {
            return true;
        }
        let f = &page.factory;
        if !self.has_chat(f) {
            // A name the gate does not know keeps the sign-in alone.
            let named = lock(&self.app.board.known).factories.contains(f);
            return !named || self.app.shows_labeller(f, &person.login);
        }
        self.app
            .obeya_kept
            .may_read(f, person.key())
            .is_some_and(|(at, may)| may && within(at, now(), session.ages().1))
    }

    /// Whether the workshop knows the repository of `f`: it does for each
    /// factory with a chat.
    fn has_chat(&self, f: &str) -> bool {
        lock(&self.app.board.known).repos.contains_key(f)
    }

    /// Whether the code host is to be asked about the person now. A yes
    /// counts as the ask.
    fn asks(&self) -> bool {
        let (Some((person, session)), Some(FactoryPage { factory: f, .. })) =
            (&self.person, &self.page)
        else {
            return false;
        };
        let word = self.app.obeya_kept.may_read(f, person.key());
        if !self.has_chat(f) || word.is_some_and(|(at, _)| within(at, now(), session.ages().0)) {
            return false;
        }
        self.app.asked.ask(f, person.key()).0
    }

    /// Asks the code host about the person, as their next page would, and
    /// leaves the answer where [`Watch::goes_on`] reads it. The question
    /// itself ends the sign-in of a token that is not taken, as at the door.
    async fn ask(&self) {
        if let (Some((person, session)), Some(FactoryPage { factory: f, .. })) =
            (&self.person, &self.page)
        {
            let _ = self.app.right_ahead(person, f, session.ages().0).await;
        }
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
        headers: HeaderMap,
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
        let auth = Auth::new(auth::Sites {
            origin: "http://industry.example.org".to_owned(),
        });
        let auth = auth.with_factories([WEB.to_owned()]).with_host_sites(true);
        let auth = Arc::new(auth);
        app.sign_in_with(Arc::clone(&auth));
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
        let id = auth.session_for(jules, now()).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "industry.example.org".parse().unwrap());
        let cookie = format!("industry_session={id}");
        headers.insert(header::COOKIE, cookie.parse().unwrap());
        Rig {
            _d: d,
            app,
            world,
            site,
            hidden,
            meanwhile,
            headers,
        }
    }

    impl Rig {
        /// jules signs in in another browser, as `account`, and the rig's
        /// streams are that sign-in's from now on.
        fn signs_in(&mut self, account: &str) -> auth::Person {
            let token = format!("gho_fake{account}");
            let who = auth::Person::signed_in("jules".into(), account.into(), token, i64::MAX);
            let _ = self.world.clone().person(who.key(), "jules");
            let auth = self.app.auth.get().unwrap();
            let id = auth.session_for(who.clone(), now()).unwrap();
            let cookie = format!("industry_session={id}");
            self.headers.insert(header::COOKIE, cookie.parse().unwrap());
            who
        }

        /// The factory's live stream, past its first block.
        async fn open(&self) -> Out {
            let mut req = Request::new(());
            req.headers_mut().clone_from(&self.headers);
            let answer = Arc::clone(&self.app).live_stream(WEB.to_owned(), &req);
            let path = "/factory/acme-web/live";
            let held = Arc::clone(&self.app).held(
                answer,
                &self.headers,
                path,
                caller::CameFrom::default(),
            );
            let mut body = held.into_body();
            body.frame().await.expect("its first block").unwrap();
            body
        }

        /// A stream at `path` that says what the test sends.
        fn fed(&self, path: &str) -> (mpsc::Sender<Bytes>, Out) {
            let (tx, rx) = mpsc::channel(1);
            let mut answer = Response::new(Out::new(Sse(rx)));
            let kind = HeaderValue::from_static("text/event-stream");
            answer.headers_mut().insert(header::CONTENT_TYPE, kind);
            let held = Arc::clone(&self.app).held(
                answer,
                &self.headers,
                path,
                caller::CameFrom::default(),
            );
            (tx, held.into_body())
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
        let person = |r: &Rig| {
            let cookie = r.headers[header::COOKIE].to_str().unwrap();
            let auth = r.app.auth.get().unwrap();
            auth.person(Some(cookie), now()).unwrap()
        };
        for by in [-3600, 3600] {
            let r = rig(1).await;
            let jules = person(&r);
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
                assert!(r.app.right_shared(&jules, WEB).await.is_err(), "{by}");
            }
            assert_eq!(r.site.calls(FACTS) - before, 1, "{by}");

            let r = rig(9).await;
            r.app.obeya_kept.let_in(WEB, "another");
            r.older(by);
            assert!(r.app.right_to(&person(&r), WEB).await.is_ok(), "{by}");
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
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        let slow = r.app.auth.get().unwrap().person(Some(cookie), now());
        r.older(ticket_acts::KEEP);
        let (app, slow) = (Arc::clone(&r.app), slow.unwrap());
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
            let access = workshop_sync::obeya::ObeyaAccess::new(String::new(), "key".into());
            r.app.obeya_with(access.with_factories([WEB.to_owned()]));
            let cookie = r.headers[header::COOKIE].to_str().unwrap();
            let jules = r.app.auth.get().unwrap().person(Some(cookie), now());
            let jules = jules.unwrap();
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
        let access = workshop_sync::obeya::ObeyaAccess::new(String::new(), "key".into());
        r.app.obeya_with(access.with_factories([WEB.to_owned()]));
        let auth = r.app.auth.get().unwrap();
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        let jules = auth.person(Some(cookie), now()).unwrap();
        let verifier = "v".repeat(64);
        let session = || {
            let challenge = auth::challenge(&verifier);
            let code = auth.frame_code(Seat::Obeya, &jules, &challenge, now());
            let code = code.unwrap();
            auth.frame_take(Seat::Obeya, &code, &verifier, now())
                .unwrap()
        };
        let open = |session: String| {
            let app = Arc::clone(&r.app);
            let req = Request::new(Full::new(Bytes::new()));
            app.obeya_factory(&Method::GET, "acme-web/events", req, jules.clone(), session)
        };
        let rest = async |body: Out| {
            let all = tokio::time::timeout(Duration::from_secs(16), body.collect());
            let all = all.await.expect("it went on").unwrap().to_bytes();
            String::from_utf8_lossy(&all).into_owned()
        };

        let mut body = open(session()).await.into_body();
        body.frame().await.expect("the queue").unwrap();
        r.older(ticket_acts::KEEP);
        assert!(!ends(&mut body, 40).await, "it ended for a reader");

        r.app.obeya_kept.answered(false);
        let said = rest(body).await;
        assert!(!said.contains("signed_out"), "{said}");
        let next = open(session()).await;
        assert_eq!(next.status(), StatusCode::FORBIDDEN);

        r.app.obeya_kept.answered(true);
        let id = session();
        let body = open(id.clone()).await.into_body();
        auth.frame_end(Seat::Obeya, &id, now());
        let said = rest(body).await;
        assert_eq!(said.matches("event: signed_out").count(), 1, "{said}");
    }

    /// A sign-out ends the frame sessions of the login. Their streams end
    /// with that word and ask nothing, and the person's sign-in in another
    /// browser stays.
    #[tokio::test(start_paused = true)]
    async fn a_sign_out_leaves_the_sign_in_of_another_browser() {
        let r = rig(9).await;
        let access = workshop_sync::obeya::ObeyaAccess::new(String::new(), "key".into());
        r.app.obeya_with(access.with_factories([WEB.to_owned()]));
        let auth = &r.app.auth.get().unwrap().auth;
        let here = "http://industry.example.org";
        let other = r.headers[header::COOKIE].to_str().unwrap();
        // The site knows no session of this browser once it is over.
        let jules = auth::Person::new("jules".into(), "gho_fakehere".into());
        r.app.obeya_kept.let_in(WEB, jules.key());
        let id = auth.session_for(jules.clone(), now()).unwrap();
        let verifier = "v".repeat(64);
        let code = auth.frame_code(Seat::Obeya, &jules, &auth::challenge(&verifier), now());
        let frame = auth.frame_take(Seat::Obeya, &code.unwrap(), &verifier, now());
        let req = Request::new(Full::new(Bytes::new()));
        let app = Arc::clone(&r.app);
        let open = app.obeya_factory(&Method::GET, "acme-web/events", req, jules, frame.unwrap());
        let mut body = open.await.into_body();
        body.frame().await.expect("the queue").unwrap();

        r.older(ticket_acts::KEEP);
        auth.sign_out(Some(&format!("industry_session={id}")), now());
        let rest = tokio::time::timeout(Duration::from_secs(16), body.collect());
        let rest = rest.await.expect("it went on").unwrap().to_bytes();
        let rest = String::from_utf8_lossy(&rest);
        assert_eq!(rest.matches("event: signed_out").count(), 1, "{rest}");
        assert!(lock(&r.app.asked.0).is_empty(), "it asked");
        assert!(auth.alive(here, other, now()), "the other sign-in went");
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
        let auth = r.app.auth.get().unwrap();
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        let jules = auth.person(Some(cookie), now()).unwrap();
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

    /// What the door answers the chat of the rig's sign-in that asks for its
    /// stream: None lets it in.
    async fn door(r: &Rig) -> Option<StatusCode> {
        let mut headers = r.headers.clone();
        headers.insert(header::HOST, "chat.example.org".parse().unwrap());
        let path = "/api/acme-web/events".to_owned();
        let gate = r.app.page_gate(
            headers,
            path,
            String::new(),
            Method::GET,
            caller::CameFrom::default(),
        );
        gate.await.map(|a| a.status())
    }

    /// A chat that is refused asks the door again every 30 seconds. However
    /// many windows do, the code host is asked once a minute between them and
    /// the streams that are open, and each reads what came of that. Once it
    /// answers again they are let in within a minute.
    #[tokio::test(start_paused = true)]
    async fn the_chats_that_ask_again_share_the_streams_ask() {
        let r = rig_with(1, FACTS, Fault::Unreachable).await;
        let mut open = r.open().await;
        r.older(ticket_acts::KEEP);
        let before = r.site.calls(FACTS);
        for _ in 0..10 {
            let two = tokio::join!(door(&r), door(&r));
            assert_eq!(
                two,
                (Some(StatusCode::BAD_GATEWAY), Some(StatusCode::BAD_GATEWAY))
            );
            assert!(!ends(&mut open, 30).await, "it ended");
        }
        assert_eq!(r.site.calls(FACTS) - before, 5);
        r.app.obeya_kept.answered(true);
        assert_eq!(door(&r).await, None);
    }

    /// An ask whose window is closed before the answer goes on, and the next
    /// window hears what came of it.
    #[tokio::test(start_paused = true)]
    async fn an_ask_outlasts_the_window_that_began_it() {
        let r = rig_with(1, FACTS, Fault::Unreachable).await;
        r.older(ticket_acts::KEEP);
        let before = r.site.calls(FACTS);
        let left = tokio::time::timeout(Duration::ZERO, door(&r)).await;
        assert!(left.is_err(), "it answered before the window closed");
        assert_eq!(door(&r).await, Some(StatusCode::BAD_GATEWAY));
        assert_eq!(r.site.calls(FACTS) - before, 1);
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
        let (tx, mut body) = r.fed("/factory/acme-web/live");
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
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        let jules = r
            .app
            .auth
            .get()
            .unwrap()
            .person(Some(cookie), now())
            .unwrap();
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
        let auth = Arc::clone(&r.app.auth.get().unwrap().auth);
        let here = "http://industry.example.org";
        let door = |cookie| Session::Door {
            site: here.to_owned(),
            cookie,
        };
        let other = r.headers[header::COOKIE].to_str().unwrap().to_owned();
        // The site does not know this token.
        let ends_at = now() + 2;
        let token = "gho_fakeshort".to_owned();
        let short = auth::Person::signed_in("jules".into(), "1".into(), token, ends_at);
        r.app.obeya_kept.let_in(WEB, short.key());
        let id = auth.session_for(short.clone(), now()).unwrap();
        let cookie = format!("industry_session={id}");
        r.headers.insert(header::COOKIE, cookie.parse().unwrap());
        // It says nothing, so the look every 15 seconds alone ends it.
        let (_tx, mut body) = r.fed("/factory/acme-web/live");
        assert!(!ends(&mut body, 1).await, "it ended before");
        let watch = Watch {
            app: Arc::clone(&r.app),
            person: Some((short, door(cookie))),
            page: Some(FactoryPage {
                factory: WEB.to_owned(),
                signed_in: false,
            }),
        };
        while now() < ends_at {
            std::thread::sleep(Duration::from_millis(50));
        }
        r.older(ticket_acts::KEEP);
        assert!(ends(&mut body, 16).await, "it went on");
        // An ask counts for all streams of the sign-in for a minute.
        assert!(lock(&r.app.asked.0).is_empty(), "it asked");
        watch.ask().await;
        assert!(auth.alive(here, &other, now()), "the other sign-in went");

        let refused = auth::Person::new("jules".into(), "gho_fakegone".into());
        r.app.obeya_kept.let_in(WEB, refused.key());
        r.older(ticket_acts::KEEP);
        let id = auth.session_for(refused.clone(), now()).unwrap();
        let cookie = format!("industry_session={id}");
        let watch = Watch {
            person: Some((refused, door(cookie))),
            ..watch
        };
        watch.ask().await;
        assert!(!auth.alive(here, &other, now()), "the account stayed");
    }

    /// An ask beside a stream has nobody waiting for its answer. A token that
    /// it finds refused ends each sign-in of the account all the same, before
    /// the person asks for anything.
    #[tokio::test(start_paused = true)]
    async fn an_ask_beside_a_stream_ends_the_sign_ins_it_finds_refused() {
        let mut r = rig_with(1, FACTS, Fault::SignedOut).await;
        let mut body = r.open().await;
        let here = "http://industry.example.org";
        let own = r.headers[header::COOKIE].to_str().unwrap().to_owned();
        r.signs_in("1");
        let same = r.headers[header::COOKIE].to_str().unwrap().to_owned();
        r.signs_in("2");
        let next = r.headers[header::COOKIE].to_str().unwrap().to_owned();
        assert!(!ends(&mut body, 14).await, "it ended before");
        r.older(ticket_acts::KEEP);
        assert!(ends(&mut body, 16).await, "it went on");
        let auth = r.app.auth.get().unwrap();
        assert!(!auth.alive(here, &own, now()), "its own sign-in stayed");
        assert!(
            !auth.alive(here, &same, now()),
            "the account's other stayed"
        );
        assert!(auth.alive(here, &next, now()), "another account's went");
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
    /// refused nothing: the ask beside a stream ends no other sign-in.
    #[tokio::test(start_paused = true)]
    async fn an_ask_that_was_lent_no_token_ends_no_other_sign_in() {
        let mut r = rig(9).await;
        let here = "http://industry.example.org";
        let own = r.headers[header::COOKIE].to_str().unwrap().to_owned();
        r.signs_in("1");
        let beside = r.headers[header::COOKIE].to_str().unwrap().to_owned();
        let auth = Arc::clone(&r.app.auth.get().unwrap().auth);
        let person = auth.person(Some(&own), now()).unwrap();
        r.older(ticket_acts::KEEP);
        let watch = Watch {
            app: Arc::clone(&r.app),
            person: Some((
                person.clone(),
                Session::Door {
                    site: here.to_owned(),
                    cookie: own.clone(),
                },
            )),
            page: Some(FactoryPage {
                factory: WEB.to_owned(),
                signed_in: false,
            }),
        };
        auth.sign_out(Some(&own), now());
        // What the lender answers, and the site after it.
        assert!(auth.person_by_key(person.key(), now()).is_none());
        let key = tehas_ports::PersonKey::new(person.key().to_owned());
        r.world.sign_out(&key);
        watch.ask().await;
        assert!(auth.alive(here, &beside, now()), "the other sign-in went");
    }

    /// The same for a stream of the program. What its question was answered is
    /// told once: a second time would count as another question's, and end the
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
            person: Some((person.clone(), Session::Handle(Box::new(|| true)))),
            page: Some(FactoryPage {
                factory: WEB.to_owned(),
                signed_in: false,
            }),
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
        let here = "http://industry.example.org";
        let cookie = |r: &Rig| r.headers[header::COOKIE].to_str().unwrap().to_owned();
        let auth = Arc::clone(&r.app.auth.get().unwrap().auth);
        let key = |cookie: &str| {
            let who = auth.person(Some(cookie), now()).unwrap();
            tehas_ports::PersonKey::new(who.key().to_owned())
        };
        let (old, mut headers) = (cookie(&r), r.headers.clone());
        headers.insert(header::HOST, "chat.example.org".parse().unwrap());
        r.signs_in("1");
        let beside = cookie(&r);
        r.older(ticket_acts::KEEP);
        let app = Arc::clone(&r.app);
        let ask = |headers: &HeaderMap| {
            let (app, headers) = (Arc::clone(&app), headers.clone());
            tokio::spawn(async move {
                let path = "/api/acme-web/events".to_owned();
                let from = caller::CameFrom::default();
                app.page_gate(headers, path, String::new(), Method::GET, from)
                    .await
            })
        };
        let first = ask(&headers);
        tokio::task::spawn_blocking(move || gate.arrived())
            .await
            .unwrap();
        r.signs_in("1");
        let newer = cookie(&r);
        let joined = ask(&headers);
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        let its = key(&old);
        if signs_out {
            auth.sign_out(Some(&old), now());
        }
        r.world.sign_out(&its);
        if first_left {
            first.abort();
        }
        gate.open();
        let left = (!first_left).then_some(first);
        for window in std::iter::once(joined).chain(left) {
            let said = window.await.unwrap().map(|a| a.status());
            assert_eq!(said, Some(StatusCode::UNAUTHORIZED));
        }
        assert!(!auth.alive(here, &old, now()), "its own stayed");
        assert!(!auth.alive(here, &beside, now()), "an older one stayed");
        assert!(auth.alive(here, &newer, now()), "the newer one went");
        assert_eq!(door(&r).await, None);
        r.world.sign_out(&key(&newer));
        r.older(ticket_acts::KEEP);
        assert_eq!(door(&r).await, Some(StatusCode::UNAUTHORIZED));
        assert!(!auth.alive(here, &newer, now()), "it stayed");
    }

    /// A relayed stream comes whole for as long as its person is signed in,
    /// however long and large it is, and ends with the session.
    #[tokio::test(start_paused = true)]
    async fn a_relayed_stream_lasts_as_long_as_the_session() {
        let r = rig(1).await;
        let (tx, mut body) = r.fed("/relay/obeya/f/acme-web/events");
        let block = Bytes::from(vec![b'x'; 1024 * 1024]);
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_secs(60)).await;
            tx.send(block.clone()).await.unwrap();
            let got = body.frame().await.expect("it goes on").unwrap();
            assert_eq!(got.into_data().unwrap(), block);
        }
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        r.app.auth.get().unwrap().sign_out(Some(cookie), now());
        assert!(ends(&mut body, 16).await, "it went on");
        assert!(tx.is_closed(), "the other end is still open");
    }

    /// The landing page's own stream is of no factory. It goes on while its
    /// person is signed in and ends with the sign-out.
    #[tokio::test(start_paused = true)]
    async fn the_landing_page_s_stream_ends_with_the_sign_out() {
        let r = rig(1).await;
        let (_tx, mut body) = r.fed("/live");
        assert!(!ends(&mut body, 40).await, "it ended");
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        r.app.auth.get().unwrap().sign_out(Some(cookie), now());
        assert!(ends(&mut body, 16).await, "it went on");
    }

    /// So it does beside a cookie in another script.
    #[tokio::test(start_paused = true)]
    async fn a_stream_is_held_beside_a_cookie_in_another_script() {
        let mut r = rig(1).await;
        let ours = r.headers[header::COOKIE].to_str().unwrap().to_owned();
        let both = HeaderValue::from_bytes(format!("a=\u{e9}; {ours}").as_bytes());
        r.headers.insert(header::COOKIE, both.unwrap());
        let (_tx, mut body) = r.fed("/relay/obeya/f/acme-web/events");
        assert!(!ends(&mut body, 40).await, "it ended");
        r.app.auth.get().unwrap().sign_out(Some(&ours), now());
        assert!(ends(&mut body, 16).await, "it went on");
    }

    /// The door watches a stream under a name that the host's proxy serves
    /// as under the workshop's own: it ends with the sign-out.
    #[tokio::test(start_paused = true)]
    async fn a_stream_under_a_proxys_name_ends_with_the_sign_out() {
        for (host, path) in [
            ("chat.tehas", "/api/acme-web/events?viewer=wa"),
            ("industry.tehas", "/factory/acme-web/live"),
        ] {
            let r = rig(9).await;
            let ours = r.headers[header::COOKIE].to_str().unwrap();
            let mut req = Request::get(path)
                .header(header::HOST, host)
                .header(header::COOKIE, ours)
                .body(axum::body::Body::empty())
                .unwrap();
            req.extensions_mut().insert(caller::CameFrom(None, true));
            let answer = Arc::clone(&r.app).ask_door(req).await;
            assert_eq!(answer.status(), StatusCode::OK, "{host}");
            let mut body = answer.into_body();
            assert!(!ends(&mut body, 40).await, "it ended: {host}");
            r.app.auth.get().unwrap().sign_out(Some(ours), now());
            assert!(ends(&mut body, 16).await, "it went on: {host}");
        }
    }

    /// The chat's stream says nothing without a sign-in, also where the
    /// repository is public, and ends: so does one whose sign-in ended
    /// between the door and the stream's first look. A page that follows the
    /// repository keeps its own.
    #[tokio::test(start_paused = true)]
    async fn a_chat_s_stream_needs_a_sign_in_also_where_the_repository_is_public() {
        for (host, path, stays) in [
            ("chat.example.org", "/api/acme-web/events", false),
            ("industry.example.org", "/factory/acme-web/live", true),
        ] {
            let mut r = rig(9).await;
            let site: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
            r.app
                .read_public_words(&[(WEB.to_owned(), site)].into())
                .await;
            assert!(r.app.open_to_anyone(WEB));
            r.headers.insert(header::HOST, host.parse().unwrap());
            let line = Bytes::from("data: a line\n\n");

            // Signed in both go on, and end with the sign-out.
            let (tx, mut body) = r.fed(path);
            tx.send(line.clone()).await.unwrap();
            let got = body.frame().await.expect("it goes on").unwrap();
            assert_eq!(got.into_data().unwrap(), line, "{path}");
            assert!(!ends(&mut body, 40).await, "it ended: {path}");
            let cookie = r.headers[header::COOKIE].to_str().unwrap();
            r.app.auth.get().unwrap().sign_out(Some(cookie), now());
            assert!(ends(&mut body, 16).await, "it went on: {path}");

            // With the cookie of the sign-in that ended, and with none.
            for _ in 0..2 {
                let (tx, mut body) = r.fed(path);
                tx.send(line.clone()).await.unwrap();
                let said = body.frame().await.map(|b| b.unwrap().into_data().unwrap());
                assert_eq!(said, stays.then(|| line.clone()), "{path}");
                assert_eq!(ends(&mut body, 40).await, !stays, "{path}");
                r.headers.remove(header::COOKIE);
            }
        }
    }

    /// A ticket's stream wants a person on each site that has it, also where
    /// the repository is public and the ticket's page answers anybody: one
    /// whose sign-in ended before the stream's first look says nothing and
    /// ends. The factory's live stream goes on for somebody not signed in.
    #[tokio::test(start_paused = true)]
    async fn a_ticket_s_stream_needs_a_sign_in_also_where_the_repository_is_public() {
        let mut r = rig(9).await;
        let site: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
        r.app
            .read_public_words(&[(WEB.to_owned(), site)].into())
            .await;
        assert!(r.app.open_to_anyone(WEB));
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        r.app.auth.get().unwrap().sign_out(Some(cookie), now());
        let line = Bytes::from("data: a line\n\n");
        let mut wrong = Vec::new();
        // With the cookie of the sign-in that ended, and with none.
        for with in ["an ended sign-in", "no cookie"] {
            for (host, path, stays) in [
                ("industry", "/api/acme-web/ticket/9/events", false),
                ("chat", "/api/acme-web/ticket/9/events", false),
                ("acme-web-host", "/api/ticket/9/events", false),
                ("industry", "/factory/acme-web/live", true),
            ] {
                let name = format!("{host}.example.org");
                r.headers.insert(header::HOST, name.parse().unwrap());
                let (tx, mut body) = r.fed(path);
                tx.send(line.clone()).await.unwrap();
                let said = body.frame().await.map(|b| b.unwrap().into_data().unwrap());
                let ended = ends(&mut body, 16).await;
                if said != stays.then(|| line.clone()) || ended == stays {
                    wrong.push(format!(
                        "{host}{path} with {with}: {said:?}, ended: {ended}"
                    ));
                }
            }
            r.headers.remove(header::COOKIE);
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// The repository being public, the factory's live stream goes on for whom
    /// the code host refuses as for nobody signed in, and ends with their
    /// sign-in. What is for a person ends, and Obeya takes no ticket of theirs.
    #[tokio::test(start_paused = true)]
    async fn whom_the_code_host_refuses_keeps_the_live_stream_of_a_public_repository() {
        for (host, path, stays) in [
            ("industry", "/factory/acme-web/live", true),
            ("industry", "/api/acme-web/ticket/9/events", false),
            ("chat", "/api/acme-web/events", false),
        ] {
            let mut r = rig_with(1, FACTS, Fault::Forbidden).await;
            let site: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
            r.app
                .read_public_words(&[(WEB.to_owned(), site)].into())
                .await;
            assert!(r.app.open_to_anyone(WEB));
            let name = format!("{host}.example.org");
            r.headers.insert(header::HOST, name.parse().unwrap());
            let (_tx, mut body) = r.fed(path);
            r.older(ticket_acts::KEEP);
            assert_eq!(ends(&mut body, 60).await, !stays, "{path}");
            let cookie = r.headers[header::COOKIE].to_str().unwrap();
            r.app.auth.get().unwrap().sign_out(Some(cookie), now());
            assert!(ends(&mut body, 16).await, "it went on: {path}");
        }

        let r = rig_with(1, FACTS, Fault::Forbidden).await;
        let site: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
        r.app
            .read_public_words(&[(WEB.to_owned(), site)].into())
            .await;
        r.older(ticket_acts::KEEP);
        let access = workshop_sync::obeya::ObeyaAccess::new(String::new(), "key".into());
        r.app.obeya_with(access.with_factories([WEB.to_owned()]));
        let auth = r.app.auth.get().unwrap();
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        let jules = auth.person(Some(cookie), now()).unwrap();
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

    /// An open stream is no use of the session: it ends with it.
    #[tokio::test]
    async fn an_open_stream_does_not_keep_a_session() {
        let r = rig(1).await;
        let auth = r.app.auth.get().unwrap();
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        let here = "http://industry.example.org";
        let later = now() + auth::IDLE;
        assert!(auth.alive(here, cookie, later));
        assert!(!auth.alive(here, cookie, later + 60));
        assert!(auth.person_at(here, Some(cookie), later + 60).is_none());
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
            let auth = r.app.auth.get().unwrap();
            let cookie = r.headers[header::COOKIE].to_str().unwrap();
            let person = auth.person(Some(cookie), now()).unwrap();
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
        let cookie = r.headers[header::COOKIE].to_str().unwrap();
        let person = r.app.auth.get().unwrap().person(Some(cookie), now());
        let (app, person) = (Arc::clone(&r.app), person.unwrap());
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
