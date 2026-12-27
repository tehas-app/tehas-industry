//! `/v1/f/<factory>/held` on the program's socket: what a factory holds for a
//! person, and who is told it. Each answer is compared whole.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use factory_api::{ChatHost, History, PluginSkills, Status, factory};
use http_body_util::{BodyExt, Full};
use hyper::header::HeaderMap;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{AccountKind, Outcome, Passing, Sent, Site, Standing};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, UnixStream};
use workshop::web::Chatless;
use workshop_auth::{Auth, Person, Sites, cookie_names};
use workshop_sync::obeya::{Grant, Grants, Machine, ObeyaAccess};
use workshop_sync::ticket_chat::{Fut, Setup};
use workshop_sync::{Answering, By, Floor, GatePlace as Place, Known, Places};

use crate::inside::{self, Workshop, keep_milestones, own_uid};
use crate::inside_calls::routes;
use crate::inside_public::send;
use crate::ports_forward::{Hooks, PassSite};
use crate::route_snapshots::own_gets;
use crate::support::{FACTORY, LANDING, OBEYA, OBEYA_KEY, obeya_keys};
use crate::web::milestone_view;

/// A second factory with a chat, whose repository is public too.
const SECOND: &str = "acme-second";
/// One without a chat.
pub(crate) const ALONE: &str = "acme-alone";
const NO_FACTORY: &str = "no-such";

/// Every one of them may read both repositories. The first two are labellers
/// of [`FACTORY`], the third of none, the fourth of the two other factories;
/// the last has the login of the chat's own App.
pub(crate) const LABELLER: &str = "person-1";
const ANOTHER: &str = "person-4";
pub(crate) const READER: &str = "person-2";
pub(crate) const ELSEWHERE: &str = "person-3";
const APP: &str = "acme-chat[bot]";
const PEOPLE: [&str; 5] = [LABELLER, ANOTHER, READER, ELSEWHERE, APP];
const NOBODY: &str = "";
/// A handle that names nobody any more.
const ENDED: &str = "a-handle-that-ended";
const WINDOW: &str = "w0123456789abcdef01234567";

const IN_TEXT: &str = "zqtextmark";
const IN_CLEAR: &str = "zqclearmark";

const NOT_READ: &str = "What this factory holds for a person was not read.";

/// What the factories do when they are asked for their status.
#[derive(Clone)]
pub(crate) enum Does {
    Print(Value),
    Fail,
    /// It never answers.
    Hang,
}

struct Factories {
    does: Does,
    asked: AtomicUsize,
}

impl Floor for Factories {
    fn status<'a>(&'a self, _: &'a str, place: Place) -> Fut<'a, Status> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let _place = place;
            match &self.does {
                Does::Print(status) => Status::read("the status", status.to_string().as_bytes()),
                Does::Fail => Err("no answer".to_owned()),
                Does::Hang => std::future::pending().await,
            }
        })
    }
    fn history<'a>(&'a self, _: &'a str, _: u64, _: Place) -> Fut<'a, History> {
        Box::pin(async { Err("not read here".to_owned()) })
    }
    fn skills<'a>(&'a self, _: &'a str, _: ChatHost, _: Place) -> Fut<'a, PluginSkills> {
        Box::pin(async { Err("not read here".to_owned()) })
    }
    fn question<'a>(&'a self, _: &'a str, _: u64, _: Place) -> Fut<'a, factory::QuestionOutcome> {
        Box::pin(async { Err("not read here".to_owned()) })
    }
    fn answer<'a>(&'a self, _: &'a str, _: &'a factory::AnswerAsk, _: Place) -> Answering<'a> {
        panic!("nobody answers here")
    }
}

/// A status with this `held`, or with none.
fn status(held: Option<Value>) -> Value {
    let mut status = json!({
        "api": 1, "time": "2026-11-18T12:00:00Z", "age": 5, "stale": false,
        "state": "pass", "reasons": [], "paused": {"local": false},
        "limit": {"state": "none"}, "running": [],
    });
    if let Some(held) = held {
        status["held"] = held;
    }
    status
}

