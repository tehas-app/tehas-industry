//! Laws of a press whose body comes late, as the Interface's program sends it:
//! the sign-in and the right to read are asked again after it, with what was kept
//! of the right over; and of one whose body does not come.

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
    world: World,
    said: Arc<Said>,
    /// jules's handle.
    handle: String,
    /// What happens as the second question of the right to read ends.
    second: Arc<Mutex<Option<Then>>>,
}

type Then = Box<dyn FnOnce() + Send>;

/// Every press of a person whose body is read, by its name here, with one
/// that reads.
const PRESSES: [(&str, &str); 5] = [
    ("act", r#"{"kind":"hold","reason":"not yet"}"#),
    ("milestones", r#"{"action":"drop","milestone":1}"#),
    ("say", r#"{"text":"Hello."}"#),
    ("waits", r#"{"issue":398}"#),
    ("queue", r#"{"kind":"loose","issue":398,"at":0}"#),
];

impl Shop {
    async fn press<B>(&self, what: &str, body: B) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<axum::BoxError>,
    {
        let path = match what {
            "act" => "ticket/398/act",
            of_the_factory => of_the_factory,
        };
        let req = Request::post(format!("/v1/f/{F}/{path}"))
            .body(axum::body::Body::new(body))
            .unwrap();
        crate::inside::asked(&self.app, &self.handle, req).await
    }

    /// The person of `handle` while its sign-in lasts.
    fn person(&self, handle: &str) -> Option<auth::Person> {
        self.app.people.person(handle, Moment::now())
    }

    fn jules(&self) -> auth::Person {
        self.person(&self.handle).unwrap()
    }
}

/// Another sign-in of jules, with a token of its own: its handle.
fn again(app: &App) -> String {
    let handle = app.people.open(jules("gho_again"), Moment::now());
    handle.unwrap().expose().to_owned()
}

/// `body` pressed as `what` by a person who may read when the head comes:
/// the status, and what the press left: how often the workshop's app was used,
/// and whether the milestones' pass was woken. What
/// `ends` does so while the body comes, and what was kept of the right is over.
async fn pressed(what: &str, body: &'static str, ends: Ends) -> (StatusCode, u64, bool) {
    let s = shop(ends == Ends::Right);
    let (app, handle) = (Arc::clone(&s.app), s.handle.clone());
    let came = move || {
        app.obeya_kept.age(ticket_acts::KEEP + 1);
        if ends == Ends::SignIn {
            app.people.end(&handle);
        }
    };
    let late = Late(Some((came, Bytes::from(body))));
    let answer = s.press(what, late).await.status();
    let (app, world) = (&s.app, &s.world);
    let as_app: u64 = [Scope::Read, Scope::Full]
        .map(|scope| world.sent_by(&Actor::Ours(scope)))
        .iter()
        .sum();
    let wanted = app.milestones_wanted(F).unwrap();
    let woken = tokio::time::timeout(Duration::from_millis(20), wanted.notified()).await;
    (answer, as_app, woken.is_ok())
}

/// The shop, whose code host tells no more of the person after the first question
/// when the right is `lost`.
fn shop(lost: bool) -> Shop {
    shop_of(lost, settings::Tickets::Labels)
}

/// [`shop`], whose factory keeps its tickets as `tickets` says.
fn shop_of(lost: bool, tickets: settings::Tickets) -> Shop {
    let d = testing::TestDir::new("late-press");
    let said = Arc::new(Said::default());
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let app = App::new(
        store,
        broadcast::channel(16).0,
        vec![(F.to_owned(), Arc::clone(&said) as Arc<dyn Sink>)],
    );
    app.sign_in_with(Arc::new(Auth::new(auth::Sites {
        origin: "http://industry.tehas".to_owned(),
    })));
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
    let handle = app.people.open(jules, Moment::now()).unwrap();
    Shop {
        _dir: d,
        app,
        world,
        said,
        handle: handle.expose().to_owned(),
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
    assert_eq!(lost, (StatusCode::SERVICE_UNAVAILABLE, 1, false), "{body}");
    // The right is asked again, by the app, before who the person is.
    let out = pressed(what, body, Ends::SignIn).await;
    assert_eq!(out, (StatusCode::UNAUTHORIZED, 2, false), "{body}");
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
        r#"{"action":"patch","version":"0.10.0"}"#,
    ] {
        late("milestones", body, StatusCode::CONFLICT).await;
    }
}

/// A press in the chat whose person signs out, or may no longer read the
/// repository, while its body comes is not made.
#[tokio::test]
async fn a_press_in_the_chat_whose_body_comes_late_asks_again() {
    for (what, body) in PRESSES.into_iter().skip(2) {
        for (ends, want) in [
            (Ends::Nothing, None),
            (Ends::SignIn, Some(StatusCode::UNAUTHORIZED)),
            (Ends::Right, Some(StatusCode::SERVICE_UNAVAILABLE)),
        ] {
            let s = shop(ends == Ends::Right);
            let app = Arc::clone(&s.app);
            let handle = s.handle.clone();
            let tab = s.app.board.tabs.get(F).unwrap();
            let jules = s.jules();
            let window = Window::of("window-1", Some(&jules));
            lock(&tab.presence).join(window.as_str(), now());
            let taken = s.press("control", String::new()).await;
            assert_eq!(taken.status(), StatusCode::OK);
            assert_eq!(s.app.right_to(&jules, F).await.ok(), Some(Some(false)));
            let came = move || {
                app.obeya_kept.age(ticket_acts::KEEP + 1);
                if ends == Ends::SignIn {
                    app.people.end(&handle);
                }
            };
            let late = Late(Some((came, Bytes::from(body))));
            let status = s.press(what, late).await.status();
            let said = s.said.0.load(Ordering::Relaxed);
            let no = [StatusCode::UNAUTHORIZED, StatusCode::SERVICE_UNAVAILABLE];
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
        let presses = s.app.tickets.get().unwrap().turn(F, 398);
        let turn = Arc::clone(&presses.turn).lock_owned().await;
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
        assert_eq!(status == StatusCode::SERVICE_UNAVAILABLE, lost, "{status}");
    }
}

/// The question after the body is one of its own: a sign-in that opened while
/// the body came was there when it was asked, and its refusal ends that one
/// with the older ones.
#[tokio::test]
async fn a_refusal_after_the_body_counts_from_the_question_after_it() {
    for (what, body) in PRESSES {
        let s = shop(false);
        let older = again(&s.app);
        let own = s.jules();
        let (between, seen) = std::sync::mpsc::channel();
        let (app, world) = (Arc::clone(&s.app), s.world.clone());
        let came = move || {
            app.obeya_kept.age(ticket_acts::KEEP + 1);
            between.send(again(&app)).unwrap();
            world.sign_out(&tehas_ports::PersonKey::new(own.key().to_owned()));
        };
        let late = Late(Some((came, Bytes::from(body))));
        let status = s.press(what, late).await.status();
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{what}");
        for ended in [&s.handle, &older, &seen.recv().unwrap()] {
            assert!(s.person(ended).is_none(), "{what}");
        }
        let newer = again(&s.app);
        assert!(s.person(&newer).is_some(), "{what}");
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
        (
            "milestones",
            r#"{"action":"pull","epic":405,"into":"next"}"#,
        ),
    ] {
        let s = shop_of(false, settings::Tickets::Managed);
        let older = again(&s.app);
        let own = s.jules();
        let (between, seen) = std::sync::mpsc::channel();
        let (app, world) = (Arc::clone(&s.app), s.world.clone());
        *lock(&s.second) = Some(Box::new(move || {
            between.send(again(&app)).unwrap();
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
        for ended in [&s.handle, &older, &between] {
            assert!(s.person(ended).is_none(), "{body}");
        }
        let newer = again(&s.app);
        assert!(s.person(&newer).is_some(), "{body}");
    }
}

/// So does a withdrawal: the person's own write is asked for later than the
/// door that took them.
#[tokio::test]
async fn a_withdrawal_that_is_refused_counts_from_its_own_question() {
    let s = shop_of(false, settings::Tickets::Managed);
    let access = workshop_sync::obeya::ObeyaAccess::new("http://obeya.tehas".into(), "k".into());
    let access = access.with_factories([F.to_owned()]);
    let own = s.jules();
    assert_eq!(s.app.right_to(&own, F).await.ok(), Some(Some(false)));
    let between = again(&s.app);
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
    for ended in [&s.handle, &between] {
        assert!(s.person(ended).is_none());
    }
}

/// Whether a person may triage, and whether they may write before a move
/// between releases, is asked with their token too: its refusal ends the
/// account's sign-ins.
#[tokio::test]
async fn a_refusal_of_a_right_ends_the_account_s_sign_ins() {
    for of_triage in [true, false] {
        let what = format!("triage: {of_triage}");
        let s = shop(false);
        let access =
            workshop_sync::obeya::ObeyaAccess::new("http://obeya.tehas".into(), "test-key".into());
        s.app.obeya_with(access.with_factories([F.to_owned()]));
        let (own, beside) = (s.jules(), again(&s.app));
        let sites = s.app.milestone_sites(F).unwrap();
        if of_triage {
            assert_eq!(s.app.obeya_triage(&own, F).await, Some(false), "{what}");
            s.app.obeya_kept.age(ticket_acts::KEEP + 1);
        }
        s.world
            .sign_out(&tehas_ports::PersonKey::new(own.key().to_owned()));
        if of_triage {
            assert_eq!(s.app.obeya_triage(&own, F).await, None, "{what}");
        } else {
            let refused = s.app.may_pull(F, sites, &own).await.unwrap_err();
            assert_eq!(refused.status(), StatusCode::UNAUTHORIZED, "{what}");
        }
        for ended in [&s.handle, &beside] {
            assert!(s.person(ended).is_none(), "{what}");
        }
    }
}

/// An operator who is not known to read the repository presses nothing in the
/// chat, and is told so before any of the body.
#[tokio::test(start_paused = true)]
async fn an_operator_who_is_not_known_to_read_presses_nothing_in_the_chat() {
    for what in ["say", "waits", "queue", "control"] {
        let s = shop(true);
        let jules = s.jules();
        assert_eq!(s.app.right_to(&jules, F).await.ok(), Some(Some(false)));
        s.app.obeya_kept.age(ticket_acts::KEEP + 1);
        let from = tokio::time::Instant::now();
        let status = s.press(what, Never).await.status();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{what}");
        assert_eq!(from.elapsed().as_secs(), 1, "{what}");
        let tab = s.app.board.tabs.get(F).unwrap();
        assert_eq!(lock(&tab.presence).holder(now()), None, "{what}");
    }
}

/// A press whose body does not end is let go when its time is over, though some
/// of it still comes.
#[tokio::test(start_paused = true)]
async fn a_press_whose_body_does_not_end_is_let_go() {
    let s = shop(false);
    for (what, _) in PRESSES {
        for every in [1, 4, 3600] {
            let from = tokio::time::Instant::now();
            let body = reader::tests::endless(Duration::from_secs(every));
            let late = s.press(what, body).await;
            // A press on a ticket may hold a text for its logbook, so it has longer.
            let seconds = if what == "act" { 30 } else { 10 };
            assert_eq!(from.elapsed().as_secs(), seconds, "{what}, each {every} s");
            assert_eq!(late.status(), StatusCode::REQUEST_TIMEOUT, "{what}");
        }
    }
}
