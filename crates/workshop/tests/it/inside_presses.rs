//! What a person presses on a page of the Interface's program, 18 and 20 to
//! 24 on its socket (`src/inside/presses.rs`): each press does what its own
//! path says and nothing else, is answered as at the people's address, and
//! one that is refused did nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use factory_api::factory::{AnswerAsk, AnswerOutcome, QuestionOutcome};
use http_body_util::{BodyExt, Full};
use interface_inside::{Call, Inside, PersonHandle, PressError};
use serde_json::{Value, json};
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Gate, Op, TicketsOp, World};
use tehas_ports::{AccountKind, Lost, Outcome, PersonKey, PortName, Refusal, Site, Standing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};
use workshop::Moment;
use workshop::web::BODY_MAX;
use workshop_auth::presence::Window;
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::{Input, Keep, Kind};
use workshop_sync::ticket_chat::{self, Fut, Setup};
use workshop_sync::{AnswerFault, Answering, Floor, GatePlace as Place, Known, Whose};

use crate::inside::{Workshop, own_uid};
use crate::inside_public::{line_on, send, send_on};
use crate::ports_fake::PersonSite;
use crate::ports_forward::{Hooks, PassSite};
use crate::route_snapshots::raw;
use crate::route_snapshots::{hand_off, take_hand_off};
use crate::support::{FACTORY, LANDING, REPO, item, post_late};
use crate::web::{managed, milestones_world, report};

mod alike;
mod cut_by_the_proxy;
mod whose;

#[path = "inside_presses_by_the_program.rs"]
mod by_the_program;

const CHAT: &str = "chat.example.org";
/// Writes to the repository, and is an operator of the factory.
pub(crate) const PERSON: &str = "person-1";
/// The same, as the store keeps what a press of theirs leaves.
const FIRST: Whose<'_> = Whose {
    login: PERSON,
    account: "id-person-1",
};
/// Reads the repository and is no operator.
pub(crate) const READER: &str = "person-2";
/// Another who may press everything.
const SECOND: &str = "person-3";
/// The window that has control when a test starts, and another.
const WINDOW: &str = "w0123456789abcdef01234567";
pub(crate) const OTHER: &str = "wother";
/// Longer than any of these waits takes when all is well, on a busy machine too.
const SOON: Duration = Duration::from_secs(60);
const NOTE: &str = "A note for the logbook.";
const WORD: &str = "Take 9 first.";

pub(crate) struct Rig {
    pub(crate) w: Workshop,
    world: World,
    /// The sign-in of each person: its handle, and its cookie on the web.
    people: BTreeMap<&'static str, (String, String)>,
    /// Who is signed in on the web.
    auth: Arc<Auth>,
    /// What the code host knows [`PERSON`]'s sign-in by handle by.
    key: String,
}

/// One press: its number, its path on the socket below the factory's, its
/// host and path on the web, its body and its window.
#[derive(Clone, Debug)]
pub(crate) struct Press {
    pub(crate) n: u8,
    pub(crate) path: &'static str,
    web: (&'static str, String),
    pub(crate) body: Value,
    pub(crate) window: Option<&'static str>,
}

/// One good press of each call.
pub(crate) fn presses() -> [Press; 6] {
    let press = |n, path, body, window| Press {
        n,
        path,
        web: match n {
            18 => (LANDING, format!("/factory/{FACTORY}/{path}")),
            20 => (LANDING, format!("/api/{FACTORY}/{path}")),
            _ => (CHAT, format!("/api/{FACTORY}/{path}")),
        },
        body,
        window,
    };
    let pull = json!({"action": "pull", "epic": 40, "into": "next"});
    let note = json!({"kind": "log", "text": NOTE, "key": "log-1"});
    let pin = json!({"kind": "pin", "pin": {"issue": 10}, "at": 0});
    [
        press(18, "milestones", pull, None),
        press(20, "ticket/9/act", note, None),
        press(21, "say", json!({"text": WORD, "key": "k-1"}), Some(WINDOW)),
        press(22, "waits", json!({"issue": 1260}), Some(WINDOW)),
        press(23, "queue", pin, Some(WINDOW)),
        press(24, "control", Value::Null, Some(OTHER)),
    ]
}

fn press(n: u8) -> Press {
    presses().into_iter().find(|p| p.n == n).unwrap()
}

impl Press {
    pub(crate) fn text(&self) -> String {
        match &self.body {
            Value::Null => String::new(),
            body => body.to_string(),
        }
    }

    fn with(mut self, body: Value) -> Press {
        self.body = body;
        self
    }
}

pub(crate) async fn rig() -> Rig {
    rig_on(false, |site| Arc::new(site)).await
}

/// A workshop with something for each press to change, whose sites `on` makes
/// of the world's, and whose factory `releases` or not.
pub(crate) async fn rig_on(releases: bool, on: impl FnOnce(FakeSite) -> Arc<dyn Site>) -> Rig {
    rig_of(PERSON, releases, on).await
}

/// The same with `who` in [`PERSON`]'s place.
async fn rig_of(
    who: &'static str,
    releases: bool,
    on: impl FnOnce(FakeSite) -> Arc<dyn Site>,
) -> Rig {
    rig_with(who, releases, &[FACTORY], on).await
}

/// The same with these factories. What `on` makes is the site of [`FACTORY`];
/// any other has the world's own.
async fn rig_with(
    who: &'static str,
    releases: bool,
    factories: &[&str],
    on: impl FnOnce(FakeSite) -> Arc<dyn Site>,
) -> Rig {
    rig_at("http", who, releases, factories, on).await
}

/// The same, where the people's sites are reached by `scheme`.
async fn rig_at(
    scheme: &str,
    who: &'static str,
    releases: bool,
    factories: &[&str],
    on: impl FnOnce(FakeSite) -> Arc<dyn Site>,
) -> Rig {
    let origin = format!("{scheme}://{LANDING}");
    let session = workshop_auth::cookie_names(&origin).0;
    let w = Workshop::bare_of(own_uid(), factories).await;
    for f in factories {
        let mut view = queue::View::default();
        for issue in [9, 10] {
            view.loose
                .insert(issue, item(issue, queue::State::CanStart));
        }
        w.app.synced(f, view, vec![9, 10]).await.unwrap();
    }
    w.app.set_known(Known {
        factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        repos: factories
            .iter()
            .map(|f| ((*f).to_owned(), REPO.to_owned()))
            .collect(),
        endpoints: Vec::new(),
    });
    let auth = Auth::new(Sites { origin });
    let auth = auth.with_factories([FACTORY.to_owned()]);
    let auth = Arc::new(auth.with_host_sites(true));
    w.app.sign_in_with(Arc::clone(&auth));
    let person = |login: &str| {
        // The number the World gives the account.
        account(login, &format!("id-{login}"))
    };
    let first = person(who);
    let key = first.key().to_owned();
    let mut site = None;
    let (world, sites) = milestones_world(&first, |world| {
        let made = on(FakeSite::new(world));
        site = Some(Arc::clone(&made));
        made
    });
    let world = world.private();
    let world = world.with_account(READER, AccountKind::Person, Standing::Read);
    let world = world.ticket(9, |t| t.title("Issue 9").author(who));
    let mut people = BTreeMap::new();
    for p in [first, person(READER)] {
        let login = [who, READER];
        let login = login.into_iter().find(|l| *l == p.login).unwrap();
        let web = person(login);
        for key in [p.key(), web.key()] {
            world.clone().person(key, login);
        }
        let handle = w.app.people().open(p, Moment::now()).unwrap();
        let id = auth.session_for(web, net::now()).unwrap();
        let cookie = format!("{session}={id}");
        people.insert(login, (handle.expose().to_owned(), cookie));
    }
    w.app.keep_milestones(
        vec![managed(releases)],
        BTreeMap::from([(FACTORY.to_owned(), sites)]),
    );
    let setup = |f: &&str| Setup {
        factory: (*f).into(),
        repo: REPO.into(),
        tickets: settings::Tickets::Managed,
        markers: [who.to_owned(), SECOND.to_owned()].into(),
        machine: Default::default(),
    };
    let own: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let mut sites: BTreeMap<_, _> = factories
        .iter()
        .map(|f| ((*f).to_owned(), Arc::clone(&own)))
        .collect();
    sites.insert(FACTORY.to_owned(), site.unwrap());
    w.app
        .keep_tickets(factories.iter().map(setup).collect(), sites);
    let mut held = w.store.waits(FACTORY).unwrap();
    held.record(workshop_sessions::waits_of(report(), net::now()));
    w.store.set_waits(FACTORY, &held).unwrap();
    // By no press: one would ask of the person before the test does.
    let tab = &w.app.board().tabs[FACTORY];
    let held = Window::of(WINDOW, Some(&person(who)));
    tab.presence.lock().unwrap().take(held.as_str(), net::now());
    Rig {
        w,
        world,
        people,
        auth,
        key,
    }
}

type Answer = (u16, Value);

async fn answer(got: hyper::Response<hyper::body::Incoming>) -> Answer {
    let status = got.status().as_u16();
    let body = got.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or_default())
}

/// The end of a problem's type.
fn kind(v: &Value) -> &str {
    let kind = v["type"].as_str().unwrap_or_default();
    kind.rsplit(':').next().unwrap()
}

impl Rig {
    pub(crate) fn handle(&self, login: &str) -> &str {
        &self.people[login].0
    }

    /// `body` for `path` below the factory's, with these headers alone.
    async fn sent(&self, path: &str, headers: &[(&str, &str)], body: String) -> Answer {
        self.sent_to(FACTORY, path, headers, body).await
    }

    async fn sent_to(
        &self,
        factory: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> Answer {
        let stream = UnixStream::connect(&self.w.socket).await.unwrap();
        let path = format!("/v1/f/{factory}/{path}");
        let body = Full::new(Bytes::from(body));
        let call = send(stream, ("POST", "ui.sock", &path), headers, body);
        answer(tokio::time::timeout(SOON, call).await.unwrap()).await
    }

    /// `p` as [`Rig::pressed`] sends it for [`PERSON`], waited for however far
    /// a test moves the clock.
    async fn press_of(&self, p: &Press) -> Answer {
        let mut headers = vec![("x-industry-person", self.handle(PERSON))];
        headers.extend(p.window.map(|w| ("x-industry-viewer", w)));
        let stream = UnixStream::connect(&self.w.socket).await.unwrap();
        let path = format!("/v1/f/{FACTORY}/{}", p.path);
        let body = Full::new(Bytes::from(p.text()));
        answer(send(stream, ("POST", "ui.sock", &path), &headers, body).await).await
    }

    /// `p` as the program sends it for `login`.
    async fn pressed(&self, login: &str, p: &Press) -> Answer {
        let mut headers = vec![("x-industry-person", self.handle(login))];
        headers.extend(p.window.map(|w| ("x-industry-viewer", w)));
        self.sent(p.path, &headers, p.text()).await
    }

    /// `p` as a page at the people's address sends it for `login`.
    async fn on_the_web(&self, login: &str, p: &Press) -> Answer {
        let origin = format!("http://{}", p.web.0);
        let mut headers = vec![("cookie", &*self.people[login].1), ("origin", &origin)];
        headers.extend(p.window.map(|w| ("x-viewer", w)));
        let stream = TcpStream::connect(self.w.addr).await.unwrap();
        let body = Full::new(Bytes::from(p.text()));
        answer(send(stream, ("POST", p.web.0, &p.web.1), &headers, body).await).await
    }

    fn lines(&self) -> Vec<(Kind, String, Option<String>)> {
        let lines = self.w.store.since(FACTORY, 0, 100).unwrap();
        let lines = lines.into_iter().map(|(_, l)| (l.kind, l.text, l.from));
        lines.collect()
    }

    fn targets(&self) -> usize {
        let wrote = self.world.wrote().into_iter();
        let target =
            |w: &tehas_ports::fake::Wrote| matches!(w.what, tehas_ports::Write::SetTarget { .. });
        wrote.filter(target).count()
    }

    /// What each press alone changes, by the press's number.
    fn effects(&self) -> BTreeMap<u8, String> {
        let wrote: Vec<_> = self.world.wrote();
        let of = |what: &str| {
            let wrote = wrote.iter().map(|w| format!("{w:?}"));
            let these: Vec<_> = wrote.filter(|w| w.contains(what)).collect();
            these.join("\n")
        };
        let lines = self.lines();
        let said: Vec<_> = lines.iter().filter(|l| l.0 == Kind::Admin).collect();
        let heard = self.w.agent.got().into_iter();
        let heard: Vec<_> = heard.filter(|i| matches!(i, Input::Admin(_))).collect();
        let waits = self.w.store.waits(FACTORY).unwrap();
        let waits: Vec<_> = waits
            .kept(net::now())
            .into_iter()
            .map(|r| r.issue)
            .collect();
        let taken = lines.iter().filter(|l| l.1.ends_with("took control"));
        BTreeMap::from([
            (18, of("SetTarget")),
            (20, of(NOTE)),
            (21, format!("{said:?} {heard:?}")),
            (22, format!("{waits:?}")),
            (23, format!("{:?}", self.w.store.order(FACTORY).unwrap())),
            (24, taken.count().to_string()),
        ])
    }

    /// Everything a press can leave behind.
    fn all(&self) -> String {
        let (wrote, lines) = (self.world.wrote(), self.lines());
        let heard = self.w.agent.got();
        format!("{:#?} {wrote:#?} {lines:#?} {heard:#?}", self.effects())
    }
}

/// `v` without what tells the time, in the parts of a page too, which have it
/// in seconds.
fn still(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.retain(|k, _| !["age", "at", "generatedAt", "read_at"].contains(&&**k));
            o.values_mut().for_each(still);
        }
        Value::Array(a) => a.iter_mut().for_each(still),
        Value::String(s) => {
            let digit = |c: char| c.is_ascii_digit();
            let words = s.split_inclusive(|c| !digit(c));
            let moment = |w: &str| w.chars().filter(|c| digit(*c)).count() == 10;
            *s = words.filter(|w| !moment(w)).collect();
        }
        _ => {}
    }
}