pub(crate) fn prints(held: Value) -> Does {
    Does::Print(status(Some(held)))
}

/// A token as the code host makes them, made up.
fn token() -> String {
    let prefix = redact::host_prefixes().next().unwrap();
    format!("{prefix}{}", "A1b2".repeat(9))
}

/// Two rows of one issue, and one with a `why` of a later release.
pub(crate) fn rows() -> Value {
    let token = token();
    json!([
        {"issue": 12, "why": "parked", "text": format!("{IN_TEXT} <b>says</b>\n{token}"),
         "clear": format!("{IN_CLEAR} {token} now")},
        {"issue": 7, "why": format!("of-tomorrow\n{token}"), "text": "https://example.org/x",
         "clear": ""},
        {"issue": 12, "why": "account", "text": "person-9", "clear": "answer it"},
    ])
}

type Whole = (u16, HeaderMap, String);

/// The whole of an answer but its date, or what of a stream comes at once.
async fn whole<S>(stream: S, ask: (&str, &str, &str), with: &[(&str, &str)]) -> Whole
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let body = Full::new(Bytes::from(if ask.0 == "GET" { "" } else { "{}" }));
    let mut got = send(stream, ask, with, body).await;
    let (status, mut headers) = (got.status().as_u16(), got.headers().clone());
    headers.remove("date");
    let kind = headers.get("content-type").map(|t| t.to_str().unwrap());
    let streams = kind.is_some_and(|t| t.starts_with("text/event-stream"));
    let mut text = Vec::new();
    let read = async {
        while let Some(frame) = got.body_mut().frame().await {
            if let Ok(data) = frame.unwrap().into_data() {
                text.extend_from_slice(&data);
            }
        }
    };
    let wait = Duration::from_millis(if streams { 300 } else { 10_000 });
    let ended = tokio::time::timeout(wait, read).await.is_ok();
    assert!(streams || ended, "{ask:?}");
    (status, headers, String::from_utf8_lossy(&text).into_owned())
}

pub(crate) struct Rig {
    pub(crate) w: Workshop,
    floor: Arc<Factories>,
    places: Arc<Places>,
    cookies: BTreeMap<&'static str, String>,
    /// What the code host says to whoever asks it for a repository, in place of
    /// its answer.
    pub(crate) says: Arc<Mutex<Option<Outcome>>>,
}

/// Somebody of [`PEOPLE`], with an account of their own.
fn person(login: &str) -> Person {
    let account = format!("account of {login}");
    Person::signed_in(login.into(), account, "made-up".into(), i64::MAX)
}

