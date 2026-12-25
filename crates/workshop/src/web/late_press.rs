//! Laws of a press whose body comes late: the sign-in and the right to read
//! asked again after it (`App::whole`), with what was kept of the right over;
//! and of one whose body does not come.

use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};

use super::*;
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, IdentityOp, Op, World};
use tehas_ports::{Actor, Scope};

const F: &str = "acme-web";
/// The number the World gives the account of jules, who filed #398: a ticket
/// is its author's by that number.
const ACCOUNT: &str = "id-jules";

/// A sign-in of jules.
fn jules(token: &str) -> auth::Person {
    auth::Person::signed_in("jules".into(), ACCOUNT.into(), token.into(), i64::MAX)
}

/// A body that comes whole once `0` ran.
struct Late<G>(Option<(G, Bytes)>);

impl<G: FnOnce() + Unpin> Body for Late<G> {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.0.take().map(|(came, body)| {
            came();
            Ok(hyper::body::Frame::data(body))
        }))
    }
}

/// A body that never comes.
struct Never;

impl Body for Never {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, Infallible>>> {
        Poll::Pending
    }
}

/// A factory's session that counts what is said to it.
#[derive(Default)]
struct Said(AtomicU64);

impl Sink for Said {
    fn input(&self, _: Input) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

/// What ends while the body of a press comes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ends {
    Nothing,
    /// The right to read the repository.
    Right,
    /// The sign-in.
    SignIn,
}

/// The workshop with jules signed in, who may read the repository of [`F`]
/// and is an operator of it.
struct Shop {
    _dir: testing::TestDir,
    app: Arc<App>,
    auth: Arc<Auth>,
    store: Arc<Store>,
    world: World,
    said: Arc<Said>,
    cookie: String,
    /// What happens as the second question of the right to read ends.
    second: Arc<Mutex<Option<Then>>>,
}

type Then = Box<dyn FnOnce() + Send>;