/// A managed user of an enterprise, on the factory's list, presses and holds a
/// ticket, on a page of the program and at the people's address, and is named
/// by their whole login.
#[tokio::test]
async fn a_managed_user_presses_and_holds_by_both_ways() {
    const MANAGED: &str = "person-1_acme";
    let hold = || press(20).with(json!({"kind": "hold", "reason": "not yet"}));
    for web in [false, true] {
        let r = rig_of(MANAGED, false, |site| Arc::new(site)).await;
        let nine = tehas_ports::TicketKey::Number(9.try_into().unwrap());
        r.world.label(&nine, "tehas:ready");
        for p in presses().into_iter().chain([hold()]) {
            let (status, v) = match web {
                true => r.on_the_web(MANAGED, &p).await,
                false => r.pressed(MANAGED, &p).await,
            };
            assert_eq!(status, 200, "{web} {}: {v}", p.n);
        }
        let wrote = format!("{:?}", r.world.wrote());
        assert!(wrote.contains("Held by person-1_acme: not yet"), "{wrote}");
        let said = (Kind::Admin, WORD.to_owned(), Some(MANAGED.to_owned()));
        assert!(r.lines().contains(&said), "{:?}", r.lines());
    }
}

/// Each press changes what is its own, and nothing that is another's: a path
/// that led to another press would show.
#[tokio::test]
async fn each_press_does_its_own_work_alone() {
    for p in presses() {
        let r = rig().await;
        let before = r.effects();
        let (status, v) = r.pressed(PERSON, &p).await;
        assert_eq!(status, 200, "{}: {v}", p.n);
        let after = r.effects();
        let changed: Vec<u8> = after
            .iter()
            .filter(|(n, now)| before[n] != **now)
            .map(|(n, _)| *n)
            .collect();
        assert_eq!(changed, [p.n]);
        // What the program's page reads of each.
        let page = match p.n {
            18 => v["ok"] == true && v["said"].is_string(),
            20 => v["parts"].is_object() || v["parts"].is_array(),
            21 | 22 => v == json!({"ok": true}),
            23 => v.is_object(),
            _ => v["holder"].is_string(),
        };
        assert!(page, "{}: {v}", p.n);
        let lines = r.lines();
        match p.n {
            // The chat names the person, whom the call did not.
            21 => {
                let said = (Kind::Admin, WORD.to_owned(), Some(PERSON.to_owned()));
                assert!(lines.contains(&said), "{lines:?}");
                assert!(r.w.agent.got().contains(&Input::Admin(WORD.into())));
            }
            22 => {
                let rows = after[&22].clone();
                assert!(!rows.contains("1260") && rows.contains("1207"), "{rows}");
            }
            23 => assert_eq!(
                r.w.store.order(FACTORY).unwrap().priority,
                [queue::Pin::Issue(10)]
            ),
            _ => {}
        }
        // Who writes at the code host is the person.
        let by_person = r.world.wrote();
        if [18, 20].contains(&p.n) {
            assert!(!by_person.is_empty());
        }
    }
}

/// A pull over the socket is of a person on the factory's list who may write
/// to the repository, as one on the web is. For another nothing is written and
/// the handle lives on.
#[tokio::test]
async fn a_pull_over_the_socket_is_of_a_person_on_the_list_who_may_write() {
    for (login, standing, want) in [
        (PERSON, Standing::Read, 409),
        (PERSON, Standing::Triage, 409),
        (READER, Standing::Write, 403),
        (PERSON, Standing::Write, 200),
    ] {
        let r = rig().await;
        let world = r.world.clone();
        let _ = world.with_account(login, AccountKind::Person, standing);
        let (status, body) = r.pressed(login, &press(18)).await;
        let what = format!("{login} {standing:?}: {body}");
        assert_eq!(status, want, "{what}");
        assert_eq!(r.targets() > 0, want == 200, "{what}");
        if want == 409 {
            assert!(
                what.contains(workshop_sync::milestones::MAY_NOT_PULL),
                "{what}"
            );
        }
        let people = r.w.app.people();
        assert!(
            people.person(r.handle(login), Moment::now()).is_some(),
            "{what}"
        );
    }
}

/// What a person pressed on a ticket is kept with the number of their
/// account, by whichever way it came.
#[tokio::test]
async fn a_press_is_kept_with_the_account_of_either_way() {
    for by_program in [true, false] {
        let r = rig().await;
        let (status, body) = match by_program {
            true => r.pressed(PERSON, &press(20)).await,
            false => r.on_the_web(PERSON, &press(20)).await,
        };
        assert_eq!(status, 200, "{by_program}: {body}");
        let kept = r.w.store.presses(FACTORY, 9).unwrap();
        let of: Vec<_> = kept
            .iter()
            .map(|p| (&*p.login, p.account.as_deref()))
            .collect();
        assert_eq!(of, [(PERSON, Some(FIRST.account))], "{by_program}");
    }
}

/// The same press by both ways is answered the same and leaves the same
/// behind, done or refused.
#[tokio::test]
async fn a_press_is_the_same_by_both_ways() {
    let mut cases: Vec<(&str, Press)> = presses().map(|p| (PERSON, p)).into();
    let odd = [
        (18, json!({"action": "merge"})),
        (18, json!({"action": "pull", "epic": 9, "into": "next"})),
        (18, json!({"action": "drop", "milestone": 99})),
        (20, json!({"kind": "hold", "reason": "Wait for the copy."})),
        (20, json!({"kind": "log", "text": ""})),
        (20, json!({"kind": "dance"})),
        (20, json!("log")),
        (21, json!({"text": " "})),
        (21, json!({"text": WORD, "key": 7})),
        (21, json!({"text": WORD, "key": "k".repeat(201)})),
        (22, json!({"issue": 0})),
        (22, json!({"issue": 4})),
        (22, json!({"issue": 1260, "question": "Something else?"})),
        (23, json!({"kind": "pin"})),
        (23, json!({"kind": "loose", "issue": 77, "at": 0})),
    ];
    cases.extend(odd.map(|(n, body)| (PERSON, press(n).with(body))));
    cases.extend(presses().map(|p| (READER, p)));
    // Somebody else's window, while the first has control.
    cases.extend([21, 22, 23].map(|n| {
        let mut p = press(n);
        p.window = Some(OTHER);
        (PERSON, p)
    }));
    for (login, p) in cases {
        let (socket, web) = (rig().await, rig().await);
        let mut got = socket.pressed(login, &p).await;
        let mut wanted = web.on_the_web(login, &p).await;
        still(&mut got.1);
        still(&mut wanted.1);
        // A failure that wrote nothing is a 503 to the program, with the same
        // sentence.
        if wanted.0 == 502 {
            assert_eq!(got.0, 503, "{login} {p:?}");
            assert_eq!(got.1["title"], wanted.1["title"], "{login} {p:?}");
        } else {
            assert_eq!(got, wanted, "{login} {p:?}");
        }
        let (left, wanted) = (socket.effects(), web.effects());
        assert_eq!(left, wanted, "{login} {p:?}");
        assert_eq!(socket.lines(), web.lines(), "{login} {p:?}");
        let heard = [&socket, &web].map(|r| r.w.agent.got());
        assert_eq!(heard[0], heard[1], "{login} {p:?}");
        assert_eq!(socket.targets(), web.targets(), "{login} {p:?}");
    }
}

/// A call for nobody, for somebody unknown, for two, or for one whose sign-in
/// ended presses nothing. All but the first end the program's session.
#[tokio::test]
async fn a_press_is_for_one_person_who_is_signed_in() {
    let r = rig().await;
    let ended = r.handle(READER).to_owned();
    r.w.app.people().end(&ended);
    let before = r.all();
    let one = r.handle(PERSON);
    for p in presses() {
        for (handles, says) in [
            (vec![], "unauthorized"),
            (vec!["made-up"], "signed-out"),
            (vec![""], "signed-out"),
            (vec![one, one], "signed-out"),
            (vec![&*ended], "signed-out"),
        ] {
            let mut headers: Vec<_> = handles.iter().map(|h| ("x-industry-person", *h)).collect();
            headers.extend(p.window.map(|w| ("x-industry-viewer", w)));
            let (status, v) = r.sent(p.path, &headers, p.text()).await;
            assert_eq!(status, 401, "{}: {v}", p.n);
            assert_eq!(kind(&v) == "signed-out", says == "signed-out", "{v}");
        }
        // The web's own names of a person and a window are nobody's here.
        let web = [
            ("cookie", &*r.people[PERSON].1),
            ("x-viewer", WINDOW),
            ("x-industry-login", PERSON),
        ];
        assert_eq!(r.sent(p.path, &web, p.text()).await.0, 401, "{}", p.n);
    }
    assert_eq!(r.all(), before);
}

/// A press of the chat names one window. One that names none is never
/// millwright's.
#[tokio::test]
async fn a_press_of_the_chat_names_its_window() {
    let r = rig().await;
    let before = r.all();
    let long = "w".repeat(65);
    for p in presses().into_iter().filter(|p| p.window.is_some()) {
        for windows in [
            vec![],
            vec![""],
            vec!["a window"],
            vec![&*long],
            vec![OTHER, OTHER],
        ] {
            let mut headers = vec![("x-industry-person", r.handle(PERSON))];
            headers.extend(windows.iter().map(|w| ("x-industry-viewer", *w)));
            let (status, v) = r.sent(p.path, &headers, p.text()).await;
            assert_eq!(status, 400, "{} {windows:?}: {v}", p.n);
        }
    }
    assert_eq!(r.all(), before);
}

/// Who is no operator does not press in the chat, and who may not read the
/// repository is shown nothing of it, as an answer either.
#[tokio::test]
async fn a_press_is_for_who_may_make_it() {
    let mut persons = None;
    let r = rig_on(false, |site| {
        let site = PersonSite::new(Arc::new(site));
        persons.insert(site).site()
    })
    .await;
    let before = r.all();
    for n in [21, 22, 23, 24] {
        let (status, v) = r.pressed(READER, &press(n)).await;
        assert_eq!(status, 403, "{n}: {v}");
        assert_eq!(v["title"], workshop::web::NOT_AN_OPERATOR, "{n}");
    }
    // An operator whom the repository is hidden from.
    let persons = persons.unwrap();
    persons.hide(true);
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    for p in [press(20), hold, press(23)] {
        let (status, v) = r.pressed(PERSON, &p).await;
        assert_eq!((status, kind(&v)), (403, "not-a-reader"), "{}: {v}", p.n);
    }
    persons.hide(false);
    let one = [
        ("x-industry-person", r.handle(PERSON)),
        ("x-industry-viewer", WINDOW),
    ];
    for path in ["../other/say", "ticket/9/say"] {
        let (status, _) = r.sent(path, &one, press(20).text()).await;
        assert_eq!(status, 404, "{path}");
    }
    for p in presses() {
        let stream = UnixStream::connect(&r.w.socket).await.unwrap();
        let path = format!("/v1/f/other/{}", p.path);
        let body = Full::new(Bytes::from(p.text()));
        let (status, v) = answer(send(stream, ("POST", "ui.sock", &path), &one, body).await).await;
        assert_eq!((status, kind(&v)), (404, "not-found"), "{}", p.n);
    }
    assert_eq!(r.all(), before);
}

/// The presses whose answer tells of the repository, good ones and such as
/// are refused with words of the ticket or the milestones.
fn telling() -> [Press; 7] {
    let act = |n: u64, body| {
        let mut p = press(20).with(body);
        p.path = match n {
            9 => "ticket/9/act",
            _ => "ticket/999/act",
        };
        p.web.1 = format!("/api/{FACTORY}/{}", p.path);
        p
    };
    [
        act(9, json!({"kind": "hold", "reason": "Wait."})),
        act(9, json!({"kind": "retry"})),
        act(9, json!({"kind": "close", "reason": "duplicate", "of": 10})),
        act(9, json!({"kind": "reply", "text": "Yes.", "question": 3})),
        act(999, json!({"kind": "hold", "reason": "Wait."})),
        press(18),
        press(18).with(json!({"action": "pull", "epic": 9, "into": "next"})),
    ]
}

/// [`rig_on`] with the site that says who may read the repository.
pub(crate) async fn rig_of_readers() -> (Rig, PersonSite) {
    let mut persons = None;
    let r = rig_on(false, |site| {
        let site = PersonSite::new(Arc::new(site));
        persons.insert(site).site()
    })
    .await;
    (r, persons.unwrap())
}

/// Every call of the code host but the question who the person is and what
/// they may do.
fn read_of(persons: &PersonSite) -> u32 {
    let rows = persons.site().meter();
    let rows = rows.iter().filter(|r| {
        r.caller != port_site::callers::WORKSHOP_PERSON && r.port != PortName::Identity
    });
    rows.map(|r| r.calls).sum()
}

/// What a workshop knows that knows the repository of no factory.
fn no_repository() -> Known {
    Known {
        factories: BTreeSet::from([FACTORY.to_owned()]),
        repos: BTreeMap::new(),
        endpoints: Vec::new(),
    }
}

impl Rig {
    /// `p` by the way `web` says.
    async fn by(&self, web: bool, p: &Press) -> Answer {
        match web {
            true => self.on_the_web(PERSON, p).await,
            false => self.pressed(PERSON, p).await,
        }
    }

    /// The host of each site and [`PERSON`]'s cookie there.
    async fn sites(&self) -> BTreeMap<&'static str, (String, String)> {
        let host_site = format!("{FACTORY}{}.example.org", settings::HOST_LABEL);
        let (addr, cookie) = (self.w.addr, &self.people[PERSON].1);
        let (nonce, code) = hand_off(addr, cookie, &host_site, "/ticket/9").await;
        let host_cookie = take_hand_off(addr, &host_site, &nonce, &code).await;
        BTreeMap::from([
            ("landing", (LANDING.to_owned(), cookie.clone())),
            ("chat", (CHAT.to_owned(), cookie.clone())),
            ("host", (host_site, host_cookie)),
        ])
    }

    /// Whether a press has asked for a new read of the milestones since this
    /// was asked last.
    async fn woken(&self) -> bool {
        let wanted = self.w.app.milestones_wanted(FACTORY).unwrap();
        let soon = Duration::from_millis(50);
        tokio::time::timeout(soon, wanted.notified()).await.is_ok()
    }
}