/// A workshop that has asked its factories nothing yet.
pub(crate) async fn rig(does: Does) -> Rig {
    let w = Workshop::bare_of(own_uid(), &[FACTORY, SECOND]).await;
    let origin = format!("https://{LANDING}");
    let sites = Sites {
        origin: origin.clone(),
    };
    let auth = Auth::new(sites).with_factories([FACTORY, SECOND].map(str::to_owned));
    let auth = Arc::new(auth);
    w.app.sign_in_with(Arc::clone(&auth));
    let obeya = ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into());
    w.app.obeya_with(obeya.with_factories([FACTORY.to_owned()]));
    let grants = Grants::of(Grant::ALL);
    w.app
        .annex_keys_with(obeya_keys().with_grants("obeya".into(), grants));
    let mut world = World::new().ticket(9, |t| t.title("A ticket"));
    let mut cookies = BTreeMap::new();
    for login in PEOPLE {
        let person = person(login);
        world = world.with_account(login, AccountKind::Person, Standing::Read);
        world = world.person(person.key(), login);
        let id = auth.session_for(person.clone(), net::now()).unwrap();
        cookies.insert(login, format!("{}={id}", cookie_names(&origin).0));
        // Each handle is its person's login here.
        w.people.lock().unwrap().insert(login.to_owned(), person);
    }
    let repo = |f: &str| format!("acme/{f}");
    w.app.set_known(Known {
        factories: [FACTORY, SECOND, ALONE].map(str::to_owned).into(),
        repos: [FACTORY, SECOND].map(|f| (f.to_owned(), repo(f))).into(),
        endpoints: Vec::new(),
    });
    let says: Arc<Mutex<Option<Outcome>>> = Arc::default();
    let said = Arc::clone(&says);
    let hooks = Hooks {
        code_host: Some(Arc::new(move |site: &dyn Site, by, c| {
            match said.lock().unwrap().clone() {
                Some(outcome) => Err(outcome),
                None => site.code_host(by, c),
            }
        })),
        until: Some(Arc::new(|pass, _| Arc::new(pass.clone()))),
        ..Hooks::default()
    };
    let open: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let site: Arc<dyn Site> = Arc::new(PassSite::with(Arc::clone(&open), hooks));
    let each = |site: &Arc<dyn Site>| -> BTreeMap<String, Arc<dyn Site>> {
        [FACTORY, SECOND]
            .map(|f| (f.to_owned(), Arc::clone(site)))
            .into()
    };
    let millwright = workshop_sessions::AppLogin::default();
    millwright.learn(APP);
    let setup = |f: &str, labellers: &[&str]| Setup {
        factory: f.to_owned(),
        repo: repo(f),
        tickets: settings::Tickets::Managed,
        // As somebody may write them in the factory's settings.
        markers: labellers.iter().map(|l| l.replace('p', "P")).collect(),
        machine: Machine {
            millwright: millwright.clone(),
            ..Default::default()
        },
    };
    let setups = vec![
        setup(FACTORY, &[LABELLER, ANOTHER]),
        setup(SECOND, &[ELSEWHERE]),
    ];
    w.app.keep_tickets(setups, each(&site));
    w.app.read_public_words(&each(&open)).await;
    let dir = testing::TestDir::new("inside-held");
    let instance = dir.join("instance.env");
    std::fs::write(&instance, format!("TEHAS_ALLOWED_LABELERS={ELSEWHERE}\n")).unwrap();
    w.app.read_labellers(&[Chatless {
        setup: Setup {
            repo: String::new(),
            markers: BTreeSet::new(),
            machine: Default::default(),
            ..setup(ALONE, &[])
        },
        instance,
    }]);
    let floor = Arc::new(Factories {
        does,
        asked: AtomicUsize::new(0),
    });
    let places = Arc::<Places>::default();
    w.app
        .keep_floor(Arc::clone(&floor) as Arc<dyn Floor>, Arc::clone(&places));
    Rig {
        w,
        floor,
        places,
        cookies,
        says,
    }
}

impl Rig {
    /// A call on the program's socket for whoever `handle` names.
    async fn ask(&self, handle: &str, method: &str, path: &str) -> Whole {
        let stream = UnixStream::connect(&self.w.socket).await.unwrap();
        let person = [("x-industry-viewer", WINDOW), ("x-industry-person", handle)];
        let with = &person[..if handle.is_empty() { 1 } else { 2 }];
        whole(stream, (method, "ui.sock", path), with).await
    }

    async fn held(&self, handle: &str, f: &str) -> Whole {
        self.ask(handle, "GET", &format!("/v1/f/{f}/held")).await
    }

