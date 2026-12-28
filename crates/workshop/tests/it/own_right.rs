//! Those who ask the same of a factory at the same time share one read
//! (docs/contract.md, "The reads of the factories have places"). Each of them is asked for
//! their own right to read the repository before that: whoever may not read it
//! is refused at once, and hears nothing of an answer that is there, or on
//! its way, for somebody else.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use factory_api::factory::{AnswerAsk, Output, QuestionOutcome};
use factory_api::{ChatHost, History, PluginSkills, Status};
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{AccountKind, Actor, Caller, Outcome, PersonKey, Scope, Site, Standing};
use tokio::net::{TcpStream, UnixStream};
use tokio::sync::watch;
use workshop::Moment;
use workshop::web::page_ask;
use workshop_auth::{Auth, Person, Sites, challenge};
use workshop_sync::obeya::{NOT_A_READER, ObeyaAccess};
use workshop_sync::ticket_chat::{Fut, Setup};
use workshop_sync::{Answering, Floor, GatePlace as Place, Known};

use crate::doors::send;
use crate::inside::{Workshop, own_uid};
use crate::inside_public::{KEY, VERIFIER};
use crate::obeya_routes::SKILLS;
use crate::ports_forward::{Hooks, PassSite};
use crate::route_snapshots::raw;
use crate::support::{
    FACTORY, LANDING, OBEYA, OBEYA_KEY, REPO, code_in, frame_path, item, obeya_keys,
};

const CHAT: &str = "chat.example.org";
/// Both may read the repository. Each asks about one ticket: one person has
/// not places enough at a factory for all that both are asked for.
const READER: &str = "person-1";
const OTHER_READER: &str = "person-3";
/// Signed in like them, and may not.
const STRANGER: &str = "person-2";
/// A running ticket, and one that waits for a person.
const RUNS: u64 = 9;
const ASKS: u64 = 10;
/// Longer than an answer takes that waits for no factory, and shorter than
/// the workshop waits for one.
const AT_ONCE: Duration = Duration::from_secs(4);
const SOON: Duration = Duration::from_secs(20);

/// Of the factory's answer about [`RUNS`], as a page has it.
const LINE: &str = "step 9 of 11";
const QUESTION: &str = include_str!("../../../../vendor/tehas/api/question.sample.json");

/// A factory that answers once it is let.
struct Held {
    open: watch::Sender<bool>,
    asked: AtomicUsize,
}