/// Who may not read the repository is told that, whatever is there, and
/// nothing is read, kept or woken for them.
#[tokio::test]
async fn a_press_asks_who_may_read_before_anything_else() {
    for web in [true, false] {
        let (r, persons) = rig_of_readers().await;
        persons.hide(true);
        let (before, read) = (r.all(), read_of(&persons));
        for p in telling() {
            let (status, v) = r.by(web, &p).await;
            let wanted = (403, "not-a-reader");
            assert_eq!((status, kind(&v)), wanted, "{web} {p:?}: {v}");
        }
        assert_eq!(read_of(&persons), read, "{web}");
        assert!(!r.woken().await, "{web}");
        assert_eq!(r.all(), before, "{web}");
    }
}

/// The status of a press in doubt, by the way `web` says.
fn in_doubt(web: bool) -> u16 {
    if web { 502 } else { 503 }
}

/// The repository being public, whom the code host refuses reads what anybody
/// reads and presses nothing: no word in the chat, no hold, no note and no other. Each
/// press is told that the right could not be checked. The refusal is the one reason: once the code host answers of the same person, each good
/// press and the hold are done, by either way.
#[tokio::test]
async fn whom_the_code_host_refuses_presses_nothing_on_a_public_repository() {
    let (r, persons) = rig_of_readers().await;
    let public: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
    let sites = BTreeMap::from([(FACTORY.to_owned(), public)]);
    r.w.app.read_public_words(&sites).await;
    let nine = tehas_ports::TicketKey::Number(9.try_into().unwrap());
    r.world.label(&nine, "tehas:ready");
    let hold = || press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    persons.facts_fail(Some(Outcome::Forbidden));
    let (before, read) = (r.all(), read_of(&persons));
    for web in [true, false] {
        for p in presses().into_iter().chain(telling()) {
            let (status, v) = r.by(web, &p).await;
            assert_eq!(status, in_doubt(web), "{web} {p:?}: {v}");
        }
        let path = format!("/v1/people/reads/{FACTORY}");
        let (status, _, body) = r.w.call_as(r.handle(PERSON), "GET", &path).await;
        let word: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!((status, word), (200, json!({"reads": "yes"})));
    }
    assert_eq!(read_of(&persons), read);
    assert!(!r.woken().await);
    assert_eq!(r.all(), before);

    for web in [true, false] {
        let (r, persons) = rig_of_readers().await;
        r.world.label(&nine, "tehas:ready");
        persons.facts_fail(Some(Outcome::Forbidden));
        assert_eq!(r.by(web, &hold()).await.0, in_doubt(web), "{web}");
        persons.facts_fail(None);
        for p in presses().into_iter().chain([hold()]) {
            let before = r.all();
            let (status, v) = r.by(web, &p).await;
            assert_eq!(status, 200, "{web} {p:?}: {v}");
            assert_ne!(r.all(), before, "{web} {p:?} did nothing");
        }
    }
}

/// What the socket answers that is no read and no press on a factory: how
/// somebody signs in and out, a frame's code, what goes to the people's
/// address as it came, and a framed view's call, which goes to its annex and
/// names its factory in a header: inside_relay.rs holds who may make it.
const NO_PRESS: [&str; 7] = [
    "/v1/people",
    "/v1/people/link",
    "/v1/people/exchange",
    "/v1/people/frame",
    "/v1/public/{*rest}",
    "/v1/relay/",
    "/v1/relay/{*rest}",
];

/// Every way to a press, of both lists as they are in the program, is closed
/// to who may not read the repository. A press added to either is walked here
/// with the rest, and one that is not on the people's list is not taken at all.
#[tokio::test]
async fn every_press_is_for_who_may_read_the_repository() {
    let (r, persons) = rig_of_readers().await;
    persons.hide(true);
    let before = r.all();
    let filled = |shape: &str| {
        let path = shape.replace("{f}", FACTORY).replace("{n}", "9");
        assert!(!path.contains('{'), "this test fills no such path: {shape}");
        path
    };
    let sites = r.sites().await;
    let read = read_of(&persons);
    let mut walked = 0;
    for (site, shape) in workshop::web::App::presses() {
        let (host, cookie) = &sites[site];
        let (path, origin) = (filled(shape), format!("http://{host}"));
        let headers = [
            ("cookie", &**cookie),
            ("origin", &origin),
            ("x-viewer", WINDOW),
        ];
        let stream = TcpStream::connect(r.w.addr).await.unwrap();
        let body = Full::new(Bytes::from_static(b"{}"));
        let got = answer(send(stream, ("POST", host, &path), &headers, body).await).await;
        assert_eq!(
            (got.0, kind(&got.1)),
            (403, "not-a-reader"),
            "{site} {shape}"
        );
        walked += 1;
    }
    let one = [
        ("x-industry-person", r.handle(PERSON)),
        ("x-industry-viewer", WINDOW),
    ];
    let lines = crate::inside_calls::routes().into_iter();
    for (method, shape) in lines {
        let exempt = NO_PRESS.contains(&&*shape);
        if method == "GET" || exempt {
            continue;
        }
        let path = filled(&shape);
        let stream = UnixStream::connect(&r.w.socket).await.unwrap();
        let body = Full::new(Bytes::from_static(b"{}"));
        let got = answer(send(stream, (&*method, "ui.sock", &path), &one, body).await).await;
        assert_eq!(
            (got.0, kind(&got.1)),
            (403, "not-a-reader"),
            "{method} {shape}"
        );
        walked += 1;
    }
    assert!(walked >= 14, "only {walked} were walked");
    assert_eq!(read_of(&persons), read);
    assert!(!r.woken().await);
    assert_eq!(r.all(), before);
}

/// What ends before a press is here whole.
#[derive(Clone, Copy, Debug)]
enum Gone {
    /// The right to read the repository.
    Right,
    /// The sign-in.
    SignIn,
    /// Neither: the press is done.
    Nothing,
}

/// The body of a press of each kind that would be done, by its path.
fn good(shape: &str) -> String {
    let hold = json!({"kind": "hold", "reason": "Wait."});
    let p = match shape.rsplit('/').next().unwrap() {
        "milestones" => press(18),
        "act" => press(20).with(hold),
        "say" => press(21),
        "waits" => press(22),
        "queue" => press(23),
        "control" => press(24),
        other => panic!("this test knows no press {other}"),
    };
    format!("{} ", p.text())
}