    /// The JSON that `who` is told of `f`.
    async fn told(&self, who: &str, f: &str) -> Value {
        let (status, _, body) = self.held(who, f).await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    /// How often the factories were asked for their status.
    fn asked(&self) -> usize {
        self.floor.asked.load(Ordering::SeqCst)
    }
}

/// A labeller is told each row in the factory's order, as plain text on one
/// line with no secret in it.
#[tokio::test]
async fn a_labeller_is_told_each_row() {
    let r = rig(prints(rows())).await;
    let mut told = r.told(LABELLER, FACTORY).await;
    let age = told["age"].take();
    assert!((5..60).contains(&age.as_i64().unwrap()), "{age}");
    let want = json!({"age": null, "held": [
        {"issue": 12, "why": "parked", "text": format!("{IN_TEXT} <b>says</b> [hidden]"),
         "clear": format!("{IN_CLEAR} [hidden] now")},
        {"issue": 7, "why": "of-tomorrow [hidden]", "text": "https://example.org/x", "clear": ""},
        {"issue": 12, "why": "account", "text": "person-9", "clear": "answer it"},
    ]});
    assert_eq!(told, want);
}

/// Those who ask within ten seconds are told of one read of the factory.
#[tokio::test]
async fn two_calls_in_ten_seconds_ask_the_factory_once() {
    let r = rig(prints(rows())).await;
    for who in [LABELLER, LABELLER, ANOTHER] {
        assert!(r.told(who, FACTORY).await["held"].is_array());
        assert_eq!(r.asked(), 1, "{who}");
    }
}

/// An empty list is what the factory said, and every other way to have no rows
/// says that the list was not read.
#[tokio::test]
async fn no_rows_are_told_apart_from_a_list_that_was_not_read() {
    let mut told = rig(prints(json!([]))).await.told(LABELLER, FACTORY).await;
    assert!(told["age"].take().is_i64());
    assert_eq!(told, json!({"held": [], "age": null}));

    let mut stale = status(Some(rows()));
    stale["stale"] = json!(true);
    let mut old = status(Some(rows()));
    old["age"] = json!(601);
    let mut damaged = rows();
    damaged[1]["issue"] = json!("7");
    for (why, does) in [
        ("no answer", Does::Fail),
        ("a late one", Does::Hang),
        ("stale", Does::Print(stale)),
        ("old", Does::Print(old)),
        ("damaged", prints(damaged)),
        ("left out", Does::Print(status(None))),
    ] {
        let told = rig(does).await.told(LABELLER, FACTORY).await;
        assert_eq!(told, json!({"held": null, "said": NOT_READ}), "{why}");
    }
}

/// The read takes one of the person's own places: where they have no more, at
/// the factory or at all, the list was not read, and another labeller is told
/// it.
#[tokio::test]
async fn the_read_has_a_place_of_the_person() {
    for at in [&[FACTORY][..], &[SECOND, ALONE]] {
        let r = rig(prints(rows())).await;
        let by = By::person(person(LABELLER).counted_as());
        let mut taken = Vec::new();
        for f in at {
            taken.extend(std::iter::from_fn(|| r.places.take(&by, Some(f)).ok()));
        }
        assert!(!taken.is_empty());
        let told = r.told(LABELLER, FACTORY).await;
        assert_eq!(told, json!({"held": null, "said": NOT_READ}), "{at:?}");
        assert_eq!(r.asked(), 0);
        assert!(r.told(ANOTHER, FACTORY).await["held"].is_array());
    }
}

/// A factory without a chat has a sentence of its own, and is not asked.
#[tokio::test]
async fn a_factory_without_a_chat_says_so() {
    let r = rig(prints(rows())).await;
    let want = json!({
        "held": null, "said": "What waits for a person is shown for a factory with a chat.",
    });
    assert_eq!(r.told(ELSEWHERE, ALONE).await, want);
    assert_eq!(r.asked(), 0);
}

/// The status, the kind and the title of a refusal.
fn refusal((status, _, body): &Whole) -> (u16, String, String) {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let text = |name: &str| body[name].as_str().unwrap_or_default().to_owned();
    let kind = text("type").replace("urn:tehas:industry:", "");
    (*status, kind, text("title"))
}

/// Who is no labeller of the factory is refused before it is asked, and in the
/// same bytes whatever it holds.
#[tokio::test]
async fn a_refusal_asks_nothing_and_is_always_the_same() {
    let labellers = "Only the factory's allowed labellers may ask this.";
    let its_page = workshop::web::NOT_A_LABELLER;
    let first = "sign in first";
    let ended = "Your sign-in has ended. Sign in again.";
    let refused = [
        (NOBODY, FACTORY, (401, "sign-in", first)),
        (NOBODY, SECOND, (401, "sign-in", first)),
        (NOBODY, ALONE, (401, "sign-in", first)),
        (NOBODY, NO_FACTORY, (401, "sign-in", first)),
        (ENDED, FACTORY, (401, "signed-out", ended)),
        (READER, FACTORY, (403, "forbidden", labellers)),
        (ELSEWHERE, FACTORY, (403, "forbidden", labellers)),
        (APP, FACTORY, (403, "forbidden", labellers)),
        (LABELLER, SECOND, (403, "forbidden", labellers)),
        (READER, ALONE, (403, "forbidden", its_page)),
        (LABELLER, ALONE, (403, "forbidden", its_page)),
    ];
    let mut all = Vec::new();
    for does in [prints(rows()), prints(json!([])), Does::Fail] {
        let r = rig(does).await;
        let mut answers = Vec::new();
        for (who, f, want) in refused {
            let got = r.held(who, f).await;
            let (status, kind, title) = refusal(&got);
            assert_eq!((status, &*kind, &*title), want, "{who:?} {f}");
            assert_eq!(r.asked(), 0, "{who:?} {f}: the factory was asked");
            answers.push(got);
        }
        // The same again, once the workshop knows what there is.
        r.told(LABELLER, FACTORY).await;
        r.told(ELSEWHERE, SECOND).await;
        assert_eq!(r.asked(), 2);
        let mut again = Vec::new();
        for (who, f, _) in refused {
            again.push(r.held(who, f).await);
        }
        all.extend([answers, again]);
    }
    for (i, (who, f, _)) in refused.into_iter().enumerate() {
        for other in &all {
            assert_eq!(other[i], all[0][i], "{who:?} {f}");
        }
    }
}

/// The read gate comes first: whom the code host does not let read the
/// repository, or says nothing of, is answered by it, a labeller too, and the
/// factory is not asked.
#[tokio::test]
async fn the_read_gate_is_asked_first() {
    let no_answer = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    };
    for (outcome, want) in [
        (Outcome::NotFound, (403, "not-a-reader")),
        (Outcome::Forbidden, (403, "forbidden")),
        (no_answer, (503, "unsure")),
    ] {
        let mut answers = Vec::new();
        for held in [rows(), json!([])] {
            let r = rig(prints(held)).await;
            *r.says.lock().unwrap() = Some(outcome.clone());
            let got = r.held(LABELLER, FACTORY).await;
            let (status, kind, _) = refusal(&got);
            assert_eq!((status, &*kind), want, "{}", got.2);
            assert_eq!(r.asked(), 0, "{outcome:?}: the factory was asked");
            answers.push(got);
        }
        assert_eq!(answers[0], answers[1], "{outcome:?}");
    }
}

