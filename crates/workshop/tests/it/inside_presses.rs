//! What a person presses on a page of the Interface's program, 18 and 20 to
//! 24 on its socket (`src/inside/presses.rs`): each press does what its own
//! path says and nothing else, is answered as at the people's address, and
//! one that is refused did nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use factory_api::factory::{AnswerAsk, AnswerOutcome, QuestionOutcome};
use http_body_util::{BodyExt, Full};
use interface_inside::{Call, Inside, PersonHandle, PressError};
use serde_json::{Value, json};
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Gate, Op, TicketsOp, World};
use tehas_ports::{AccountKind, PersonKey, Site, Standing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};
use workshop::Moment;
use workshop::web::BODY_MAX;
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::{Input, Keep, Kind};
use workshop_sync::ticket_chat::{self, Fut, Setup};
use workshop_sync::{AnswerFault, Answering, Floor, Known};

use crate::inside::{Workshop, own_uid};
use crate::inside_public::send;
use crate::ports_fake::PersonSite;
use crate::support::{FACTORY, LANDING, REPO, item};
use crate::web::{managed, milestones_world, report};

const CHAT: &str = "chat.example.org";
/// Writes to the repository, and is an operator of the factory.
const PERSON: &str = "person-1";
/// Reads the repository and is no operator.
const READER: &str = "person-2";
/// The window that has control when a test starts, and another.
const WINDOW: &str = "w0123456789abcdef01234567";
const OTHER: &str = "wother";
/// Longer than any of these waits takes when all is well.
const SOON: Duration = Duration::from_secs(10);
const NOTE: &str = "A note for the logbook.";
const WORD: &str = "Take 9 first.";

struct Rig {
    w: Workshop,
    world: World,
    /// The sign-in of each person: its handle, and its cookie on the web.
    people: BTreeMap<&'static str, (String, String)>,
    /// What the code host knows [`PERSON`]'s sign-in by handle by.
    key: String,
}