impl Held {
    async fn turn(&self, place: Place) {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let mut open = self.open.subscribe();
        open.wait_for(|open| *open).await.unwrap();
        drop(place);
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    /// Waits until the factory was asked `n` things.
    async fn is_asked(&self, n: usize) {
        let all = async {
            while self.asked() < n {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let came = tokio::time::timeout(AT_ONCE, all).await;
        assert!(came.is_ok(), "asked {} of {n}", self.asked());
    }
}

impl Floor for Held {
    fn status<'a>(&'a self, _: &'a str, place: Place) -> Fut<'a, Status> {
        Box::pin(async move {
            self.turn(place).await;
            let at = chrono::DateTime::from_timestamp(net::now(), 0).unwrap();
            let at = at.to_rfc3339();
            let said = json!({
                "api": 1, "time": at, "age": 1, "stale": false, "state": "pass",
                "reasons": [], "paused": {"local": false, "label": false},
                "limit": {"state": "none"}, "planning": [],
                "running": [{"issue": RUNS, "since": at, "progress": {
                    "step": "lens-review", "stepNumber": 9, "stepTotal": 11, "round": 2,
                    "roundLimit": 3, "stepSince": at}}],
            });
            Status::parse(&said.to_string()).map_err(|e| e.to_string())
        })
    }

    fn history<'a>(&'a self, _: &'a str, _: u64, place: Place) -> Fut<'a, History> {
        Box::pin(async move {
            self.turn(place).await;
            History::parse(&json!({"api": 1, "runs": []}).to_string()).map_err(|e| e.to_string())
        })
    }

    fn skills<'a>(&'a self, _: &'a str, chat: ChatHost, place: Place) -> Fut<'a, PluginSkills> {
        Box::pin(async move {
            self.turn(place).await;
            let chat_is = format!(r#""chat": "{}""#, chat.word());
            let said = SKILLS.replace(r#""chat": "wizard""#, &chat_is);
            PluginSkills::from_exit(0, &said, chat)
        })
    }

    fn question<'a>(&'a self, _: &'a str, n: u64, place: Place) -> Fut<'a, QuestionOutcome> {
        Box::pin(async move {
            self.turn(place).await;
            let said = QUESTION.replace(r#""issue": 12"#, &format!(r#""issue": {n}"#));
            let out = Output {
                status: Some(0),
                stdout: said.into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            };
            QuestionOutcome::read(n, &out)
        })
    }

    fn answer<'a>(&'a self, _: &'a str, _: &'a AnswerAsk, _: Place) -> Answering<'a> {
        panic!("nobody answers here")
    }
}

/// How somebody is known on each way in.
#[derive(Clone)]
struct SignedIn {
    cookie: String,
    /// The session of a frame of Obeya's.
    frame: String,
    /// The handle that the Interface's program has of them.
    handle: String,
}

struct Rig {
    w: Workshop,
    floor: Arc<Held>,
    people: BTreeMap<&'static str, SignedIn>,
}

/// One way to ask: from a page, by Obeya, or by the Interface's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Page(&'static str),
    Obeya,
    Program,
}

async fn rig() -> Rig {
    let w = Workshop::bare_of(own_uid(), &[FACTORY]).await;
    let mut view = queue::View::default();
    for issue in [RUNS, ASKS] {
        let row = item(issue, queue::State::CanStart);
        view.loose.insert(issue, row);
    }
    w.app.synced(FACTORY, view, vec![RUNS, ASKS]).await.unwrap();
    w.app.set_known(Known {
        factories: BTreeSet::from([FACTORY.to_owned()]),
        repos: BTreeMap::from([(FACTORY.to_owned(), REPO.to_owned())]),
        endpoints: Vec::new(),
    });
    let origin = format!("http://{LANDING}");
    let auth = Arc::new(Auth::new(Sites { origin }));
    w.app.sign_in_with(Arc::clone(&auth));
    w.app.obeya_with(
        ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_owned()]),
    );
    w.app.annex_keys_with(obeya_keys());
    let world = World::new()
        .private()
        .with_account(READER, AccountKind::Person, Standing::Read)
        .with_account(OTHER_READER, AccountKind::Person, Standing::Read)
        .with_account(STRANGER, AccountKind::Person, Standing::None);
    for (n, label) in [
        (RUNS, queue::ticket::RUNNING),
        (ASKS, queue::ticket::NEEDS_PERSON),
    ] {
        let mark = queue::ticket::mark_of(label);
        world
            .clone()
            .ticket(n, |t| t.title(&format!("Issue {n}")).mark(mark));
    }
    // The last sync saw that one waits, so its question is asked for at once.
    let mut board = FakeSite::new(&world)
        .board(&Actor::Ours(Scope::Full), Caller::new("test"))
        .unwrap();
    let waits = board.work_item(&world.key(ASKS), &page_ask()).unwrap();
    let open = BTreeMap::from([(ASKS, waits)]);
    w.app.board().open_read(FACTORY, open, BTreeMap::new());
    // The code host shows the repository to whoever may read it.
    let hidden: Arc<Mutex<BTreeSet<PersonKey>>> = Arc::default();
    let hides = Arc::clone(&hidden);
    let hooks = Hooks {
        code_host: Some(Arc::new(move |site: &dyn Site, by, c| match by {
            Actor::Person(key) if hides.lock().unwrap().contains(key) => Err(Outcome::NotFound),
            _ => site.code_host(by, c),
        })),
        until: Some(Arc::new(|pass, _| Arc::new(pass.clone()))),
        ..Hooks::default()
    };
    let site: Arc<dyn Site> = Arc::new(PassSite::with(Arc::new(FakeSite::new(&world)), hooks));
    let floor = Arc::new(Held {
        open: watch::Sender::new(false),
        asked: AtomicUsize::new(0),
    });
    w.app.keep_tickets(
        vec![Setup {
            factory: FACTORY.into(),
            repo: REPO.into(),
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        }],
        BTreeMap::from([(FACTORY.to_owned(), site)]),
    );
    w.app
        .keep_floor(Arc::clone(&floor) as Arc<dyn Floor>, Arc::default());
    // It has the features that a ticket's question wants.
    w.app.board().answer_read(FACTORY, true);
    let mut people = BTreeMap::new();
    for (login, account) in [(READER, "1"), (OTHER_READER, "2"), (STRANGER, "3")] {
        let person = || {
            let (login, account) = (login.to_owned(), account.to_owned());
            let p = Person::signed_in(login.clone(), account, "made-up".into(), i64::MAX);
            world.clone().person(p.key(), &login);
            if login == STRANGER {
                let key = PersonKey::new(p.key().to_owned());
                hidden.lock().unwrap().insert(key);
            }
            p
        };
        let handle = w.app.people().open(person(), Moment::now()).unwrap();
        let id = auth.session_for(person(), net::now()).unwrap();
        let cookie = format!("industry_session={id}");
        let known = SignedIn {
            frame: frame_of(&w, &cookie).await,
            handle: handle.expose().to_owned(),
            cookie,
        };
        people.insert(login, known);
    }
    Rig { w, floor, people }
}

/// The session of a frame of Obeya's for whoever has `cookie`.
async fn frame_of(w: &Workshop, cookie: &str) -> String {
    let path = frame_path(OBEYA, &challenge(VERIFIER));
    let signed = [("cookie", cookie)];
    let (status, _, page) = raw(w.addr, "GET", LANDING, &path, &signed, None).await;
    assert_eq!(status, 200);
    let code = code_in(&String::from_utf8_lossy(&page));
    let traded = json!({"code": code, "verifier": VERIFIER});
    let take = "/annex/obeya/take";
    let (status, _, got) = raw(w.addr, "POST", LANDING, take, &KEY, Some(traded)).await;
    assert_eq!(status, 200);
    let got: Value = serde_json::from_slice(&got).unwrap();
    got["session"].as_str().unwrap().to_owned()
}

impl Rig {
    /// What `login` is answered to `path` on `way`, as soon as it begins.
    fn ask(
        &self,
        login: &str,
        way: Way,
        path: &str,
    ) -> impl Future<Output = hyper::Response<Incoming>> + Send + use<> {
        let known = self.people[login].clone();
        let (addr, socket) = (self.w.addr, self.w.socket.clone());
        let path = path.to_owned();
        async move {
            let none = Empty::new();
            match way {
                Way::Page(host) => {
                    let tcp = TcpStream::connect(addr).await.unwrap();
                    let headers = [("cookie", &*known.cookie)];
                    send(tcp, ("GET", host, &path), &headers, none).await
                }
                Way::Obeya => {
                    let tcp = TcpStream::connect(addr).await.unwrap();
                    let path = format!("/annex/obeya/f/{FACTORY}/{path}");
                    let headers = [KEY[0], KEY[1], ("x-industry-session", &*known.frame)];
                    send(tcp, ("GET", LANDING, &path), &headers, none).await
                }
                Way::Program => {
                    let unix = UnixStream::connect(socket).await.unwrap();
                    let path = format!("/v1/f/{FACTORY}/{path}");
                    let headers = [("x-industry-person", &*known.handle)];
                    send(unix, ("GET", "ui.sock", &path), &headers, none).await
                }
            }
        }
    }