/// No other answer has a word of the rows, for nobody, a reader and a labeller:
/// each call of the socket's own table but `DELETE`, the live stream of the
/// factory, the `GET`s of the workshop's own sites that the route snapshots
/// list, and the factory's lists that Obeya may read with its key alone.
#[tokio::test]
async fn no_other_answer_has_a_word_of_the_rows() {
    let r = rig(prints(rows())).await;
    let app = &r.w.app;
    app.set_status(serde_json::from_value(inside::status()).unwrap());
    keep_milestones(app);
    app.milestones_read(FACTORY, Ok(milestone_view(true)));
    let has = |(_, headers, body): &Whole| {
        let heads = headers
            .values()
            .map(|v| String::from_utf8_lossy(v.as_bytes()));
        let texts: Vec<_> = heads.chain([body.into()]).collect();
        [IN_TEXT, IN_CLEAR].map(|word| texts.iter().any(|t| t.contains(word)))
    };
    let itself = r.held(LABELLER, FACTORY).await;
    assert_eq!(has(&itself), [true, true], "the call itself: {}", itself.2);
    let (mut read, mut streams) = (0, 0);
    for who in [NOBODY, READER, LABELLER] {
        let mut look = |at: &str, got: Whole| {
            assert_eq!(has(&got), [false, false], "{who:?} {at}: {}", got.2);
            read += u32::from(got.0 == 200);
            let kind = got.1.get("content-type").map(|t| t.to_str().unwrap());
            streams += u32::from(kind.is_some_and(|t| t.starts_with("text/event-stream")));
        };
        for (method, pattern) in routes() {
            // A sign-out would end the walk.
            if method == "DELETE" || (who, &*pattern) == (LABELLER, "/v1/f/{f}/held") {
                continue;
            }
            let rest = match pattern.contains("/public/") {
                true => "host/bridge.json",
                false => "obeya/notes",
            };
            let path = pattern
                .replace("{f}", FACTORY)
                .replace("{n}", "9")
                .replace("{*rest}", rest);
            let methods = match method.as_str() {
                "ANY" => vec!["GET", "POST"],
                one => vec![one],
            };
            for method in methods {
                look(&format!("{method} {path}"), r.ask(who, method, &path).await);
            }
        }
        let path = format!("/v1/live?factory={FACTORY}");
        look(&path, r.ask(who, "GET", &path).await);
        let cookie = r.cookies.get(who).map(|c| ("cookie", c.as_str()));
        let with: Vec<_> = cookie.into_iter().collect();
        let held = ["/v1/f/acme-web/held", "/api/acme-web/held"];
        let held = held.map(|path| (LANDING, path.to_owned()));
        for (host, path) in own_gets().into_iter().chain(held) {
            let stream = TcpStream::connect(r.w.addr).await.unwrap();
            let got = whole(stream, ("GET", host, &path), &with).await;
            look(&format!("{host}{path}"), got);
        }
    }
    let key = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
    ];
    for tail in ["tickets", "queue", "releases"] {
        let path = format!("/annex/obeya/f/{FACTORY}/{tail}");
        let stream = TcpStream::connect(r.w.addr).await.unwrap();
        let got = whole(stream, ("GET", LANDING, &path), &key).await;
        assert_eq!(
            (got.0, has(&got)),
            (200, [false, false]),
            "{path}: {}",
            got.2
        );
    }
    assert!(read > 60, "{read} answers");
    assert!(streams > 6, "{streams} streams");
    let after = r.held(LABELLER, FACTORY).await;
    assert_eq!(has(&after), [true, true], "still: {}", after.2);
}