/// One press: its number, its path on the socket below the factory's, its
/// host and path on the web, its body and its window.
#[derive(Clone, Debug)]
struct Press {
    n: u8,
    path: &'static str,
    web: (&'static str, String),
    body: Value,
    window: Option<&'static str>,
}

/// One good press of each call.
fn presses() -> [Press; 6] {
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
    fn text(&self) -> String {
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

async fn rig() -> Rig {
    rig_on(false, |site| Arc::new(site)).await
}

/// A workshop with something for each press to change, whose sites `on` makes
/// of the world's, and whose factory `releases` or not.
async fn rig_on(releases: bool, on: impl FnOnce(FakeSite) -> Arc<dyn Site>) -> Rig {
    rig_of(PERSON, releases, on).await
}

/// The same with `who` in [`PERSON`]'s place.
async fn rig_of(
    who: &'static str,
    releases: bool,
    on: impl FnOnce(FakeSite) -> Arc<dyn Site>,
) -> Rig {
    let w = Workshop::bare_of(own_uid(), &[FACTORY]).await;
    let mut view = queue::View::default();
    for issue in [9, 10] {
        view.loose
            .insert(issue, item(issue, queue::State::CanStart));
    }
    w.app.synced(FACTORY, view, vec![9, 10]).await.unwrap();
    w.app.set_known(Known {
        factories: BTreeSet::from([FACTORY.to_owned()]),
        repos: BTreeMap::from([(FACTORY.to_owned(), REPO.to_owned())]),
        endpoints: Vec::new(),
    });
    let auth = Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    }));
    w.app.sign_in_with(Arc::clone(&auth));
    let person = |login: &str| Person::new(login.to_owned(), "made-up".into());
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
        let cookie = format!("industry_session={id}");
        people.insert(login, (handle.expose().to_owned(), cookie));
    }
    w.app.keep_milestones(
        vec![managed(releases)],
        BTreeMap::from([(FACTORY.to_owned(), sites)]),
    );
    w.app.keep_tickets(
        vec![Setup {
            factory: FACTORY.into(),
            repo: REPO.into(),
            tickets: settings::Tickets::Managed,
            markers: [who.to_owned()].into(),
            machine: Default::default(),
        }],
        BTreeMap::from([(FACTORY.to_owned(), site.unwrap())]),
    );
    let mut held = w.store.waits(FACTORY).unwrap();
    held.record(workshop_sessions::waits_of(report(), net::now()));
    w.store.set_waits(FACTORY, &held).unwrap();
    let r = Rig {
        w,
        world,
        people,
        key,
    };
    let mut first = press(24);
    first.window = Some(WINDOW);
    assert_eq!(r.on_the_web(who, &first).await.0, 200);
    r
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
    fn handle(&self, login: &str) -> &str {
        &self.people[login].0
    }

    /// `body` for `path` below the factory's, with these headers alone.
    async fn sent(&self, path: &str, headers: &[(&str, &str)], body: String) -> Answer {
        let stream = UnixStream::connect(&self.w.socket).await.unwrap();
        let path = format!("/v1/f/{FACTORY}/{path}");
        let body = Full::new(Bytes::from(body));
        let call = send(stream, ("POST", "ui.sock", &path), headers, body);
        answer(tokio::time::timeout(SOON, call).await.unwrap()).await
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

/// A press on the milestones needs the right to read the repository, though
/// its answer shows nothing of it.
#[tokio::test]
async fn a_press_on_the_milestones_is_for_who_may_read_the_repository() {
    let mut persons = None;
    let r = rig_on(false, |site| {
        let site = PersonSite::new(Arc::new(site));
        persons.insert(site).site()
    })
    .await;
    persons.unwrap().hide(true);
    let before = r.all();
    let (status, v) = r.pressed(PERSON, &press(18)).await;
    assert_eq!(status, 403, "{v}");
    assert_eq!(v["title"], workshop_sync::obeya::NOT_A_READER);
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

/// A sign-in that ends while the body is on its way presses nothing.
#[tokio::test]
async fn a_sign_in_that_ends_meanwhile_presses_nothing() {
    for p in presses() {
        let r = rig().await;
        let before = r.all();
        let (mut stream, body) = r.begun(&p).await;
        // The head is read, and who it names looked up.
        tokio::time::sleep(Duration::from_millis(300)).await;
        r.w.app.people().end(r.handle(PERSON));
        stream.write_all(body.as_bytes()).await.unwrap();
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
/// the same press, which it is shown nothing of.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_whose_right_ends_while_it_waits_is_not_made() {
    let ends = [
        (tehas_ports::Outcome::NotFound, 403, "not-a-reader"),
        (Fault::SignedOut.outcome(), 401, "signed-out"),
        (Fault::Timeout.outcome(), 503, "unavailable"),
    ];
    for (fault, status, says) in ends {
        for first in [(READER, note("One."), false), (PERSON, top(), false)] {
            let equal = first.0 == PERSON;
            let (b, persons) = Behind::of_persons().await;
            let [_, (got, v)] = b
                .meanwhile(first, (PERSON, top(), true), || {
                    persons.facts_fail(Some(fault.clone()));
                    b.r.w.app.forget_who_may();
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
    b.r.w.app.presses_wait(1500);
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

/// A factory whose planning question waits, and whose answer command ends as
/// `how` says.
struct Floors(fn() -> Result<AnswerOutcome, AnswerFault>);

impl Floor for Floors {
    fn status<'a>(&'a self, _: &'a str) -> Fut<'a, factory_api::Status> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn history<'a>(&'a self, _: &'a str, _: u64) -> Fut<'a, factory_api::History> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn skills<'a>(
        &'a self,
        _: &'a str,
        _: factory_api::ChatHost,
    ) -> Fut<'a, factory_api::PluginSkills> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn question<'a>(&'a self, _: &'a str, n: u64) -> Fut<'a, QuestionOutcome> {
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

    fn answer<'a>(&'a self, _: &'a str, _: &'a AnswerAsk) -> Answering<'a> {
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
        r.w.app.keep_floor(Arc::new(Floors(how)));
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
    store.claim(FACTORY, 9, PERSON, &key, now, false).unwrap();
    store
        .record(FACTORY, 9, PERSON, &key, "https://code.example/9")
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
            "The page showed 0.11.0, but 0.10.0 waits to be released.",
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
        let says = "The page showed another version, but 0.10.0 waits to be released. \
                    Load the page again.";
        assert_eq!(v["title"], says, "{made_up:?}");
    }
    assert_eq!(r.all(), before);
    let release = json!({"action": "release", "version": "0.10.0"});
    let (status, v) = r.pressed(PERSON, &press(18).with(release)).await;
    assert_eq!(status, 200, "{v}");
}