/// Every press of a person whose body is read, by its name here, with one
/// that reads.
const PRESSES: [(&str, &str); 6] = [
    ("ticket's say", r#"{"text":"Noted."}"#),
    ("act", r#"{"kind":"hold","reason":"not yet"}"#),
    ("milestones", r#"{"action":"drop","milestone":1}"#),
    ("say", r#"{"text":"Hello."}"#),
    ("waits", r#"{"issue":398}"#),
    ("queue", r#"{"kind":"loose","issue":398,"at":0}"#),
];

impl Shop {
    async fn press<B>(&self, what: &str, body: B) -> Response<Out>
    where
        B: Body<Data = Bytes, Error = Infallible> + Send + 'static,
    {
        let app = Arc::clone(&self.app);
        let req = Request::builder()
            .method(Method::POST)
            .header(header::HOST, "industry.tehas")
            .header(header::ORIGIN, "http://industry.tehas")
            .header(header::COOKIE, &self.cookie)
            .header("x-viewer", "window-1")
            .body(body)
            .unwrap();
        let tab = app.board.tabs.get(F).unwrap();
        match what {
            "ticket's say" => Arc::clone(&app).ticket_say(F, "398", req).await,
            "act" => Arc::clone(&app).ticket_act(F, "398", req).await,
            "milestones" => app.press_milestone(F, req).await,
            "say" => app.say(F, tab, req).await,
            "waits" => app.press_wait(F, tab, req).await,
            "control" => app.control(F, tab, req).await,
            "queue" => {
                app.move_queue(F, tab, req, ([192, 0, 2, 1], 1).into())
                    .await
            }
            _ => panic!("no press {what}"),
        }
    }
}

/// `body` pressed as `what` by a person who may read when the head comes:
/// the status, and what the press left: how often the workshop's app was used,
/// the rows of the chat, and whether the milestones' pass was woken. What
/// `ends` does so while the body comes, and what was kept of the right is over.
async fn pressed(what: &str, body: &'static str, ends: Ends) -> (StatusCode, u64, usize, bool) {
    let s = shop(ends == Ends::Right);
    let (app, auth, cookie) = (Arc::clone(&s.app), Arc::clone(&s.auth), s.cookie.clone());
    let came = move || {
        app.obeya_kept.age(ticket_acts::KEEP + 1);
        if ends == Ends::SignIn {
            auth.sign_out(Some(&cookie), now());
        }
    };
    let late = Late(Some((came, Bytes::from(body))));
    let answer = s.press(what, late).await.status();
    let (app, world, store) = (&s.app, &s.world, &s.store);
    let as_app: u64 = [Scope::Read, Scope::Full]
        .map(|scope| world.sent_by(&Actor::Ours(scope)))
        .iter()
        .sum();
    let wanted = app.milestones_wanted(F).unwrap();
    let woken = tokio::time::timeout(Duration::from_millis(20), wanted.notified()).await;
    (
        answer,
        as_app,
        store
            .chat(
                F,
                398,
                Whose {
                    login: "jules",
                    account: ACCOUNT,
                },
            )
            .unwrap()
            .len(),
        woken.is_ok(),
    )
}

/// The shop, whose code host refuses the person the repository after the first
/// question when the right is `lost`.
fn shop(lost: bool) -> Shop {
    shop_of(lost, settings::Tickets::Labels)
}

/// [`shop`], whose factory keeps its tickets as `tickets` says.
fn shop_of(lost: bool, tickets: settings::Tickets) -> Shop {
    let d = testing::TestDir::new("late-press");
    let said = Arc::new(Said::default());
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let app = App::new(
        Arc::clone(&store),
        broadcast::channel(16).0,
        vec![(F.to_owned(), Arc::clone(&said) as Arc<dyn Sink>)],
    );
    let auth = Arc::new(Auth::new(auth::Sites {
        origin: "http://industry.tehas".to_owned(),
    }));
    app.sign_in_with(Arc::clone(&auth));
    app.set_known(Known {
        factories: BTreeSet::from([F.to_owned()]),
        repos: BTreeMap::from([(F.to_owned(), "acme/acme-web".to_owned())]),
        endpoints: Vec::new(),
    });
    let jules = jules("gho_secret");
    let world = World::new()
        .private()
        .person(jules.key(), "jules")
        .ticket(398, |t| t.title("Part 398").author("jules"));
    let second: Arc<Mutex<Option<Then>>> = Arc::default();
    let then = Arc::clone(&second);
    let mut site =
        Faulty::new(FakeSite::new(&world)).when(Op::Identity(IdentityOp::Standing), 2, move |_| {
            let then = lock(&then).take();
            if let Some(then) = then {
                then();
            }
        });
    if lost {
        site = site
            .on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
            .after(1);
    }
    let site: Arc<dyn tehas_ports::Site> = Arc::new(site);
    app.keep_tickets(
        vec![TicketSetup {
            factory: F.into(),
            repo: "acme/acme-web".into(),
            tickets,
            markers: BTreeSet::from(["jules".to_owned()]),
            machine: Default::default(),
        }],
        BTreeMap::from([(F.to_owned(), Arc::clone(&site))]),
    );
    app.keep_milestones(
        vec![Setup {
            factory: F.to_owned(),
            repo: "acme/acme-web".to_owned(),
            release: Some(settings::Release {
                files: vec!["Cargo.toml".into()],
                pattern: "version = \"{version}\"".into(),
                roll: settings::Roll::Off,
            }),
            mode: settings::Milestones::Industry,
            control: None,
            allowed: Default::default(),
        }],
        BTreeMap::from([(
            F.to_owned(),
            milestones::Sites {
                queue: workshop_sync::open_work::QueueSite::new(Arc::clone(&site)),
                person: Some(site),
            },
        )]),
    );
    let id = auth.session_for(jules, now()).unwrap();
    Shop {
        _dir: d,
        app,
        auth,
        store,
        world,
        said,
        cookie: format!("{}={id}", auth::COOKIE),
        second,
    }
}

/// `with` is the answer to one who may still read. The app is used once for
/// the first question, which a right that is lost leaves as the one use.
async fn late(what: &str, body: &'static str, with: StatusCode) {
    let kept = pressed(what, body, Ends::Nothing).await;
    assert_eq!(kept.0, with, "{body}: the right stands");
    assert!(kept.1 > 1, "{body}: a press with the right uses the app");
    let lost = pressed(what, body, Ends::Right).await;
    assert_eq!(lost, (StatusCode::FORBIDDEN, 1, 0, false), "{body}");
    let out = pressed(what, body, Ends::SignIn).await;
    assert_eq!(out, (StatusCode::UNAUTHORIZED, 1, 0, false), "{body}");
}

#[tokio::test]
async fn a_message_whose_body_comes_late_asks_again() {
    late("ticket's say", r#"{"text":"Noted."}"#, StatusCode::OK).await;
}

#[tokio::test]
async fn a_ticket_press_whose_body_comes_late_asks_again() {
    late(
        "act",
        r#"{"kind":"hold","reason":"not yet"}"#,
        StatusCode::CONFLICT,
    )
    .await;
}

#[tokio::test]
async fn a_milestones_press_whose_body_comes_late_asks_again() {
    for body in [
        r#"{"action":"pull","epic":405,"into":"next"}"#,
        r#"{"action":"drop","milestone":1}"#,
        r#"{"action":"patch"}"#,
    ] {
        late("milestones", body, StatusCode::CONFLICT).await;
    }
}

/// A press in the chat whose person signs out, or may no longer read the
/// repository, while its body comes is not made.
#[tokio::test]
async fn a_press_in_the_chat_whose_body_comes_late_asks_again() {
    for (what, body) in PRESSES.into_iter().skip(3) {
        for (ends, want) in [
            (Ends::Nothing, None),
            (Ends::SignIn, Some(StatusCode::UNAUTHORIZED)),
            (Ends::Right, Some(StatusCode::FORBIDDEN)),
        ] {
            let s = shop(ends == Ends::Right);
            let app = Arc::clone(&s.app);
            let (auth, cookie) = (Arc::clone(&s.auth), s.cookie.clone());
            let taken = Request::builder().header(header::HOST, "industry.tehas");
            let taken = taken.header("x-viewer", "window-1");
            let taken = taken.header(header::COOKIE, &s.cookie).body(()).unwrap();
            let tab = s.app.board.tabs.get(F).unwrap();
            lock(&tab.presence).join("window-1", now());
            assert_eq!(s.app.control(F, tab, taken).await.status(), StatusCode::OK);
            let jules = s.auth.person(Some(&s.cookie), now()).unwrap();
            assert_eq!(s.app.reads(&jules, F).await.ok(), Some(Some(false)));
            let came = move || {
                app.obeya_kept.age(ticket_acts::KEEP + 1);
                if ends == Ends::SignIn {
                    auth.sign_out(Some(&cookie), now());
                }
            };
            let late = Late(Some((came, Bytes::from(body))));
            let status = s.press(what, late).await.status();
            let said = s.said.0.load(Ordering::Relaxed);
            let no = [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN];
            let refused = no.contains(&status).then_some(status);
            assert_eq!(refused, want, "{what}, {ends:?}: {status}");
            let made = u64::from(what == "say" && want.is_none());
            assert_eq!(said, made, "{what}, {ends:?}");
        }
    }
}

/// A press that waits for the one before it asks for the right after the
/// wait, and not before it alone.
#[tokio::test]
async fn a_ticket_press_that_waited_its_turn_asks_again() {
    for lost in [false, true] {
        let s = Arc::new(shop(lost));
        let turn = s.app.tickets.get().unwrap().turn(F, 398).lock_owned().await;
        let (here, body_came) = tokio::sync::oneshot::channel();
        let body = Late(Some((
            move || here.send(()).unwrap(),
            Bytes::from(r#"{"kind":"hold","reason":"not yet"}"#),
        )));
        let press = tokio::spawn({
            let s = Arc::clone(&s);
            async move { s.press("act", body).await.status() }
        });
        body_came.await.unwrap();
        // It waits for its turn by now, whatever it asks before.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!press.is_finished());
        s.app.obeya_kept.age(ticket_acts::KEEP + 1);
        drop(turn);
        let status = press.await.unwrap();
        assert_eq!(status == StatusCode::FORBIDDEN, lost, "{status}");
    }
}

/// An image reader that takes longer than an answer of the right is kept.
struct Slow(Arc<App>);

impl crate::attach::See for Slow {
    fn see<'a>(&'a self, _: &'a str, _: &'a [u8]) -> workshop_sync::ticket_chat::Fut<'a, String> {
        self.0.obeya_kept.age(ticket_acts::KEEP + 1);
        Box::pin(async { Ok("words".to_owned()) })
    }
}

/// An assistant that says nothing.
struct Mute;

impl Ask for Mute {
    fn ask<'a>(
        &'a self,
        _: &'a [workshop_sync::assistant::Message],
        _: &'a [workshop_sync::assistant::Tool],
    ) -> workshop_sync::ticket_chat::Fut<'a, workshop_sync::assistant::Answer> {
        Box::pin(std::future::pending())
    }
}

/// A message whose files take long to read asks for the right after them.
#[tokio::test]
async fn a_message_asks_again_after_its_files() {
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nmade up");
    let file = json!({"name": "a.png", "data": data});
    let body = json!({"text": "Noted.", "files": [file]}).to_string();
    for lost in [false, true] {
        let s = shop(lost);
        s.app.keep_assistant(Arc::new(Mute), BTreeMap::new());
        s.app.keep_images(crate::attach::Images {
            vision: None,
            ocr: Box::new(Slow(Arc::clone(&s.app))),
        });
        let late = Late(Some((|| (), Bytes::from(body.clone()))));
        let status = s.press("ticket's say", late).await.status();
        let who = Whose {
            login: "jules",
            account: ACCOUNT,
        };
        let rows = s.store.chat(F, 398, who).unwrap().len();
        let want = if lost {
            (StatusCode::FORBIDDEN, 0)
        } else {
            (StatusCode::OK, 2)
        };
        assert_eq!((status, rows), want);
    }
}

/// The question after the body is one of its own: a sign-in that opened while
/// the body came was there when it was asked, and its refusal ends that one
/// with the older ones.
#[tokio::test]
async fn a_refusal_after_the_body_counts_from_the_question_after_it() {
    for (what, body) in PRESSES {
        let s = shop(false);
        let person = || jules("gho_again");
        let opens = |auth: &Auth| {
            let id = auth.session_for(person(), now()).unwrap();
            format!("{}={id}", auth::COOKIE)
        };
        let older = opens(&s.auth);
        let own = s.auth.person(Some(&s.cookie), now()).unwrap();
        let (between, seen) = std::sync::mpsc::channel();
        let (app, auth, world) = (Arc::clone(&s.app), Arc::clone(&s.auth), s.world.clone());
        let came = move || {
            app.obeya_kept.age(ticket_acts::KEEP + 1);
            let id = auth.session_for(person(), now()).unwrap();
            between.send(format!("{}={id}", auth::COOKIE)).unwrap();
            world.sign_out(&tehas_ports::PersonKey::new(own.key().to_owned()));
        };
        let late = Late(Some((came, Bytes::from(body))));
        let status = s.press(what, late).await.status();
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{what}");
        for ended in [&s.cookie, &older, &seen.recv().unwrap()] {
            assert!(s.auth.person(Some(ended), now()).is_none(), "{what}");
        }
        let newer = opens(&s.auth);
        assert!(s.auth.person(Some(&newer), now()).is_some(), "{what}");
    }
}

/// What a press asks the code host once the right to read is known is a
/// question of its own: a sign-in that opened after the page took the person
/// was there when it was asked, and its refusal ends that one with the older
/// ones.
#[tokio::test]
async fn a_press_that_is_refused_counts_from_its_own_question() {
    for (what, body) in [
        ("act", r#"{"kind":"start"}"#),
        ("milestones", r#"{"action":"patch"}"#),
    ] {
        let s = shop_of(false, settings::Tickets::Managed);
        let person = || jules("gho_again");
        let opens = |auth: &Auth| {
            let id = auth.session_for(person(), now()).unwrap();
            format!("{}={id}", auth::COOKIE)
        };
        let older = opens(&s.auth);
        let own = s.auth.person(Some(&s.cookie), now()).unwrap();
        let (between, seen) = std::sync::mpsc::channel();
        let (auth, world) = (Arc::clone(&s.auth), s.world.clone());
        *lock(&s.second) = Some(Box::new(move || {
            let id = auth.session_for(person(), now()).unwrap();
            between.send(format!("{}={id}", auth::COOKIE)).unwrap();
            world.sign_out(&tehas_ports::PersonKey::new(own.key().to_owned()));
        }));
        let app = Arc::clone(&s.app);
        let came = move || app.obeya_kept.age(ticket_acts::KEEP + 1);
        let late = Late(Some((came, Bytes::from(body))));
        let answer = s.press(what, late).await;
        let status = answer.status();
        let said = answer.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}: {said:?}");
        let between = seen.try_recv().expect("the right was asked twice");
        for ended in [&s.cookie, &older, &between] {
            assert!(s.auth.person(Some(ended), now()).is_none(), "{body}");
        }
        let newer = opens(&s.auth);
        assert!(s.auth.person(Some(&newer), now()).is_some(), "{body}");
    }
}

/// So does a withdrawal: the person's own write is asked for later than the
/// door that took them.
#[tokio::test]
async fn a_withdrawal_that_is_refused_counts_from_its_own_question() {
    let s = shop_of(false, settings::Tickets::Managed);
    let access = workshop_sync::obeya::ObeyaAccess::new("http://obeya.tehas".into(), "k".into());
    let access = access.with_factories([F.to_owned()]);
    let own = s.auth.person(Some(&s.cookie), now()).unwrap();
    assert_eq!(s.app.reads(&own, F).await.ok(), Some(Some(false)));
    let again = jules("gho_again");
    let between = s.auth.session_for(again, now()).unwrap();
    let key = tehas_ports::PersonKey::new(own.key().to_owned());
    s.world.sign_out(&key);
    let (t, setup, n) = s.app.ticket_of(F, "398").map_err(|r| r.status()).unwrap();
    let walk = Walk {
        kept: &s.app.obeya_kept,
        access: &access,
        auth: s.app.auth.get().unwrap(),
    };
    let asked = json!({"reason": "gone"});
    let which = ticket_acts::Walk::Withdraw;
    let said = s.app.walk(&walk, t, setup, n, which, asked, &own).await;
    let status = said.map_err(|r| r.status()).unwrap_err();
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for ended in [&s.cookie, &format!("{}={between}", auth::COOKIE)] {
        assert!(s.auth.person(Some(ended), now()).is_none());
    }
}

/// Whether a person may triage is asked with their token too: its refusal
/// ends the account's sign-ins.
#[tokio::test]
async fn a_refusal_of_the_right_to_triage_ends_the_sign_ins() {
    let s = shop(false);
    let access =
        workshop_sync::obeya::ObeyaAccess::new("http://obeya.tehas".into(), "test-key".into());
    s.app.obeya_with(access.with_factories([F.to_owned()]));
    let own = s.auth.person(Some(&s.cookie), now()).unwrap();
    let again = jules("gho_again");
    let opens = || s.auth.session_for(again.clone(), now()).unwrap();
    let older = format!("{}={}", auth::COOKIE, opens());
    assert_eq!(s.app.obeya_triage(&own, F).await, Some(false));
    s.app.obeya_kept.age(ticket_acts::KEEP + 1);
    let key = tehas_ports::PersonKey::new(own.key().to_owned());
    s.world.sign_out(&key);
    assert_eq!(s.app.obeya_triage(&own, F).await, None);
    for ended in [&s.cookie, &older] {
        assert!(s.auth.person(Some(ended), now()).is_none());
    }
}

/// An operator who may not read the repository presses nothing in the chat,
/// and is told so before any of the body.
#[tokio::test(start_paused = true)]
async fn an_operator_who_may_not_read_presses_nothing_in_the_chat() {
    for what in ["say", "waits", "queue", "control"] {
        let s = shop(true);
        let jules = s.auth.person(Some(&s.cookie), now()).unwrap();
        assert_eq!(s.app.reads(&jules, F).await.ok(), Some(Some(false)));
        s.app.obeya_kept.age(ticket_acts::KEEP + 1);
        let from = tokio::time::Instant::now();
        let status = s.press(what, Never).await.status();
        assert_eq!(status, StatusCode::FORBIDDEN, "{what}");
        assert_eq!(from.elapsed().as_secs(), 0, "{what}");
        let tab = s.app.board.tabs.get(F).unwrap();
        assert_eq!(lock(&tab.presence).holder(now()), None, "{what}");
    }
}

/// A press whose body does not come is let go when its time is over, and its
/// connection with it.
#[tokio::test(start_paused = true)]
async fn a_press_whose_body_does_not_come_is_let_go() {
    let s = shop(false);
    for (what, _) in PRESSES {
        let from = tokio::time::Instant::now();
        let late = s.press(what, Never).await;
        // A message on a ticket may hold files, so it has longer.
        let seconds = if what == "ticket's say" { 30 } else { 10 };
        assert_eq!(from.elapsed().as_secs(), seconds, "{what}");
        assert_eq!(late.status(), StatusCode::BAD_REQUEST, "{what}");
        assert_eq!(late.headers()[header::CONNECTION], "close", "{what}");
    }
}