const LOGS: &str = "INSIDE_HELD_LOGS";
const ASKED: &str = "every one was asked";

/// What [`the_log_has_no_word_of_the_rows`] reads the log of.
#[tokio::test]
async fn asks_with_a_log() {
    if std::env::var_os(LOGS).is_none() {
        return;
    }
    let mut unreadable = status(Some(rows()));
    unreadable["age"] = json!("soon");
    let mut damaged = rows();
    damaged[1]["issue"] = json!("7");
    for does in [
        prints(rows()),
        prints(damaged),
        Does::Print(unreadable),
        Does::Print(status(None)),
    ] {
        let r = rig(does).await;
        for who in [NOBODY, ENDED, READER, LABELLER] {
            for f in [FACTORY, SECOND, ALONE, NO_FACTORY] {
                r.held(who, f).await;
            }
        }
    }
    eprintln!("{ASKED}");
}

/// The workshop's log has no word of a row, whatever became of the list.
#[test]
fn the_log_has_no_word_of_the_rows() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "inside_held::asks_with_a_log", "--nocapture"])
        .env(LOGS, "1")
        .output()
        .unwrap();
    let log = [out.stdout, out.stderr].concat();
    let log = String::from_utf8_lossy(&log);
    assert!(out.status.success() && log.contains(ASKED), "{log}");
    assert!(log.contains("the progress line"), "it logs: {log}");
    for word in [IN_TEXT, IN_CLEAR, &token()] {
        assert!(!log.contains(word), "{word} is in the log: {log}");
    }
}