    /// Asks everything at once as the one who may not read: each is refused
    /// with the one sentence and nothing else, and none waits for the factory
    /// or asks it.
    async fn the_stranger_hears_nothing(&self, when: &str) {
        let before = self.floor.asked();
        let mut all = tokio::task::JoinSet::new();
        for (way, path) in everything() {
            let ask = self.ask(STRANGER, way, &path);
            all.spawn(async move {
                let whole = async {
                    let got = ask.await;
                    let status = got.status().as_u16();
                    // A stream that is open has no end: it shows as a wait.
                    (status, got.into_body().collect().await.unwrap().to_bytes())
                };
                (way, path, tokio::time::timeout(AT_ONCE, whole).await)
            });
        }
        for (way, path, got) in all.join_all().await {
            let at = format!("{when}: {way:?} {path}");
            let (status, body) = got.unwrap_or_else(|_| panic!("{at}: it waits"));
            let body = String::from_utf8_lossy(&body);
            assert_eq!(status, 403, "{at}: {body}");
            let said: Value = serde_json::from_str(&body).unwrap_or_default();
            assert_eq!(said["title"], NOT_A_READER, "{at}: {body}");
            for word in [LINE, "Issue 9", "Issue 10", "retry"] {
                assert!(!body.contains(word), "{at}: {body}");
            }
        }
        assert_eq!(self.floor.asked(), before, "{when}");
    }
}

/// Every read of the factory's tickets that is one person's, on each way.
fn everything() -> Vec<(Way, String)> {
    let mut all = Vec::new();
    for n in [RUNS, ASKS] {
        for path in [format!("ticket/{n}"), format!("ticket/{n}/events")] {
            for host in [CHAT, LANDING] {
                all.push((Way::Page(host), format!("/api/{FACTORY}/{path}")));
            }
            all.push((Way::Program, path));
        }
        for path in ["", "/debug", "/session", "/entry/1"] {
            all.push((Way::Obeya, format!("ticket/{n}{path}")));
        }
        all.push((Way::Page(LANDING), format!("/f/{FACTORY}/t/{n}")));
    }
    for path in [
        "skills", "releases", "tickets", "queue", "activity", "events",
    ] {
        all.push((Way::Obeya, path.to_owned()));
    }
    for path in ["events", "lines", "queue", "waits", "releases"] {
        all.push((Way::Program, path.to_owned()));
    }
    all
}

/// What the readers ask, and a word of the factory's answer to it.
const READS: [(&str, Way, &str, &str); 7] = [
    (READER, Way::Page(CHAT), "/api/acme-web/ticket/9", LINE),
    (
        OTHER_READER,
        Way::Page(CHAT),
        "/api/acme-web/ticket/10",
        "\"retry\"",
    ),
    (READER, Way::Obeya, "ticket/9", LINE),
    (OTHER_READER, Way::Obeya, "ticket/10", "\"retry\""),
    (READER, Way::Obeya, "skills", "\"obeya\""),
    (READER, Way::Program, "ticket/9", LINE),
    (OTHER_READER, Way::Program, "ticket/10", "\"retry\""),
];

/// Two streams of the same ticket: the reader's has it, and the other's never
/// opens, neither while the factory is asked nor once it has answered.
const STREAMS: [(Way, &str); 2] = [
    (Way::Page(CHAT), "/api/acme-web/ticket/9/events"),
    (Way::Program, "ticket/9/events"),
];

/// Collects what comes of a stream until it holds `word`.
async fn until(mut got: hyper::Response<Incoming>, word: &str) -> hyper::Response<Incoming> {
    let mut seen = String::new();
    let come = async {
        while !seen.contains(word) {
            let frame = got.body_mut().frame().await.unwrap().unwrap();
            if let Ok(data) = frame.into_data() {
                seen.push_str(&String::from_utf8_lossy(&data));
            }
        }
    };
    let came = tokio::time::timeout(SOON, come).await;
    assert!(came.is_ok(), "no {word} came");
    got
}

#[tokio::test]
async fn a_shared_read_is_only_for_who_may_read_the_factory() {
    let r = rig().await;
    r.the_stranger_hears_nothing("before anybody").await;
    assert_eq!(r.floor.asked(), 0, "the factory was asked for a stranger");

    // The reader's are on their way: the status, the history of each ticket,
    // the question and the skills, each once for all who ask it.
    let answers: Arc<Mutex<Vec<String>>> = Arc::default();
    let mut reads = tokio::task::JoinSet::new();
    for (login, way, path, word) in READS {
        let (ask, answers) = (r.ask(login, way, path), Arc::clone(&answers));
        reads.spawn(async move {
            let got = ask.await;
            let status = got.status();
            let body = got.into_body().collect().await.unwrap().to_bytes();
            let body = String::from_utf8_lossy(&body).into_owned();
            assert_eq!(status, 200, "{way:?} {path}: {body}");
            assert!(body.contains(word), "{way:?} {path}: {body}");
            answers.lock().unwrap().push(body);
        });
    }
    let mut streams = Vec::new();
    for (way, path) in STREAMS {
        let got = r.ask(READER, way, path).await;
        assert_eq!(got.status(), 200, "{way:?} {path}");
        streams.push(got);
    }
    r.floor.is_asked(5).await;
    r.the_stranger_hears_nothing("while the factory is asked")
        .await;
    assert!(answers.lock().unwrap().is_empty(), "it was not held");

    r.floor.open.send_replace(true);
    while let Some(read) = reads.join_next().await {
        read.unwrap();
    }
    assert_eq!(r.floor.asked(), 5, "the readers share each read");
    let mut open = Vec::new();
    for got in streams {
        open.push(until(got, LINE).await);
    }
    // The answers are kept for the next reader, and the streams are open.
    r.the_stranger_hears_nothing("once it has answered").await;
    drop(open);
}