/// A press at the people's address whose right, or whose sign-in, is gone when
/// its body is whole does nothing and is told so. The same press is done where
/// nothing is gone, so what stops it is not its body.
#[tokio::test]
async fn a_press_is_asked_again_when_its_body_is_whole() {
    let mut wrong = Vec::new();
    for gone in [Gone::Right, Gone::SignIn, Gone::Nothing] {
        for (site, shape) in workshop::web::App::presses() {
            let (r, persons) = rig_of_readers().await;
            let (host, cookie) = r.sites().await.remove(site).unwrap();
            let (before, body) = (r.all(), good(shape));
            // The window that has control, and for control another.
            let window = if shape.ends_with("/control") {
                OTHER
            } else {
                WINDOW
            };
            let path = shape.replace("{f}", FACTORY).replace("{n}", "9");
            let origin = format!("http://{host}");
            let headers = [
                ("origin", origin.as_str()),
                ("cookie", &cookie),
                ("x-viewer", window),
            ];
            let status = match gone {
                Gone::Right => 403,
                Gone::SignIn => 401,
                Gone::Nothing => 200,
            };
            let goes = || match gone {
                Gone::Right => {
                    persons.hide(true);
                    r.w.app.rights_run_out();
                }
                Gone::SignIn => r.auth.sign_out(Some(&cookie), net::now()),
                Gone::Nothing => {}
            };
            let stream = TcpStream::connect(r.w.addr).await.unwrap();
            let (got, said) = post_late(stream, (&host, &path), &headers, &body, goes).await;
            let (done, stays) = (r.all() != before, status == 200);
            if got != status || done != stays {
                wrong.push(format!(
                    "{gone:?}, {site} {shape}: {got} {said}, done: {done}"
                ));
            }
            if !stays && r.woken().await {
                wrong.push(format!("{gone:?}, {site} {shape}: the pass was woken"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The answer's status and whether the press did something, where its body
/// comes in eight pieces, one each second.
async fn slowly(site: &'static str, shape: &'static str) -> (String, bool) {
    let r = rig().await;
    let (host, cookie) = r.sites().await.remove(site).unwrap();
    let (before, body) = (r.all(), good(shape));
    let window = if shape.ends_with("/control") {
        OTHER
    } else {
        WINDOW
    };
    let path = shape.replace("{f}", FACTORY).replace("{n}", "9");
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: {host}\r\norigin: http://{host}\r\n\
         cookie: {cookie}\r\nx-viewer: {window}\r\nconnection: close\r\n\
         content-length: {}\r\n\r\n",
        body.len()
    );
    let mut stream = TcpStream::connect(r.w.addr).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    for piece in body.as_bytes().chunks(body.len().div_ceil(8)) {
        tokio::time::sleep(Duration::from_secs(1)).await;
        stream.write_all(piece).await.unwrap();
    }
    let mut got = String::new();
    let end = stream.read_to_string(&mut got);
    tokio::time::timeout(SOON, end).await.unwrap().unwrap();
    let line = got.lines().next().unwrap_or_default().to_owned();
    (line, r.all() != before)
}

/// A press whose body comes slowly, and is whole in its time, is made.
#[tokio::test]
async fn a_press_whose_body_comes_slowly_is_made() {
    let presses: Vec<_> = workshop::web::App::presses().collect();
    let mut coming = Vec::new();
    for (site, shape) in presses {
        coming.push((site, shape, tokio::spawn(slowly(site, shape))));
    }
    let mut wrong = Vec::new();
    for (site, shape, press) in coming {
        let (line, done) = press.await.unwrap();
        if !line.starts_with("HTTP/1.1 200 ") || !done {
            wrong.push(format!("{site} {shape}: {line}, done: {done}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The host of `site`, as [`workshop::web::App::presses`] names it.
fn host_of(site: &str) -> String {
    match site {
        "landing" => LANDING.to_owned(),
        "chat" => CHAT.to_owned(),
        _ => format!("{FACTORY}{}.example.org", settings::HOST_LABEL),
    }
}

impl Rig {
    /// A press of `who` at the people's address, of whose body `sent` bytes
    /// come and then no more: its stream.
    async fn unfinished(
        &self,
        (site, shape): (&str, &str),
        who: &str,
        headers: &str,
        sent: usize,
    ) -> TcpStream {
        let host = host_of(site);
        let cookie = match site {
            "host" => self.sites().await.remove(site).unwrap().1,
            _ => self.people[who].1.clone(),
        };
        let path = shape.replace("{f}", FACTORY).replace("{n}", "9");
        let head = format!(
            "POST {path} HTTP/1.1\r\nhost: {host}\r\ncookie: {cookie}\r\n{headers}\
             transfer-encoding: chunked\r\n\r\n"
        );
        let mut stream = TcpStream::connect(self.w.addr).await.unwrap();
        stream.write_all(head.as_bytes()).await.unwrap();
        if sent > 0 {
            let piece = format!("{sent:x}\r\n{}\r\n", " ".repeat(sent));
            stream.write_all(piece.as_bytes()).await.unwrap();
        }
        stream
    }
}

/// What comes on `stream` before a body that stays away is given up.
async fn told(mut stream: TcpStream) -> String {
    let mut got = vec![0; 4096];
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut got)).await;
    match read {
        Ok(Ok(n)) => String::from_utf8_lossy(&got[..n]).into_owned(),
        Ok(Err(e)) => e.to_string(),
        Err(_) => "nothing".to_owned(),
    }
}

/// What a press is refused for by who sends it, or from where, it is refused
/// for at once: nobody waits for a body that is not read.
#[tokio::test]
async fn a_press_that_may_not_be_made_waits_for_no_body() {
    let r = rig().await;
    let before = r.all();
    let window = format!("x-viewer: {WINDOW}\r\n");
    let elsewhere = "origin: http://elsewhere.example.org\r\n";
    let mut wrong = Vec::new();
    for press in workshop::web::App::presses() {
        let from_a_window = press.0 == "chat" && !press.1.ends_with("/act");
        let asks = match from_a_window {
            true => [
                (READER, &*window, "403", workshop::web::NOT_AN_OPERATOR),
                (PERSON, "", "400", "X-Viewer is missing"),
            ],
            false => [
                (PERSON, elsewhere, "403", "press from the site itself"),
                (PERSON, "", "403", "press from the site itself"),
            ],
        };
        for (who, headers, status, why) in asks {
            if headers.is_empty() && press.1.ends_with("/queue") {
                // From this machine that is millwright's own.
                continue;
            }
            let got = told(r.unfinished(press, who, headers, 0).await).await;
            let status = format!("HTTP/1.1 {status} ");
            if !got.starts_with(&status) || !got.contains(why) {
                let line = got.lines().next().unwrap_or_default();
                wrong.push(format!("{press:?} of {who}, {headers:?}: {line}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(r.all(), before);
}

/// The body of a press is read as far as such a press may be long and no
/// further.
#[tokio::test]
async fn a_press_that_is_too_long_is_refused_before_its_end() {
    let r = rig().await;
    let before = r.all();
    let mut wrong = Vec::new();
    for press in workshop::web::App::presses() {
        let host = host_of(press.0);
        let headers = format!("origin: http://{host}\r\nx-viewer: {WINDOW}\r\n");
        let max = match press.1.ends_with("/act") {
            true => workshop::web::LOG_MAX * 12 + workshop::web::BODY_MAX,
            false => workshop::web::BODY_MAX,
        };
        let got = told(r.unfinished(press, PERSON, &headers, max + 1).await).await;
        if !got.starts_with("HTTP/1.1 413 ") {
            let line = got.lines().next().unwrap_or_default();
            wrong.push(format!("{press:?}: {line}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(r.all(), before);
}

/// The same for a call of the program's.
#[tokio::test]
async fn a_call_is_asked_again_when_its_body_is_whole() {
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    let each = presses().into_iter().chain([hold]);
    let each =
        each.flat_map(|p| [Gone::Right, Gone::SignIn, Gone::Nothing].map(|gone| (gone, p.clone())));
    for (gone, p) in each {
        let (r, persons) = rig_of_readers().await;
        let before = r.all();
        let path = format!("/v1/f/{FACTORY}/{}", p.path);
        let headers = [
            ("x-industry-person", r.handle(PERSON)),
            ("x-industry-viewer", p.window.unwrap_or(WINDOW)),
        ];
        // An act of 24 has no body, and one is no harm.
        let body = format!("{} ", p.text());
        let status = match gone {
            Gone::Right => 403,
            Gone::SignIn => 401,
            Gone::Nothing => 200,
        };
        let goes = || match gone {
            Gone::Right => {
                persons.hide(true);
                r.w.app.rights_run_out();
            }
            Gone::SignIn => r.w.app.people().end(r.handle(PERSON)),
            Gone::Nothing => {}
        };
        let stream = UnixStream::connect(&r.w.socket).await.unwrap();
        let (got, said) = post_late(stream, ("ui.sock", &path), &headers, &body, goes).await;
        assert_eq!(got, status, "{gone:?}, {}: {said}", p.n);
        if status == 200 {
            assert_ne!(r.all(), before, "{}: nothing was done", p.n);
            continue;
        }
        assert!(!r.woken().await, "{gone:?}, {}", p.n);
        assert_eq!(r.all(), before, "{gone:?}, {}", p.n);
    }
}

/// A call of the program's whose body stays away is let go after its time, and
/// nothing is done.
#[tokio::test]
async fn a_call_whose_body_stays_away_is_let_go() {
    let r = rig().await;
    let before = r.all();
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    let mut waiting = Vec::new();
    for p in presses().into_iter().chain([hold]) {
        let (mut stream, _) = r.begun(&p).await;
        waiting.push(tokio::spawn(async move {
            let mut got = [0; 12];
            let read = stream.read_exact(&mut got);
            // The text of a ticket has 30 seconds to come, any other 10.
            let time = Duration::from_secs(if p.n == 20 { 35 } else { 15 });
            let read = tokio::time::timeout(time, read).await;
            (p.n, read.is_ok(), got)
        }));
    }
    for w in waiting {
        let (n, came, got) = w.await.unwrap();
        assert!(came, "{n}: nothing came");
        assert_eq!(&got, b"HTTP/1.1 408", "{n}");
    }
    assert_eq!(r.all(), before);
}

/// An operator of the factory whom the repository is hidden from, or of whom it
/// cannot be found out, presses nothing in its chat. The code host is asked
/// once for all the presses of one whose right is known.
#[tokio::test]
async fn an_operator_who_may_not_read_the_repository_presses_nothing() {
    let chat = [21, 22, 23, 24].map(press);
    for web in [true, false] {
        let (r, persons) = rig_of_readers().await;
        let mut asked = Vec::new();
        for p in &chat {
            let (status, v) = r.by(web, p).await;
            assert_eq!(status, 200, "{web} {}: {v}", p.n);
            asked.push(persons.facts_asked());
        }
        assert_eq!(asked[0], asked[3], "{web}: {asked:?}");

        for (outcome, status) in [
            (tehas_ports::Outcome::NotFound, 403),
            (Fault::Timeout.outcome(), if web { 502 } else { 503 }),
        ] {
            let (r, persons) = rig_of_readers().await;
            persons.facts_fail(Some(outcome));
            let before = r.all();
            for p in &chat {
                let (got, v) = r.by(web, p).await;
                assert_eq!(got, status, "{web} {}: {v}", p.n);
                assert_eq!(kind(&v) == "not-a-reader", status == 403, "{v}");
            }
            assert_eq!(r.all(), before, "{web}");
        }
    }
}

/// So is one whose right cannot be found out: nothing is done.
#[tokio::test]
async fn a_press_in_doubt_does_nothing() {
    for (web, status) in [(true, 502), (false, 503)] {
        let (r, persons) = rig_of_readers().await;
        persons.facts_fail(Some(Fault::Timeout.outcome()));
        let (before, read) = (r.all(), read_of(&persons));
        for p in telling() {
            let (got, v) = r.by(web, &p).await;
            assert_eq!(got, status, "{web} {p:?}: {v}");
            let says = v["title"].as_str().unwrap();
            assert!(says.contains("could not be checked"), "{v}");
        }
        assert_eq!(read_of(&persons), read, "{web}");
        assert!(!r.woken().await, "{web}");
        assert_eq!(r.all(), before, "{web}");
    }
}

/// A press on a factory whose repository the workshop does not know is one on
/// a factory that is not there.
#[tokio::test]
async fn a_press_on_a_factory_of_no_known_repository_finds_nothing() {
    for web in [true, false] {
        let r = rig().await;
        r.w.app.set_known(no_repository());
        let before = r.all();
        for p in telling() {
            let (status, v) = r.by(web, &p).await;
            assert_eq!(status, 404, "{web} {p:?}: {v}");
        }
        assert!(!r.woken().await, "{web}");
        assert_eq!(r.all(), before, "{web}");
    }
}

/// And so is its page.
#[tokio::test]
async fn a_page_of_a_factory_of_no_known_repository_is_its_labellers_alone() {
    let r = rig().await;
    r.w.app.set_known(no_repository());
    let headers = [("cookie", &*r.people[PERSON].1)];
    for path in ["", "/usage.json", "/live", "/milestones", "/releases.json"] {
        for (f, want) in [(FACTORY, 403), ("other", 404)] {
            let stream = TcpStream::connect(r.w.addr).await.unwrap();
            let path = format!("/factory/{f}{path}");
            let body = Full::new(Bytes::new());
            let got = send(stream, ("GET", LANDING, &path), &headers, body).await;
            assert_eq!(got.status().as_u16(), want, "{path}");
            let body = got.into_body().collect().await.unwrap().to_bytes();
            let body = String::from_utf8_lossy(&body);
            let labellers = body.contains(workshop::web::NOT_A_LABELLER);
            assert_eq!(labellers, want == 403, "{path}: {body}");
        }
    }
}

/// A factory without a chat says the same to a person who is not on its list
/// at both doors: what is read there is not theirs, and there is nothing to
/// press.
#[tokio::test]
async fn both_doors_say_the_same_of_a_factory_without_a_chat() {
    let r = rig().await;
    r.w.app.set_known(no_repository());
    let reads = [
        ("milestones", LANDING, "/factory/acme-web/milestones.json"),
        ("releases", LANDING, "/factory/acme-web/releases.json"),
        ("ticket/9", LANDING, "/api/acme-web/ticket/9"),
        ("ticket/9/events", LANDING, "/api/acme-web/ticket/9/events"),
        ("lines", CHAT, "/api/acme-web/lines"),
        ("events", CHAT, "/api/acme-web/events"),
        // The queue is left out: the agent's program reads it on the loopback,
        // and this test runs as its user.
        ("waits", CHAT, "/api/acme-web/waits"),
    ];
    let socket = reads.map(|(path, ..)| format!("/v1/f/{FACTORY}/{path}"));
    let mut reads: Vec<_> = socket
        .into_iter()
        .zip(reads.map(|(_, h, p)| (h, p)))
        .collect();
    let live = (LANDING, "/factory/acme-web/live");
    reads.push((format!("/v1/live?factory={FACTORY}"), live));
    let (handle, cookie) = &r.people[PERSON];
    for (path, (host, page)) in reads {
        let (status, _, body) = r.w.call_as(handle, "GET", &path).await;
        let inside: Value = serde_json::from_slice(&body).unwrap();
        let headers = [("cookie", &**cookie)];
        let (status_of_page, _, body) = raw(r.w.addr, "GET", host, page, &headers, None).await;
        let web: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!((status, status_of_page), (403, 403), "{path}");
        assert_eq!(inside["title"], web["title"], "{path}");
        assert_eq!(web["title"], workshop::web::NOT_A_LABELLER, "{path}");
    }
    for p in presses() {
        let ways = [r.by(false, &p).await, r.by(true, &p).await];
        assert_eq!(ways.map(|(status, _)| status), [404, 404], "{p:?}");
    }
}

/// The refusal does not wait for the body, by either way.
#[tokio::test]
async fn a_press_is_refused_before_its_body() {
    let (r, persons) = rig_of_readers().await;
    persons.hide(true);
    let soon = Duration::from_secs(5);
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    for p in [hold, press(18)] {
        let (mut stream, _) = r.begun(&p).await;
        let mut got = String::new();
        let end = tokio::time::timeout(soon, stream.read_to_string(&mut got)).await;
        end.expect("the socket waits").unwrap();
        assert!(got.starts_with("HTTP/1.1 403 "), "{}: {got}", p.n);

        let mut stream = TcpStream::connect(r.w.addr).await.unwrap();
        let head = format!(
            "POST {} HTTP/1.1\r\nhost: {}\r\norigin: http://{}\r\ncookie: {}\r\n\
             connection: close\r\ncontent-length: 40\r\n\r\n",
            p.web.1, p.web.0, p.web.0, r.people[PERSON].1
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        let mut got = String::new();
        let end = tokio::time::timeout(soon, stream.read_to_string(&mut got)).await;
        end.expect("the web waits").unwrap();
        assert!(got.starts_with("HTTP/1.1 403 "), "{}: {got}", p.n);
    }
}

/// In doubt the socket's refusal does not wait for the body either. A press on
/// a ticket is read whole first, as its note may have been posted before.
#[tokio::test]
async fn a_press_in_doubt_is_refused_before_its_body() {
    let (r, persons) = rig_of_readers().await;
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    let before = r.all();
    for p in presses() {
        let (mut stream, body) = r.begun(&p).await;
        let mut got = String::new();
        if p.n == 20 {
            let early = tokio::time::timeout(Duration::from_millis(500), stream.read_u8());
            assert!(early.await.is_err(), "the ticket's press is not read");
            stream.write_all(body.as_bytes()).await.unwrap();
        }
        let end = tokio::time::timeout(Duration::from_secs(5), stream.read_to_string(&mut got));
        let end = end.await;
        end.unwrap_or_else(|_| panic!("{} waits for its body", p.n))
            .unwrap();
        assert!(got.starts_with("HTTP/1.1 503 "), "{}: {got}", p.n);
        assert!(got.contains("unsure"), "{}: {got}", p.n);
    }
    assert_eq!(r.all(), before);
}

/// A ticket has one press, `act`: a post to it by another word is nothing.
#[tokio::test]
async fn a_ticket_has_no_other_press() {
    let r = rig().await;
    let before = r.all();
    for (host, n) in [(LANDING, 9), (CHAT, 9), (CHAT, 999)] {
        let mut p = press(20).with(json!({"text": WORD}));
        p.web = (host, format!("/api/{FACTORY}/ticket/{n}/say"));
        assert_eq!(r.on_the_web(PERSON, &p).await.0, 404, "{host}");
    }
    assert_eq!(r.all(), before);
}

/// While another window has control the answer names who has it.
#[tokio::test]
async fn a_press_from_another_window_names_who_has_control() {
    let r = rig().await;
    let before = r.all();
    for n in [21, 22, 23] {
        let mut p = press(n);
        p.window = Some(OTHER);
        let (status, v) = r.pressed(PERSON, &p).await;
        assert_eq!(status, 423, "{n}: {v}");
        let title = format!(
            "{} has control of this chat.",
            v["holder"].as_str().unwrap()
        );
        assert_eq!(v["title"], title.as_str());
    }
    assert_eq!(r.all(), before);
    // It takes control, and then its word is heard.
    assert_eq!(r.pressed(PERSON, &press(24)).await.0, 200);
    let mut p = press(21);
    p.window = Some(OTHER);
    assert_eq!(r.pressed(PERSON, &p).await.0, 200);
}

/// Control of a chat is a person's: who signs in after somebody else in the
/// same window is another viewer and takes control first, at both doors, and the
/// stream of theirs does not keep the other one's. The person themselves goes
/// on after a new sign-in.
#[tokio::test]
async fn control_is_a_persons_and_not_a_windows() {
    for web in [false, true] {
        let mut r = rig().await;
        let at = |n: u8| {
            let mut p = press(n);
            p.window = Some(OTHER);
            p
        };
        assert_eq!(r.by(web, &at(24)).await.0, 200);
        r.next_signs_in(PERSON, FIRST.account);
        let (status, v) = r.by(web, &at(21)).await;
        assert_eq!(status, 200, "{web}: {v}");

        let first = Window::of(OTHER, Some(&account(PERSON, FIRST.account)));
        let second = Window::of(OTHER, Some(&account(SECOND, "3")));
        r.next_signs_in(SECOND, "3");
        let _open = r.stream_of(web, OTHER).await;
        // The stream alone makes them a viewer of their own.
        assert_ne!(r.name_of(&first), r.name_of(&second), "{web}");
        let before = r.all();
        for n in [21, 22, 23] {
            let (status, v) = r.by(web, &at(n)).await;
            assert_eq!(status, 423, "{web} {n}: {v}");
        }
        assert_eq!(r.all(), before, "{web}");
        {
            let tab = &r.w.app.board().tabs[FACTORY];
            let p = tab.presence.lock().unwrap();
            let names = [&first, &second].map(|w| p.name(w.as_str()).unwrap());
            assert_ne!(names[0], names[1], "{web}");
            assert_eq!(p.here(net::now()), 1, "{web}");
            assert_eq!(p.holder(net::now()).as_ref(), Some(&names[0]), "{web}");
            let later = net::now() + workshop_auth::presence::GONE + 2;
            assert_eq!(p.holder(later), None, "{web}: the stream kept it");
        }
        assert_eq!(r.by(web, &at(24)).await.0, 200);
        let taken = r.lines().last().unwrap().1.clone();
        assert!(taken.ends_with(" took control"), "{web}: {taken}");
        // Now it is theirs, and their open stream keeps it.
        {
            let tab = &r.w.app.board().tabs[FACTORY];
            let p = tab.presence.lock().unwrap();
            let later = net::now() + workshop_auth::presence::GONE + 2;
            assert_eq!(p.holder(later), p.name(second.as_str()), "{web}");
        }
        for n in [21, 22, 23] {
            let (status, v) = r.by(web, &at(n)).await;
            assert_eq!(status, 200, "{web} {n}: {v}");
        }
        // The move of the queue is theirs, by their own number and their login.
        let lines = r.lines();
        let moved: Vec<_> = lines.iter().filter(|l| l.1.contains(" moved ")).collect();
        assert_eq!(moved.len(), 1, "{web}: {lines:?}");
        let own = format!("{} ({SECOND}) moved ", r.name_of(&second));
        assert!(moved[0].1.starts_with(&own), "{web}: {moved:?}");
        let said = r.lines().into_iter().rfind(|l| l.0 == Kind::Admin);
        assert_eq!(said.unwrap().2.as_deref(), Some(SECOND), "{web}");
    }
}

/// A sign-in of `login`, whose account has this number.
fn account(login: &str, number: &str) -> Person {
    Person::signed_in(login.into(), number.into(), "made-up".into(), i64::MAX)
}

impl Rig {
    /// Who sat at [`PERSON`]'s place signs out at both doors, and `login` signs
    /// in there.
    fn next_signs_in(&mut self, login: &'static str, number: &str) {
        let (handle, cookie) = &self.people[PERSON];
        self.w.app.people().end(handle);
        self.auth.sign_out(Some(cookie), net::now());
        let (by_handle, by_cookie) = (account(login, number), account(login, number));
        let world = self.world.clone();
        let world = world.with_account(login, AccountKind::Person, Standing::Write);
        for p in [&by_handle, &by_cookie] {
            world.clone().person(p.key(), login);
        }
        let handle = self.w.app.people().open(by_handle, Moment::now()).unwrap();
        let id = self.auth.session_for(by_cookie, net::now()).unwrap();
        let there = (handle.expose().to_owned(), format!("industry_session={id}"));
        self.people.insert(PERSON, there);
    }

    /// What the chat calls `window`.
    fn name_of(&self, window: &Window) -> String {
        let tab = &self.w.app.board().tabs[FACTORY];
        let name = tab.presence.lock().unwrap().name(window.as_str());
        name.unwrap()
    }

    /// Their stream of the chat in `window`, past its first word.
    async fn stream_of(&self, web: bool, window: &str) -> hyper::body::Incoming {
        let (handle, cookie) = &self.people[PERSON];
        let body = Full::new(Bytes::new());
        let got = if web {
            let stream = TcpStream::connect(self.w.addr).await.unwrap();
            let path = format!("/api/{FACTORY}/events?viewer={window}");
            send(stream, ("GET", CHAT, &path), &[("cookie", cookie)], body).await
        } else {
            let stream = UnixStream::connect(&self.w.socket).await.unwrap();
            let path = format!("/v1/f/{FACTORY}/events");
            let with = [
                ("x-industry-person", handle.as_str()),
                ("x-industry-viewer", window),
            ];
            send(stream, ("GET", "ui.sock", &path), &with, body).await
        };
        assert_eq!(got.status(), 200);
        let mut got = got.into_body();
        got.frame().await.unwrap().unwrap();
        got
    }
}

/// The longest body of each press, and one byte over it.
#[tokio::test]
async fn a_press_is_as_long_as_its_kind_may_be() {
    let r = rig().await;
    let before = r.all();
    let padded = |p: &Press, len: usize| {
        let text = p.text();
        let pad = " ".repeat(len - text.len());
        format!("{text}{pad}")
    };
    let headers = [
        ("x-industry-person", r.handle(PERSON)),
        ("x-industry-viewer", WINDOW),
    ];
    let log_max = 60_000 * 12 + BODY_MAX;
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    let mut long: Vec<_> = presses().map(|p| (p, BODY_MAX)).into();
    long[1].1 = log_max;
    long.push((hold, BODY_MAX));
    for (p, max) in &long {
        let (status, v) = r.sent(p.path, &headers, padded(p, max + 1)).await;
        assert_eq!(status, 413, "{}: {v}", p.n);
        assert!(v["title"].is_string(), "{}: {v}", p.n);
    }
    assert_eq!(r.all(), before);
    for (p, max) in &long {
        let (status, v) = r.sent(p.path, &headers, padded(p, *max)).await;
        assert_eq!(status, 200, "{}: {v}", p.n);
    }
}

impl Rig {
    /// The head and the first bytes of `p`, sent for [`PERSON`], and the rest.
    async fn begun(&self, p: &Press) -> (UnixStream, String) {
        let mut stream = UnixStream::connect(&self.w.socket).await.unwrap();
        // An act of 24 has no body, and one is no harm.
        let body = format!("{} ", p.text());
        let window = p.window.unwrap_or(WINDOW);
        let head = format!(
            "POST /v1/f/{FACTORY}/{} HTTP/1.1\r\nhost: ui.sock\r\nconnection: close\r\n\
             x-industry-person: {}\r\nx-industry-viewer: {window}\r\n\
             content-length: {}\r\n\r\n",
            p.path,
            self.handle(PERSON),
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        (stream, body)
    }
}

/// A sign-in that ends between the parts of the body, by a sign-out or a
/// refused token, presses nothing.
#[tokio::test]
async fn a_sign_in_that_ends_meanwhile_presses_nothing() {
    for (p, refused) in presses()
        .into_iter()
        .flat_map(|p| [(p.clone(), false), (p, true)])
    {
        let r = rig().await;
        let before = r.all();
        let (mut stream, body) = r.begun(&p).await;
        let (one, two) = body.split_at(body.len() / 2);
        stream.write_all(one.as_bytes()).await.unwrap();
        // The head is read, and who it names looked up.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let people = r.w.app.people();
        let person = people.person(r.handle(PERSON), Moment::now()).unwrap();
        match refused {
            true => assert!(people.end_refused(&person, Moment::now())),
            false => people.end(r.handle(PERSON)),
        }
        stream.write_all(two.as_bytes()).await.unwrap();
        let mut got = String::new();
        let end = stream.read_to_string(&mut got);
        tokio::time::timeout(SOON, end).await.unwrap().unwrap();
        assert!(got.starts_with("HTTP/1.1 401 "), "{}: {got}", p.n);
        assert!(got.contains("signed-out"), "{}: {got}", p.n);
        assert_eq!(r.all(), before, "{}", p.n);
    }
}

/// A gate that opens with the end of its test, also of one that fails: the
/// runtime waits for the call the gate holds.
struct Opened(Gate);

impl Drop for Opened {
    fn drop(&mut self) {
        self.0.open();
    }
}

/// A caller that goes away once its press is here changes nothing of it: the
/// epic and both its parts are pulled, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_is_done_whole_when_its_caller_goes_away() {
    let gate = Opened(Gate::new());
    let held = gate.0;
    let set = Op::Tickets(TicketsOp::SetTarget);
    let r = rig_on(false, |site| {
        Arc::new(Faulty::new(site).on(set, Fault::Held(held)))
    })
    .await;
    let (mut stream, body) = r.begun(&press(18)).await;
    stream.write_all(body.as_bytes()).await.unwrap();
    // A thread of its own: one of the runtime's would hold the test for ever
    // when nothing arrives.
    let (tell, there) = tokio::sync::oneshot::channel();
    let at = gate.0;
    std::thread::spawn(move || {
        at.arrived();
        let _ = tell.send(());
    });
    tokio::time::timeout(SOON, there).await.unwrap().unwrap();
    drop(stream);
    // The server sees that the caller is gone.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.targets(), 0);
    gate.0.open();
    let done = async {
        while r.targets() < 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(SOON, done).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(r.targets(), 3);
}

/// Two presses on ticket 9: the first is held at the code host while the
/// second comes.
struct Behind {
    r: Arc<Rig>,
    gate: Opened,
}

/// Who presses what, and whether the program brings it.
type By = (&'static str, Value, bool);

impl Behind {
    async fn new() -> Behind {
        Behind::and_then(None).await
    }

    /// The first press is held at a gate of its own where `next` holds those
    /// after it.
    async fn and_then(next: Option<Gate>) -> Behind {
        Behind::with(next, |site| site).await
    }

    /// The same, with the persons whose rights the test changes.
    async fn of_persons() -> (Behind, PersonSite) {
        let mut persons = None;
        let b = Behind::with(None, |site| persons.insert(PersonSite::new(site)).site()).await;
        (b, persons.unwrap())
    }

    async fn with(next: Option<Gate>, on: impl FnOnce(Arc<dyn Site>) -> Arc<dyn Site>) -> Behind {
        let gate = Opened(Gate::new());
        let held = gate.0;
        let apply = Op::Tickets(TicketsOp::Apply);
        let r = rig_on(false, |site| {
            let site = Faulty::new(site).on(apply, Fault::Held(held));
            on(Arc::new(match next {
                Some(next) => site.times(1).on(apply, Fault::Held(next)),
                None => site,
            }))
        })
        .await;
        Behind {
            r: Arc::new(r),
            gate,
        }
    }

    fn press(&self, (login, body, program): By) -> tokio::task::JoinHandle<Answer> {
        let r = Arc::clone(&self.r);
        tokio::spawn(async move {
            let p = press(20).with(body);
            match program {
                true => r.pressed(login, &p).await,
                false => r.on_the_web(login, &p).await,
            }
        })
    }

    /// `first`, once the code host holds it.
    async fn held(&self, first: By) -> tokio::task::JoinHandle<Answer> {
        let first = self.press(first);
        // A thread of its own: one of the runtime's would hold the test for
        // ever when nothing arrives.
        let (tell, there) = tokio::sync::oneshot::channel();
        let at = self.gate.0;
        std::thread::spawn(move || {
            at.arrived();
            let _ = tell.send(());
        });
        tokio::time::timeout(SOON, there).await.unwrap().unwrap();
        first
    }

    /// What each is answered when `second` comes behind `first`, which hands
    /// it the turn as soon as it is done.
    async fn both(&self, first: By, second: By) -> [Answer; 2] {
        self.meanwhile(first, second, || {}).await
    }

    /// The same, when `then` happens while the second waits.
    async fn meanwhile(&self, first: By, second: By, then: impl FnOnce()) -> [Answer; 2] {
        let first = self.held(first).await;
        let second = self.press(second);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!second.is_finished(), "it waits for the first");
        then();
        self.gate.0.open();
        let first = first.await.unwrap();
        let second = tokio::time::timeout(SOON, second).await;
        [first, second.expect("the turn is handed on").unwrap()]
    }

    /// How many notes stand on the ticket, once nothing is on its way.
    async fn notes(&self) -> usize {
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.r.world.wrote().len()
    }
}

fn top() -> Value {
    json!({"kind": "top"})
}

fn note(text: &str) -> Value {
    json!({"kind": "log", "text": text, "key": text})
}

/// The same press of one person right behind the first is done once, by
/// whichever way each came, and both have its answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_sent_twice_is_done_once_by_either_way() {
    for (one, two) in [(true, true), (true, false), (false, true), (false, false)] {
        let b = Behind::new().await;
        let [first, second] = b.both((PERSON, top(), one), (PERSON, top(), two)).await;
        assert_eq!(first.0, 200, "{one} {two}: {first:?}");
        assert_eq!(first, second, "{one} {two}");
        assert_eq!(b.notes().await, 1, "{one} {two}");
    }
}

/// The same press of another person, or another press of the same, is one of
/// its own, by whichever way each came.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_behind_another_is_its_own_by_either_way() {
    for (one, two) in [(true, true), (true, false), (false, true)] {
        for (login, body) in [(READER, note("One.")), (PERSON, note("Two."))] {
            let b = Behind::new().await;
            let first = (PERSON, note("One."), one);
            let got = b.both(first, (login, body, two)).await;
            assert_eq!(got.each_ref().map(|a| a.0), [200, 200], "{got:?}");
            assert_eq!(b.notes().await, 2, "{login} {one} {two}");
            let who: Vec<_> = b.r.world.wrote().into_iter().map(|w| w.by).collect();
            assert_eq!(who[0] == who[1], login == PERSON, "{who:?}");
        }
    }
}

/// A press of the program whose person signs out while it waits for its turn
/// is not made, nor is it shown what the same press before it did. The turn
/// goes on to the next, with that one's answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_whose_sign_in_ends_while_it_waits_is_not_made() {
    for body in [top(), note("One.")] {
        let b = Behind::new().await;
        let first = (READER, note("One."), false);
        let ends = || b.r.w.app.people().end(b.r.handle(PERSON));
        let got = b.meanwhile(first, (PERSON, body, true), ends).await;
        assert_eq!((got[0].0, got[1].0), (200, 401), "{got:?}");
        assert_eq!(kind(&got[1].1), "signed-out");
        assert_eq!(b.notes().await, 1);
    }
    let b = Behind::new().await;
    let first = b.held((PERSON, top(), false)).await;
    let mut behind = Vec::new();
    for program in [true, false] {
        behind.push(b.press((PERSON, top(), program)));
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    b.r.w.app.people().end(b.r.handle(PERSON));
    b.gate.0.open();
    let first = first.await.unwrap();
    assert_eq!(first.0, 200, "{first:?}");
    let third = behind.pop().unwrap().await.unwrap();
    let (status, v) = behind.pop().unwrap().await.unwrap();
    assert_eq!((status, kind(&v)), (401, "signed-out"), "{v}");
    assert_eq!(third, first, "it has the answer");
    assert_eq!(b.notes().await, 1);
}

/// Neither is one whose person loses the right to read meanwhile, or whose
/// token the code host takes no more, or where it does not say: also behind
/// the same press, which it is shown nothing of. A note, which asked for the right
/// before it waited, asks again in its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_whose_right_ends_while_it_waits_is_not_made() {
    let ends = [
        (tehas_ports::Outcome::NotFound, 403, "not-a-reader"),
        (Fault::SignedOut.outcome(), 401, "signed-out"),
        (Fault::Timeout.outcome(), 503, "unavailable"),
    ];
    for (fault, status, says) in ends {
        for (first, second) in [
            ((READER, note("One."), false), top()),
            ((PERSON, top(), false), top()),
            ((READER, note("One."), false), note("Two.")),
            ((PERSON, note("One."), false), note("One.")),
        ] {
            let equal = first.0 == PERSON;
            let (b, persons) = Behind::of_persons().await;
            let [_, (got, v)] = b
                .meanwhile(first, (PERSON, second, true), || {
                    persons.facts_fail(Some(fault.clone()));
                    b.r.w.app.rights_run_out();
                })
                .await;
            // Where the same press was made, it is not said that it was not.
            let status = if equal && status == 503 { 502 } else { status };
            assert_eq!(got, status, "{fault:?} {equal}: {v}");
            if status < 500 {
                assert_eq!(kind(&v), says, "{fault:?} {equal}: {v}");
            }
            assert_eq!(b.notes().await, 1, "{fault:?} {equal}");
        }
    }
}

/// Nor is one whose person signs out while their right is asked for in its turn,
/// by whichever way it came and whatever the answer is. Nothing else stops it: the
/// code host here takes the token of who has signed out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_whose_sign_in_ends_during_the_question_in_its_turn_is_not_made() {
    for (program, may) in [(true, true), (true, false), (false, true), (false, false)] {
        for body in [top(), note("Two.")] {
            let what = format!("program: {program}, may: {may}, {body}");
            let (b, persons) = Behind::of_persons().await;
            let (r, there) = (Arc::clone(&b.r), persons.clone());
            let asked = Arc::new(AtomicBool::new(false));
            let was = Arc::clone(&asked);
            let first = (READER, note("One."), false);
            let [first, (got, v)] = b
                .meanwhile(first, (PERSON, body, program), || {
                    b.r.w.app.rights_run_out();
                    persons.when_asked(move || {
                        let (handle, cookie) = &r.people[PERSON];
                        r.w.app.people().end(handle);
                        r.auth.sign_out(Some(cookie), net::now());
                        there.hide(!may);
                        was.store(true, Ordering::SeqCst);
                    });
                })
                .await;
            assert_eq!(first.0, 200, "{what}: {first:?}");
            assert!(asked.load(Ordering::SeqCst), "{what}: it was asked");
            assert_eq!(got, 401, "{what}: {v}");
            assert_eq!(b.notes().await, 1, "{what}");
        }
    }
}

/// A press that still waits for its turn when its call ends is not made, and
/// says so. An equal one may be made all the same, so that one is not known.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_that_never_had_its_turn_was_not_done() {
    for first in [(PERSON, note("One."), false), (PERSON, top(), true)] {
        let b = Behind::new().await;
        let equal = first.2;
        let first = b.held(first).await;
        b.r.w.app.presses_wait(300);
        let (status, v) = b.press((PERSON, top(), true)).await.unwrap();
        let title = v["title"].as_str().unwrap();
        if equal {
            assert_eq!(status, 504, "{v}");
            assert!(title.contains("not known"), "{v}");
        } else {
            assert_eq!(status, 503, "{v}");
            assert!(title.contains("not done"), "{v}");
        }
        assert_eq!(b.notes().await, 0);
        b.gate.0.open();
        assert_eq!(first.await.unwrap().0, 200);
        assert_eq!(b.notes().await, 1, "the second is not made later");
    }
}

/// A press that waited and has its turn is one under way: when its call ends
/// then, it is not known, at once, and it is done all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_that_waited_and_had_its_turn_is_not_known() {
    let next = Opened(Gate::new());
    let b = Behind::and_then(Some(next.0)).await;
    let first = b.held((PERSON, note("One."), false)).await;
    // Long enough to have its turn on a busy machine: the call ends only after it.
    b.r.w.app.presses_wait(6000);
    let second = b.press((PERSON, top(), true));
    tokio::time::sleep(Duration::from_millis(300)).await;
    b.gate.0.open();
    assert_eq!(first.await.unwrap().0, 200);
    let (status, v) = second.await.unwrap();
    assert_eq!(status, 504, "{v}");
    assert!(v["title"].as_str().unwrap().contains("not known"), "{v}");
    assert_eq!(b.notes().await, 1);
    next.0.open();
    assert_eq!(b.notes().await, 2);
}

/// A press whose caller goes away while it waits for its turn is not made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_that_waits_goes_with_its_caller() {
    let b = Behind::new().await;
    let first = b.held((PERSON, note("One."), false)).await;
    let (mut stream, body) = b.r.begun(&press(20).with(top())).await;
    stream.write_all(body.as_bytes()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(stream);
    tokio::time::sleep(Duration::from_millis(300)).await;
    b.gate.0.open();
    assert_eq!(first.await.unwrap().0, 200);
    assert_eq!(b.notes().await, 1);
}

/// A press that is too long is told so at once, also behind another.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_too_long_does_not_wait_for_its_turn() {
    let b = Behind::new().await;
    let first = b.held((PERSON, top(), false)).await;
    let long = json!({"kind": "hold", "reason": "w".repeat(BODY_MAX)});
    for program in [true, false] {
        let told = b.press((PERSON, long.clone(), program));
        let (status, v) = tokio::time::timeout(SOON, told).await.unwrap().unwrap();
        assert_eq!(status, 413, "{v}");
    }
    b.gate.0.open();
    assert_eq!(first.await.unwrap().0, 200);
}

/// `p` as the Interface's own client sends it for the person of `handle`.
async fn by_the_client(i: &Inside, handle: &str, p: &Press) -> Result<Bytes, PressError> {
    let mut call = Call::none().person(PersonHandle::new(handle));
    if let Some(window) = p.window {
        call = call.window(window);
    }
    let body = Bytes::from(p.text());
    let made = async {
        match p.n {
            18 => i.press_milestone(FACTORY, body, &call).await,
            20 => i.act_on_ticket(FACTORY, 9, body, &call).await,
            21 => i.say(FACTORY, body, &call).await,
            22 => i.press_wait(FACTORY, body, &call).await,
            23 => i.move_queue(FACTORY, body, &call).await,
            24 => i.take_control(FACTORY, &call).await,
            n => panic!("no press {n}"),
        }
    };
    tokio::time::timeout(SOON, made).await.unwrap()
}

/// The pinned client reads each of these answers as what it is: a press that
/// was done, one that was refused with its sentence, one whose person is signed
/// out, and one that never reached the workshop.
#[tokio::test]
async fn the_pinned_client_reads_what_a_press_was_answered() {
    let r = rig().await;
    let i = Inside::new(&r.w.socket);
    let before = r.all();
    for p in presses() {
        let e = by_the_client(&i, "made-up", &p).await.unwrap_err();
        assert!(matches!(e, PressError::SignedOut(_)), "{}: {e}", p.n);
    }
    for n in [21, 22, 23, 24] {
        let got = by_the_client(&i, r.handle(READER), &press(n)).await;
        let Err(PressError::Refused(a)) = got else {
            panic!("{n}: {got:?}");
        };
        assert_eq!(a.status(), 403, "{n}");
        assert_eq!(a.title(), Some(workshop::web::NOT_AN_OPERATOR), "{n}");
        assert!(a.shown().is_some(), "{n}");
    }
    let mut p = press(23);
    p.window = Some(OTHER);
    let got = by_the_client(&i, r.handle(PERSON), &p).await;
    let Err(PressError::Refused(a)) = got else {
        panic!("{got:?}");
    };
    assert_eq!(a.status(), 423);
    let title = format!("{} has control of this chat.", a.holder().unwrap());
    assert_eq!(a.title(), Some(title.as_str()));
    let nobody = Inside::new(r.w.socket.with_file_name("no.sock"));
    let e = by_the_client(&nobody, r.handle(PERSON), &press(18)).await;
    assert!(matches!(e, Err(PressError::NotReached { .. })), "{e:?}");
    assert_eq!(r.all(), before);
    for p in presses() {
        let got = by_the_client(&i, r.handle(PERSON), &p).await;
        let v: Value = serde_json::from_slice(&got.unwrap()).unwrap();
        assert!(v.is_object(), "{}: {v}", p.n);
    }
    let after = r.effects();
    for (n, change) in rig().await.effects() {
        assert_ne!(after[&n], change, "{n} did nothing");
    }
}

/// The pinned client takes a press that surely did nothing for refused, and
/// one that may have been done for not known, each with the workshop's words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pinned_client_keeps_not_done_and_not_known_apart() {
    let apply = Op::Tickets(TicketsOp::Apply);
    let r = rig_on(false, |site| {
        Arc::new(Faulty::new(site).on(apply, Fault::Timeout))
    })
    .await;
    let i = Inside::new(&r.w.socket);
    for body in [
        json!({"kind": "hold", "reason": "Wait."}),
        json!({"kind": "top"}),
    ] {
        let got = by_the_client(&i, r.handle(PERSON), &press(20).with(body)).await;
        let Err(PressError::Refused(a)) = got else {
            panic!("{got:?}");
        };
        assert_eq!(a.status(), 503);
        assert!(a.title().is_some());
    }

    let gate = Opened(Gate::new());
    let held = gate.0;
    let set = Op::Tickets(TicketsOp::SetTarget);
    let r = rig_on(false, |site| {
        Arc::new(Faulty::new(site).on(set, Fault::Held(held)))
    })
    .await;
    r.w.app.presses_wait(300);
    let i = Inside::new(&r.w.socket);
    let got = by_the_client(&i, r.handle(PERSON), &press(18)).await;
    let Err(PressError::NotKnown {
        answer: Some(a), ..
    }) = got
    else {
        panic!("{got:?}");
    };
    assert_eq!(a.status(), 504);
    assert!(a.title().unwrap().contains("not known"));
}

/// A press that takes longer than its call is kept for is not known, and is
/// done to its end behind it. A body that does not come presses nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_press_is_not_known_and_goes_on() {
    let gate = Opened(Gate::new());
    let held = gate.0;
    let set = Op::Tickets(TicketsOp::SetTarget);
    let r = rig_on(false, |site| {
        Arc::new(Faulty::new(site).on(set, Fault::Held(held)))
    })
    .await;
    r.w.app.presses_wait(300);
    let (mut stream, _) = r.begun(&press(18)).await;
    let mut got = String::new();
    let end = stream.read_to_string(&mut got);
    tokio::time::timeout(SOON, end).await.unwrap().unwrap();
    assert!(got.starts_with("HTTP/1.1 408 "), "{got}");
    let (status, v) = r.pressed(PERSON, &press(18)).await;
    assert_eq!(status, 504, "{v}");
    assert!(v["title"].as_str().unwrap().contains("not known"), "{v}");
    assert_eq!(r.targets(), 0);
    gate.0.open();
    let done = async {
        while r.targets() < 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(SOON, done).await.unwrap();
}

/// The body of a press has the time it has at the people's address: one on a
/// ticket, which may hold a long text, has more than the others.
#[tokio::test]
async fn a_long_text_has_more_time_to_come() {
    let r = rig().await;
    let (mut milestone, _) = r.begun(&press(18)).await;
    let (mut ticket, _) = r.begun(&press(20)).await;
    let mut got = String::new();
    let end = milestone.read_to_string(&mut got);
    let soon = Duration::from_secs(20);
    tokio::time::timeout(soon, end).await.unwrap().unwrap();
    assert!(got.starts_with("HTTP/1.1 408 "), "{got}");
    let still = tokio::time::timeout(Duration::from_secs(2), ticket.read_u8());
    assert!(still.await.is_err(), "it has more time");
}

/// A failure that surely wrote nothing says so, by a 503 with its sentence.
#[tokio::test]
async fn a_failure_before_the_first_write_says_that_nothing_was_done() {
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    let set = Op::Tickets(TicketsOp::SetTarget);
    let apply = Op::Tickets(TicketsOp::Apply);
    let read = Op::Board(BoardOp::WorkItem);
    for (p, op) in [
        (press(18), set),
        (hold.clone(), apply),
        (hold, read),
        (press(20).with(json!({"kind": "top"})), apply),
        (press(20), apply),
        (press(20), read),
    ] {
        let r = rig_on(false, |site| {
            Arc::new(Faulty::new(site).on(op, Fault::Timeout))
        })
        .await;
        let before = r.all();
        let (status, v) = r.pressed(PERSON, &p).await;
        assert_eq!(status, 503, "{p:?} {op:?}: {v}");
        assert!(!v["title"].as_str().unwrap().is_empty(), "{v}");
        assert_eq!(r.all(), before, "{p:?} {op:?}");
    }
    // Who may read the repository cannot be found out.
    let mut persons = None;
    let r = rig_on(false, |site| {
        let site = PersonSite::new(Arc::new(site));
        persons.insert(site).site()
    })
    .await;
    let persons = persons.unwrap();
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    persons.standing_fails(Some(Fault::Timeout.outcome()));
    let before = r.all();
    for p in [press(20), press(23)] {
        let (status, v) = r.pressed(PERSON, &p).await;
        assert_eq!(status, 503, "{}: {v}", p.n);
        assert!(!v["title"].as_str().unwrap().is_empty(), "{v}");
    }
    assert_eq!(r.all(), before);
}

/// Where the code host does not say who may read the repository, every press
/// is told so and does nothing, whatever was answered in the word's place.
#[tokio::test]
async fn a_press_in_doubt_of_its_reader_is_no_refusal_of_them() {
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    for o in [
        Fault::Timeout.outcome(),
        Outcome::Forbidden,
        Outcome::Conflict(Lost::Changed),
        Outcome::Refused(Refusal::Invalid),
        // Whose sign-in it is, is not found.
        Outcome::NotFound,
    ] {
        let mut persons = None;
        let r = rig_on(false, |site| {
            let site = PersonSite::new(Arc::new(site));
            persons.insert(site).site()
        })
        .await;
        let persons = persons.unwrap();
        match o {
            Outcome::NotFound => persons.me_fails(Some(o.clone())),
            _ => persons.facts_fail(Some(o.clone())),
        }
        let before = r.all();
        for p in presses().into_iter().chain([hold.clone()]) {
            let (status, v) = r.pressed(PERSON, &p).await;
            assert_eq!((status, kind(&v)), (503, "unsure"), "{o:?} {}: {v}", p.n);
            assert!(!v["title"].as_str().unwrap().is_empty(), "{v}");
        }
        assert_eq!(r.all(), before, "{o:?}");
    }
}

/// A press whose question of who may read the repository runs out of time did
/// nothing, and says so. A note for the logbook asks once more when its body
/// is here, since it may have been posted before.
#[tokio::test]
async fn a_press_that_waited_for_the_gate_alone_did_nothing() {
    for (p, questions) in [(press(20), 2), (press(23), 1)] {
        let mut persons = None;
        let r = rig_on(false, |site| {
            let site = PersonSite::new(Arc::new(site));
            persons.insert(site).site()
        })
        .await;
        let persons = persons.unwrap();
        let before = r.all();
        let hold = persons.hold();
        // The clock moves by this test alone while the question waits.
        tokio::time::pause();
        let over = async {
            let began = std::time::Instant::now();
            while persons.facts_asked() == 0 {
                assert!(began.elapsed() < SOON, "{}: nothing asked", p.n);
                tokio::task::yield_now().await;
            }
            // Each question's own end, long before the press's, and then the
            // second at which a press in doubt is told so, with one more for what
            // the clock rounds.
            for seconds in [31, 2].repeat(questions) {
                tokio::time::advance(Duration::from_secs(seconds)).await;
                // The next one waits behind the first, which is still held.
                let began = std::time::Instant::now();
                while began.elapsed() < Duration::from_millis(200) {
                    tokio::task::yield_now().await;
                }
            }
        };
        let ((status, v), ()) = tokio::join!(r.press_of(&p), over);
        assert_eq!(status, 503, "{}: {v}", p.n);
        let title = "What your account may do could not be checked. Try again in a moment.";
        assert_eq!(
            (kind(&v), &v["title"]),
            ("unsure", &json!(title)),
            "{}",
            p.n
        );
        drop(hold);
        tokio::time::resume();
        assert_eq!(r.all(), before, "{}", p.n);
        // It was no refusal of the person: their sign-in stands, and the next
        // press asks anew.
        let (status, v) = r.press_of(&p).await;
        assert_eq!(status, 200, "{}: {v}", p.n);
    }
}

/// Where it cannot be found out who may read the repository, both doors refuse
/// every press with the same sentence, and nothing is done. Each has its own
/// status for it, the same where the code host refuses the person.
#[tokio::test]
async fn both_doors_refuse_every_press_in_doubt() {
    let (r, persons) = rig_of_readers().await;
    let before = r.all();
    for o in [Fault::Timeout.outcome(), Outcome::Forbidden] {
        persons.facts_fail(Some(o));
        for p in presses() {
            let (inside, of_the_socket) = r.by(false, &p).await;
            let (web, of_the_web) = r.by(true, &p).await;
            assert_eq!((inside, web), (503, 502), "{p:?}: {of_the_web}");
            assert_eq!(kind(&of_the_socket), "unsure", "{p:?}");
            assert_eq!(of_the_socket["title"], of_the_web["title"], "{p:?}");
        }
    }
    assert_eq!(r.all(), before);
}

/// The key of [`press`]'s note as the workshop keeps it.
async fn key_of_the_note() -> String {
    let r = rig().await;
    assert_eq!(r.pressed(PERSON, &press(20)).await.0, 200);
    let db = rusqlite::Connection::open(r.w.socket.with_file_name("chat.db")).unwrap();
    let sql = "SELECT key FROM comment_keys";
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// A note sent again under its key, while the first may be on its way, is told
/// so where it is not found out who may read the repository. Another note of the
/// person, the same one of somebody else, and one by who may not read it are
/// told what they were.
#[tokio::test]
async fn a_note_sent_again_in_doubt_is_told_that_the_first_is_on_its_way() {
    let key = key_of_the_note().await;
    let mut persons = None;
    let r = rig_on(false, |site| {
        let site = PersonSite::new(Arc::new(site));
        persons.insert(site).site()
    })
    .await;
    let persons = persons.unwrap();
    let claimed = r.w.store.claim(FACTORY, 9, FIRST, &key, net::now(), false);
    claimed.unwrap();
    let before = r.all();
    let other = press(20).with(json!({"kind": "log", "text": "Another.", "key": "log-1"}));
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    let (status, v) = r.pressed(PERSON, &press(20)).await;
    let title = v["title"].as_str().unwrap();
    assert_eq!(status, 502, "{v}");
    assert!(title.contains("still on its way"), "{v}");
    for (login, p) in [(PERSON, &other), (READER, &press(20))] {
        let (status, v) = r.pressed(login, p).await;
        assert_eq!((status, kind(&v)), (503, "unsure"), "{login}: {v}");
    }
    // The page at the people's address is told of the doubt.
    let (status, v) = r.on_the_web(PERSON, &press(20)).await;
    assert_eq!(status, 502, "{v}");
    assert!(!v.to_string().contains("still on its way"), "{v}");
    persons.hide(true);
    let (status, v) = r.pressed(PERSON, &press(20)).await;
    assert_eq!(status, 403, "{v}");
    assert!(!v.to_string().contains("still on its way"), "{v}");
    assert_eq!(r.all(), before);
}

/// A note that was posted before is told so in doubt, also while so many others of
/// the person wait that no more may. It waits for nobody then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_sent_again_in_doubt_is_told_that_it_is_posted() {
    let (r, persons) = rig_of_readers().await;
    let r = Arc::new(r);
    assert_eq!(r.pressed(PERSON, &press(20)).await.0, 200);
    let before = r.world.wrote().len();
    r.w.app.rights_run_out();
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    let mut others = Vec::new();
    for full in [false, true] {
        let mut held = Some(persons.hold());
        if full {
            for _ in 0..16 {
                let r = Arc::clone(&r);
                others.push(tokio::spawn(
                    async move { r.pressed(PERSON, &press(23)).await },
                ));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let again = {
            let r = Arc::clone(&r);
            tokio::spawn(async move { r.pressed(PERSON, &press(20)).await })
        };
        let began = std::time::Instant::now();
        if !full {
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!again.is_finished(), "it waits for the right");
            held.take();
        }
        let (status, v) = again.await.unwrap();
        assert_eq!(status, 502, "{full}: {v}");
        let title = v["title"].as_str().unwrap();
        assert!(title.starts_with("The comment is posted"), "{full}: {v}");
        if full {
            assert!(began.elapsed() < Duration::from_millis(900));
            assert!(others.iter().all(|one| !one.is_finished()));
        }
    }
    for one in others {
        assert_eq!(one.await.unwrap().0, 503);
    }
    assert_eq!(r.world.wrote().len(), before);
}

/// A note without a key says in doubt that it is not known, while the same one of
/// its person is on its way. Another one was not made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_in_doubt_beside_the_same_one_is_not_known() {
    let without_key = |text: &str| json!({"kind": "log", "text": text});
    let (b, persons) = Behind::of_persons().await;
    let first = b.held((PERSON, without_key("One."), true)).await;
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    b.r.w.app.rights_run_out();
    for (text, status, says) in [("One.", 502, "not known"), ("Two.", 503, "not be checked")] {
        let (got, v) = b.press((PERSON, without_key(text), true)).await.unwrap();
        assert_eq!(got, status, "{text}: {v}");
        assert!(v["title"].as_str().unwrap().contains(says), "{text}: {v}");
    }
    persons.facts_fail(None);
    b.gate.0.open();
    assert_eq!(first.await.unwrap().0, 200);
    assert_eq!(b.notes().await, 1);
}

/// In doubt a key is only looked at: a free one stays free however often it is
/// sent, and one whose first press is too old to be on its way is free as well.
/// Without the doubt each note is made, once.
#[tokio::test]
async fn a_key_sent_in_doubt_is_free_after_it() {
    let past = net::now() - ticket_chat::PENDING_STALE;
    for aged in [false, true] {
        let key = key_of_the_note().await;
        let mut persons = None;
        let r = rig_on(false, |site| {
            let site = PersonSite::new(Arc::new(site));
            persons.insert(site).site()
        })
        .await;
        let persons = persons.unwrap();
        if aged {
            let claimed = r.w.store.claim(FACTORY, 9, FIRST, &key, past, false);
            claimed.unwrap();
        }
        persons.facts_fail(Some(Fault::Timeout.outcome()));
        for _ in 0..2 {
            let (status, v) = r.pressed(PERSON, &press(20)).await;
            assert_eq!((status, kind(&v)), (503, "unsure"), "{aged}: {v}");
        }
        persons.facts_fail(None);
        let wrote = r.world.wrote().len();
        for _ in 0..2 {
            let (status, v) = r.pressed(PERSON, &press(20)).await;
            assert_eq!(status, 200, "{aged}: {v}");
            assert_eq!(r.world.wrote().len(), wrote + 1, "{aged}");
        }
    }
}

/// A hold that may be written, whole or in part, is told as one that is not
/// known, by the press that wrote and by the one that finishes it. Once the
/// ticket was read and has no note of it, nothing was done.
#[tokio::test]
async fn a_hold_that_may_be_written_is_never_told_as_not_done() {
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    let apply = Op::Tickets(TicketsOp::Apply);
    let ready = |r: &Rig| {
        // The code host's clock is ours, as a press's time is read against it.
        r.world.set_now(tehas_ports::At::new(net::now()));
        let mark = queue::ticket::mark_of("tehas:ready");
        let world = r.world.clone();
        world.ticket(9, |t| t.title("Issue 9").author(PERSON).mark(mark));
    };
    // The code host does not say whether it took the note, and nothing of
    // what is left is taken after it.
    for (applied, then) in [(true, 502), (false, 503)] {
        let r = rig_on(false, |site| {
            let site = Faulty::new(site).on(apply, Fault::TimeoutMaybe { applied });
            Arc::new(site.times(1).on(apply, Fault::Timeout).after(1))
        })
        .await;
        ready(&r);
        let (status, v) = r.pressed(PERSON, &hold).await;
        assert_eq!(status, 502, "{applied}: {v}");
        let wrote = r.world.wrote().len();
        assert_eq!(wrote > 0, applied);
        let (status, v) = r.pressed(PERSON, &hold).await;
        assert_eq!(status, then, "{applied}, again: {v}");
        assert_eq!(r.world.wrote().len(), wrote, "{applied}");
    }
    // It takes the note, and not the change of the marks.
    let r = rig().await;
    ready(&r);
    let world = r.world.clone();
    world.with_account(PERSON, AccountKind::Person, Standing::Read);
    for again in [false, true] {
        let (status, v) = r.pressed(PERSON, &hold).await;
        assert_eq!(status, 502, "{again}: {v}");
        assert_eq!(r.world.wrote().len(), 1, "{again}");
    }
}

/// A factory whose planning question waits, and whose answer command ends as
/// `how` says.
struct Floors(fn() -> Result<AnswerOutcome, AnswerFault>);

impl Floor for Floors {
    fn status<'a>(&'a self, _: &'a str, _: Place) -> Fut<'a, factory_api::Status> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn history<'a>(&'a self, _: &'a str, _: u64, _: Place) -> Fut<'a, factory_api::History> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn skills<'a>(
        &'a self,
        _: &'a str,
        _: factory_api::ChatHost,
        _: Place,
    ) -> Fut<'a, factory_api::PluginSkills> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn question<'a>(&'a self, _: &'a str, n: u64, _: Place) -> Fut<'a, QuestionOutcome> {
        Box::pin(async move {
            let sample = include_str!("../../../../vendor/tehas/api/question.plan.json");
            let mut asked: Value = serde_json::from_str(sample).unwrap();
            asked["issue"] = n.into();
            let printed = factory_api::factory::Output {
                status: Some(0),
                stdout: asked.to_string().into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            };
            QuestionOutcome::read(n, &printed)
        })
    }

    fn answer<'a>(&'a self, _: &'a str, _: &'a AnswerAsk, _: Place) -> Answering<'a> {
        let how = self.0;
        Box::pin(async move { how() })
    }
}

/// An answer to a question whose command says nothing that reads may be kept,
/// and one that ended in a panic too: neither is said to be undone.
#[tokio::test]
async fn an_answer_that_may_be_kept_is_not_known() {
    let failed: fn() -> _ = || Err(AnswerFault::Failed("made up".to_owned()));
    let store: fn() -> _ = || Ok(AnswerOutcome::StoreFailed);
    for (how, status, says) in [
        (failed, 502, ticket_chat::MAYBE_KEPT),
        (
            || panic!("made up"),
            502,
            "It is not known whether this was done. Look before you press again.",
        ),
        (store, 503, ticket_chat::NOT_KEPT),
    ] {
        let r = rig().await;
        r.w.app.board().answer_read(FACTORY, true);
        r.w.app.keep_floor(Arc::new(Floors(how)), Arc::default());
        let asks = tehas_ports::Mark::State(tehas_ports::State::Question);
        r.world
            .clone()
            .ticket(9, |t| t.title("Issue 9").author(PERSON).mark(asks));
        let answer = json!({"issue": 9, "choice": "update", "by": PERSON});
        let (got, v) = r.pressed(PERSON, &press(20).with(answer)).await;
        assert_eq!((got, v["title"].as_str()), (status, Some(says)), "{v}");
    }
}

/// What was done and cannot be shown after it is never a refusal, which the
/// program reads as "nothing was done".
#[tokio::test]
async fn a_press_that_is_done_and_not_shown_is_no_refusal() {
    // The ticket is read for the press, and not after it.
    let read = Op::Board(BoardOp::WorkItem);
    let hold = press(20).with(json!({"kind": "hold", "reason": "Wait."}));
    for (p, says) in [(hold, "The press is done"), (press(20), "is posted")] {
        let r = rig_on(false, |site| {
            Arc::new(Faulty::new(site).on(read, Fault::Timeout).after(1))
        })
        .await;
        let before = r.world.wrote().len();
        let (status, v) = r.pressed(PERSON, &p).await;
        assert_eq!(status, 502, "{p:?}: {v}");
        assert!(v["title"].as_str().unwrap().contains(says), "{v}");
        assert!(r.world.wrote().len() > before, "{p:?}");
    }

    // The comment is posted under its key by the workshop before this one,
    // which knows of nobody yet whether they may read the repository, and
    // cannot find it out.
    let r = rig().await;
    assert_eq!(r.pressed(PERSON, &press(20)).await.0, 200);
    let db = rusqlite::Connection::open(r.w.socket.with_file_name("chat.db")).unwrap();
    let sql = "SELECT key FROM comment_keys";
    let key: String = db.query_row(sql, [], |row| row.get(0)).unwrap();
    let mut persons = None;
    let r = rig_on(false, |site| {
        let site = PersonSite::new(Arc::new(site));
        persons.insert(site).site()
    })
    .await;
    let (store, now) = (&r.w.store, net::now());
    store.claim(FACTORY, 9, FIRST, &key, now, false).unwrap();
    store
        .record(FACTORY, 9, FIRST, &key, "https://code.example/9")
        .unwrap();
    let persons = persons.unwrap();
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    persons.standing_fails(Some(Fault::Timeout.outcome()));
    let before = r.all();
    let (status, v) = r.pressed(PERSON, &press(20)).await;
    assert_eq!(status, 502, "{v}");
    assert_eq!(r.all(), before);

    // The order is kept, and does not read once the chat has its line.
    let r = rig().await;
    let before = r.lines().len();
    let db = rusqlite::Connection::open(r.w.socket.with_file_name("chat.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER unread AFTER INSERT ON lines BEGIN \
         UPDATE kv SET value = '{' WHERE key LIKE '%order%'; END;",
    )
    .unwrap();
    let (status, v) = r.pressed(PERSON, &press(23)).await;
    let says = "The move is kept, but the queue could not be shown again.";
    assert_eq!((status, v["title"].as_str()), (502, Some(says)), "{v}");
    assert_eq!(r.lines().len(), before + 1);
}

/// The code host takes the person's token no more. Before the first write the
/// press is a refusal that ends the sign-in; after it, it is not known how much
/// was done, the sign-in ends all the same, and the next call says so.
#[tokio::test]
async fn a_token_the_code_host_refuses_ends_the_sign_in() {
    for (after, status, made) in [(0, 401, 0), (1, 502, 1)] {
        let set = Op::Tickets(TicketsOp::SetTarget);
        let r = rig_on(false, |site| {
            Arc::new(Faulty::new(site).on(set, Fault::SignedOut).after(after))
        })
        .await;
        let got = r.pressed(PERSON, &press(18)).await;
        assert_eq!(got.0, status, "{got:?}");
        assert_eq!(kind(&got.1) == "signed-out", status == 401, "{got:?}");
        assert_eq!(r.targets(), made);
        let next = r.pressed(PERSON, &press(21)).await;
        assert_eq!((next.0, kind(&next.1)), (401, "signed-out"), "{next:?}");
        // The person's sign-in on the web is another one.
        assert_eq!(r.on_the_web(PERSON, &press(21)).await.0, 200);
    }
    for n in [18, 20, 23] {
        let r = rig().await;
        r.world.sign_out(&PersonKey::new(&r.key));
        let before = r.all();
        let got = r.pressed(PERSON, &press(n)).await;
        assert_eq!((got.0, kind(&got.1)), (401, "signed-out"), "{n}: {got:?}");
        assert_eq!(r.all(), before, "{n}");
        assert!(
            r.w.app
                .people()
                .person(r.handle(PERSON), Moment::now())
                .is_none(),
            "{n}"
        );
    }
}

/// A message sent again under its key is said once.
#[tokio::test]
async fn a_word_under_one_key_is_said_once() {
    let r = rig().await;
    for _ in 0..2 {
        let got = r.pressed(PERSON, &press(21)).await;
        assert_eq!(got, (200, json!({"ok": true})));
    }
    let said = r.lines().into_iter().filter(|l| l.1 == WORD).count();
    assert_eq!(said, 1);
    assert_eq!(r.w.agent.got(), [Input::Admin(WORD.into())]);
}

/// The program names the version of a release that its page showed, and what
/// is released is that one.
#[tokio::test]
async fn a_release_names_the_version_the_page_showed() {
    let r = rig_on(true, |site| Arc::new(site)).await;
    let before = r.all();
    for (body, status, says) in [
        (json!({"action": "patch"}), 400, "which version"),
        (json!({"action": "release"}), 400, "which version"),
        (
            json!({"action": "release", "version": null}),
            400,
            "which version",
        ),
        (
            json!({"action": "release", "version": "0.11.0"}),
            409,
            "The page showed 0.11.0, but the next release is 0.10.0.",
        ),
    ] {
        let (got, v) = r.pressed(PERSON, &press(18).with(body.clone())).await;
        assert_eq!(got, status, "{body}: {v}");
        assert!(v["title"].as_str().unwrap().contains(says), "{body}: {v}");
    }
    // A text that is no version is not said back.
    for made_up in ["<b>soon</b>", "0.10", ""] {
        let body = json!({"action": "release", "version": made_up});
        let (status, v) = r.pressed(PERSON, &press(18).with(body)).await;
        assert_eq!(status, 409, "{made_up:?}: {v}");
        let says = "The page showed another version, but the next release is 0.10.0. \
                    Load the page again.";
        assert_eq!(v["title"], says, "{made_up:?}");
    }
    assert_eq!(r.all(), before);
    let release = json!({"action": "release", "version": "0.10.0"});
    let (status, v) = r.pressed(PERSON, &press(18).with(release)).await;
    assert_eq!(status, 200, "{v}");
}

/// The code host refuses the app of one factory, or does not let it read a
/// person's standing, and the person's own sign-in is good: what they may do
/// there is not found out, and no press is done. They stay signed in, on the
/// web and by their handle, press at another factory, and at this one again
/// once its app is answered.
#[tokio::test]
async fn a_factory_whose_app_is_refused_signs_nobody_out() {
    const SECOND: &str = "acme-api";
    for o in [Outcome::SignedOut, Outcome::Forbidden] {
        let mut persons = None;
        let r = rig_with(PERSON, false, &[FACTORY, SECOND], |site| {
            let site = PersonSite::new(Arc::new(site));
            persons.insert(site).site()
        })
        .await;
        let persons = persons.unwrap();
        persons.standing_fails(Some(o.clone()));
        let before = r.all();
        for p in presses() {
            for web in [true, false] {
                let (status, v) = r.by(web, &p).await;
                let title = v["title"].as_str().unwrap_or_default();
                assert_eq!(
                    status,
                    if web { 502 } else { 503 },
                    "{o:?} {web} {p:?}: {v}"
                );
                assert!(!title.contains("ign in"), "{o:?} {web} {p:?}: {title}");
            }
        }
        assert_eq!(r.all(), before, "{o:?}");
        let cookie = &r.people[PERSON].1;
        assert!(r.auth.person(Some(cookie), net::now()).is_some(), "{o:?}");
        let mut there = press(20);
        there.web.1 = there.web.1.replace(FACTORY, SECOND);
        let (status, v) = r.on_the_web(PERSON, &there).await;
        assert_eq!(status, 200, "{o:?}: {v}");
        let who = [("x-industry-person", r.handle(PERSON))];
        let there = press(20).with(json!({"kind": "log", "text": "Another.", "key": "log-2"}));
        let (status, v) = r.sent_to(SECOND, there.path, &who, there.text()).await;
        assert_eq!(status, 200, "{o:?}: {v}");
        persons.standing_fails(None);
        for web in [true, false] {
            let (status, v) = r.by(web, &press(24)).await;
            assert_eq!(status, 200, "{o:?} {web}: {v}");
        }
    }
}

/// A close reads its ticket, and the one it duplicates, as the factory's app.
/// When the code host refuses the app at either, the sentence is of the
/// factory's sign-in and asks nobody to sign in again; the next press is read,
/// and says that there is no such ticket.
#[tokio::test]
async fn a_close_whose_app_is_refused_names_the_factorys_sign_in() {
    let its_own = Op::Board(BoardOp::WorkItem);
    let the_other = Op::Tickets(TicketsOp::WhatIs);
    let close = json!({"kind": "close", "reason": "duplicate", "of": 10});
    for read in [its_own, the_other] {
        for web in [true, false] {
            let r = rig_on(false, |site| {
                let site = Faulty::new(site).on(read, Fault::SignedOut);
                Arc::new(site.times(1))
            })
            .await;
            let close = press(20).with(close.clone());
            let (status, v) = r.by(web, &close).await;
            assert!([502, 503].contains(&status), "{read:?} {web}: {v}");
            let title = v["title"].as_str().unwrap_or_default();
            let says = "does not take the factory's own sign-in. Look again in a minute.";
            assert!(title.ends_with(says), "{read:?} {web}: {title}");
            let (status, v) = r.by(web, &close).await;
            assert_eq!(status, 409, "{read:?} {web}: {v}");
            assert_eq!(v["title"], "There is no ticket #10 here.");
        }
    }
}

/// A press asks for the person before its body and again after it. When the
/// code host refuses the second question, it is the one that counts: a sign-in
/// that opened while the body came was there and ends, and one that opened once
/// it was asked stays.
#[tokio::test]
async fn a_refusal_after_a_late_body_counts_from_the_question_after_it() {
    for web in [true, false] {
        for p in presses().into_iter().filter(|p| p.n != 24) {
            let (r, persons) = rig_of_readers().await;
            let own = r.people[PERSON].clone();
            let opens = {
                let (auth, people) = (Arc::clone(&r.auth), r.w.app.people());
                move || {
                    let person = account(PERSON, FIRST.account);
                    match web {
                        true => {
                            let id = auth.session_for(person, net::now()).unwrap();
                            format!("industry_session={id}")
                        }
                        false => {
                            let handle = people.open(person, Moment::now()).unwrap();
                            handle.expose().to_owned()
                        }
                    }
                }
            };
            let older = opens();
            let (tell, told) = std::sync::mpsc::channel();
            let meanwhile = || {
                r.w.app.rights_run_out();
                tell.send(opens()).unwrap();
                let (tell, opens, persons_too) = (tell.clone(), opens.clone(), persons.clone());
                persons.when_asked(move || {
                    persons_too.facts_fail(Some(Outcome::SignedOut));
                    tell.send(opens()).unwrap();
                });
            };
            let body = p.text();
            let (status, said) = if web {
                let origin = format!("http://{}", p.web.0);
                let mut headers = vec![("cookie", &*own.1), ("origin", &origin)];
                headers.extend(p.window.map(|w| ("x-viewer", w)));
                let stream = TcpStream::connect(r.w.addr).await.unwrap();
                post_late(stream, (p.web.0, &p.web.1), &headers, &body, meanwhile).await
            } else {
                let mut headers = vec![("x-industry-person", &*own.0)];
                headers.extend(p.window.map(|w| ("x-industry-viewer", w)));
                let path = format!("/v1/f/{FACTORY}/{}", p.path);
                let stream = UnixStream::connect(&r.w.socket).await.unwrap();
                post_late(stream, ("ui.sock", &path), &headers, &body, meanwhile).await
            };
            assert_eq!(status, 401, "{web} {p:?}: {said}");
            let lives = |s: &str| match web {
                true => r.auth.person(Some(s), net::now()).is_some(),
                false => r.w.app.people().person(s, Moment::now()).is_some(),
            };
            let own = if web { own.1 } else { own.0 };
            let (between, newer) = (told.recv().unwrap(), told.recv().unwrap());
            let all = [&own, &older, &between, &newer].map(|s| lives(s));
            assert_eq!(all, [false, false, false, true], "{web} {p:?}");
        }
    }
}

/// What a test does once, at a moment the workshop comes to.
type Once = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// The same of what a press on the milestones asks for itself, once the person
/// may read the repository: a sign-in that opened while it asks stays.
#[tokio::test]
async fn a_refused_press_on_the_milestones_spares_the_sign_in_after_it() {
    for web in [true, false] {
        // What runs when the press first writes as the person.
        let asked = Once::default();
        let once = Arc::clone(&asked);
        let r = rig_on(false, |site| {
            let set = Op::Tickets(TicketsOp::SetTarget);
            let site = Faulty::new(site).on(set, Fault::SignedOut);
            let hooks = Hooks {
                ticket_writes: Some(Arc::new(move |site: &dyn Site, by, c| {
                    let once = once.lock().unwrap().take();
                    if let Some(f) = once {
                        f();
                    }
                    site.ticket_writes(by, c)
                })),
                until: Some(Arc::new(|pass, _until| Arc::new(pass.clone()))),
                ..Hooks::default()
            };
            Arc::new(PassSite::with(Arc::new(site), hooks))
        })
        .await;
        let opens = {
            let (auth, people) = (Arc::clone(&r.auth), r.w.app.people());
            move || {
                let person = account(PERSON, FIRST.account);
                if web {
                    let id = auth.session_for(person, net::now()).unwrap();
                    return format!("industry_session={id}");
                }
                let handle = people.open(person, Moment::now()).unwrap();
                handle.expose().to_owned()
            }
        };
        let older = opens();
        let (tell, told) = std::sync::mpsc::channel();
        *asked.lock().unwrap() = Some(Box::new(move || tell.send(opens()).unwrap()));
        let (status, said) = r.by(web, &press(18)).await;
        assert_eq!(status, 401, "{web}: {said}");
        let lives = |s: &str| match web {
            true => r.auth.person(Some(s), net::now()).is_some(),
            false => r.w.app.people().person(s, Moment::now()).is_some(),
        };
        let own = &r.people[PERSON];
        let own = if web { &own.1 } else { &own.0 };
        let newer = told.try_recv().expect("it wrote as the person");
        let all = [own, &older, &newer].map(|s| lives(s));
        assert_eq!(all, [false, false, true], "{web}");
    }
}
