//! The workshop's read gate (tehas-app/tehas-industry#2943): a page or a
//! file of a factory follows that factory's repository, the way the Obeya
//! room's check does. A public repository answers its pages without a
//! sign-in, but for the chat, which always asks for one; a private one
//! answers a signed-in person who may read the repository, refuses one who
//! may not, and answers no page when GitHub cannot tell. The releases view
//! and its JSON follow their repository too, by the owner's ruling on the
//! ticket's open question.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use port_site::callers;
use serde_json::Value;
use tehas_adapter_api::site::Lender;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AccountKind, Actor, At, Caller, Outcome, Passing, PersonKey, PortName, Sent, Site, Standing,
};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, Chatless, NOT_A_LABELLER};
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::{Input, Sink};
use workshop_sync::milestones::Setup as MilestoneSetup;
use workshop_sync::obeya::NOT_A_READER;
use workshop_sync::ticket_chat::Setup as TicketSetup;
use workshop_sync::{Known, Store};

const FACTORY: &str = "acme-web";
const REPO: &str = "acme/acme-web";
/// A factory without a chat.
const ALONE: &str = "acme-api";
const LANDING: &str = "industry.example.org";
struct Quiet;
impl Sink for Quiet {
    fn input(&self, _: Input) {}
}
#[path = "it/ports_forward.rs"]
#[allow(dead_code)] // the parts this rig hooks nothing for stay its own.
mod ports_forward;
use ports_forward::{Hooks, PassSite};

const READER: &str = "jules";
/// The word of the host's proxy, which counts once a workshop knows it.
const WORD: &str = "5ecre7";
/// The paths the rule answers, one per kind: a workshop page, a data page
/// beside it, the releases view and its JSON, and a ticket page. The
/// releases pair is the owner's ruling: they follow the repository too.
fn pages() -> [&'static str; 6] {
    [
        "/factory/acme-web",
        "/factory/acme-web/milestones",
        "/factory/acme-web/milestones.json",
        "/factory/acme-web/releases",
        "/factory/acme-web/releases.json",
        "/f/acme-web/t/1",
    ]
}

/// The site under the gate: while `facts` holds an outcome, every facts
/// read answers it, as GitHub answers a call it cannot: the App's read of
/// a page's public word and the person's own read of a repository it may
/// hide from them alike. While `standing_fails` holds one, every standing
/// read answers that too. While `app` holds one, the App's identity does.
/// The repository is hidden from the sign-in `hidden_from`. With a `lender`
/// a person's call goes with the token it lends, as the adapter host's does:
/// none lent, or one of `refused`, and the call is signed out.
#[derive(Clone)]
struct GateSite {
    lender: Arc<Mutex<Option<Arc<dyn Lender>>>>,
    refused: Arc<Mutex<Vec<String>>>,
    pass: Arc<crate::ports_forward::PassSite>,
    facts: Arc<Mutex<Option<Outcome>>>,
    standing_fails: Arc<Mutex<Option<Outcome>>>,
    app: Arc<Mutex<Option<Outcome>>>,
    hidden_from: Arc<Mutex<Option<PersonKey>>>,
    /// How long each read of the facts takes.
    takes: Arc<Mutex<Duration>>,
    /// The next read of the facts waits until the other end is dropped.
    held: Arc<Mutex<Option<Receiver<()>>>>,
    /// How often a person's sign-in asked for the repository.
    asked: Arc<AtomicU32>,
}

impl GateSite {
    fn new(inner: Arc<dyn Site>) -> GateSite {
        let facts: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let standing_fails: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let hidden_from: Arc<Mutex<Option<PersonKey>>> = Arc::default();
        let takes: Arc<Mutex<Duration>> = Arc::default();
        let held: Arc<Mutex<Option<Receiver<()>>>> = Arc::default();
        let lender: Arc<Mutex<Option<Arc<dyn Lender>>>> = Arc::default();
        let refused: Arc<Mutex<Vec<String>>> = Arc::default();
        let asked: Arc<AtomicU32> = Arc::default();
        let mut hooks = crate::ports_forward::Hooks::default();
        {
            let (lender, refused) = (Arc::clone(&lender), Arc::clone(&refused));
            let facts = Arc::clone(&facts);
            let hidden = Arc::clone(&hidden_from);
            let takes = Arc::clone(&takes);
            let held = Arc::clone(&held);
            let asked = Arc::clone(&asked);
            hooks.code_host = Some(Arc::new(move |site: &dyn Site, by, c| {
                if matches!(by, Actor::Person(_)) {
                    asked.fetch_add(1, SeqCst);
                }
                if let (Actor::Person(who), Some(from)) = (by, &*hidden.lock().unwrap())
                    && who == from
                {
                    return Err(Outcome::NotFound);
                }
                let time = *takes.lock().unwrap();
                std::thread::sleep(time);
                let wait = held.lock().unwrap().take();
                if let Some(end) = wait {
                    let _ = end.recv();
                }
                if let (Actor::Person(who), Some(lender)) = (by, &*lender.lock().unwrap()) {
                    lender.person(who).ok_or(Outcome::SignedOut)?;
                    if refused.lock().unwrap().iter().any(|k| k == who.as_str()) {
                        return Err(Outcome::SignedOut);
                    }
                }
                if let Some(o) = facts.lock().unwrap().clone()
                    && matches!(by, Actor::Ours(_) | Actor::Person(_))
                {
                    // The site sees the ask, so its meter holds it.
                    if let Ok(mut h) = site.code_host(by, c) {
                        let _ = h.facts();
                    }
                    return Err(o);
                }
                site.code_host(by, c)
            }));
        }
        {
            let (lender, held) = (Arc::clone(&lender), Arc::clone(&held));
            hooks.ticket_writes = Some(Arc::new(move |site: &dyn Site, by, c| {
                let wait = held.lock().unwrap().take();
                if let Some(end) = wait {
                    let _ = end.recv();
                }
                if let (Actor::Person(who), Some(lender)) = (by, &*lender.lock().unwrap()) {
                    lender.person(who).ok_or(Outcome::SignedOut)?;
                }
                site.ticket_writes(by, c)
            }));
        }
        let fails = Arc::clone(&standing_fails);
        let app: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let ours = Arc::clone(&app);
        hooks.identity = Some(Arc::new(move |site: &dyn Site, by, c| {
            if let (Actor::Ours(_), Some(o)) = (by, ours.lock().unwrap().clone()) {
                return Err(o);
            }
            if let Some(o) = fails.lock().unwrap().clone() {
                return Err(o);
            }
            site.identity(by, c)
        }));
        hooks.until = Some(Arc::new(|pass, _until| Arc::new(pass.clone())));
        GateSite {
            lender,
            refused,
            pass: Arc::new(crate::ports_forward::PassSite::with(inner, hooks)),
            facts,
            standing_fails,
            app,
            hidden_from,
            takes,
            held,
            asked,
        }
    }

    /// Every read of the repository's facts as the App answered `o`.
    fn fail_facts(&self, o: Option<Outcome>) {
        *self.facts.lock().unwrap() = o;
    }
    fn hide(&self, hidden: bool) {
        self.fail_facts(hidden.then_some(Outcome::NotFound));
    }
    fn standing_fails(&self, o: Option<Outcome>) {
        *self.standing_fails.lock().unwrap() = o;
    }
    /// Times the fake world's meter was asked for the facts by the caller.
    fn page_facts_asks(&self) -> u32 {
        self.pass
            .meter()
            .iter()
            .filter(|r| r.caller == callers::WORKSHOP_PAGE && r.port == PortName::CodeHost)
            .map(|r| r.calls)
            .sum()
    }

    fn site(&self) -> Arc<dyn Site> {
        self.pass.clone()
    }
}

struct Rig {
    dir: TestDir,
    world: World,
    addr: SocketAddr,
    app: Arc<App>,
    auth: Arc<Auth>,
    person: GateSite,
    gate: GateSite,
    cookie: String,
}

/// The workshop with one factory on, its tickets and milestones set, and
/// jules signed in on the landing site; `public` says whether GitHub says
/// the repository is public.
///
/// The word of the repository is read, as some seconds after a start.
async fn rig(public: bool) -> Rig {
    let r = just_started(public).await;
    r.read_ahead().await;
    r
}

/// [`rig`] before the word of the repository is read.
async fn just_started(public: bool) -> Rig {
    let dir = TestDir::new("page-readers");
    let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(8);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(store, notify, vec![(FACTORY.to_string(), sink)]);
    let auth = Arc::new(
        Auth::new(Sites {
            origin: format!("http://{LANDING}"),
        })
        .with_factories([FACTORY.to_owned()]),
    );
    app.sign_in_with(Arc::clone(&auth));
    app.set_known(Known {
        factories: [FACTORY.to_string()].into(),
        repos: BTreeMap::from([(FACTORY.to_string(), REPO.to_string())]),
        endpoints: Vec::new(),
    });
    let mut world = World::new();
    if !public {
        world = world.private();
    }
    let reader = Person::new(READER.into(), "gho_fakeuser".into());
    let world = world
        .with_account(READER, AccountKind::Person, Standing::Read)
        .person(reader.key(), READER);
    world
        .clone()
        .ticket(1, |t| t.title("A ticket of the factory"));
    let gate = GateSite::new(Arc::new(FakeSite::new(&world)));
    let person = GateSite::new(gate.site());
    *person.lender.lock().unwrap() = Some(workshop::web::people_lender(
        Arc::clone(&auth),
        app.people(),
    ));
    app.keep_tickets(
        vec![TicketSetup {
            factory: FACTORY.into(),
            repo: REPO.into(),
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        }],
        BTreeMap::from([(FACTORY.to_owned(), person.site())]),
    );
    app.keep_milestones(
        vec![MilestoneSetup {
            factory: FACTORY.into(),
            repo: REPO.into(),
            release: None,
            mode: settings::Milestones::Industry,
            control: None,
            allowed: Default::default(),
        }],
        Default::default(),
    );
    let id = auth.session_for(reader, net::now()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::clone(&app).serve(listener));
    Rig {
        dir,
        world,
        addr,
        app,
        auth,
        person,
        gate,
        cookie: format!("industry_session={id}"),
    }
}

impl Rig {
    /// Reads the public word once, as the task does.
    async fn read_ahead(&self) {
        self.app.read_public_words(&self.sites()).await;
    }

    fn sites(&self) -> BTreeMap<String, Arc<dyn Site>> {
        BTreeMap::from([(FACTORY.to_owned(), self.person.site())])
    }

    /// A sign-in as `account` under `login` with a token of its own, in a
    /// browser that holds `held`. Its cookie, and its key.
    fn signs_in(
        &self,
        login: &str,
        account: &str,
        ends: i64,
        held: Option<&str>,
    ) -> (String, String) {
        let token = format!("gho_fake{account}");
        let who = Person::signed_in(login.into(), account.into(), token, ends);
        let key = who.key().to_owned();
        let _ = self.world.clone().person(&key, login);
        let site = format!("http://{LANDING}");
        let id = self.auth.sign_in(&site, who, held, net::now()).unwrap();
        (format!("industry_session={id}"), key)
    }

    /// Holds the ticket, as the page's press does: the status and the answer.
    async fn press(&self, cookie: &str) -> (u16, String) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = Request::post("/api/acme-web/ticket/1/act")
            .header("host", LANDING)
            .header("origin", format!("http://{LANDING}"))
            .header("cookie", cookie)
            .body(Full::new(Bytes::from(r#"{"kind":"hold","reason":"wait"}"#)));
        let resp = tx.send_request(req.unwrap()).await.unwrap();
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// What the releases of the factory answer the holder of `cookie`.
    async fn reads(&self, cookie: &str) -> u16 {
        self.send("/factory/acme-web/releases.json", Some(cookie))
            .await
            .0
    }

    /// The labellers of [`ALONE`] are `names` from now on.
    fn labellers(&self, names: &str) {
        let instance = self.dir.path().join("instance.env");
        std::fs::write(&instance, format!("TEHAS_ALLOWED_LABELERS=\"{names}\"\n")).unwrap();
        self.app.read_labellers(&[Chatless {
            setup: TicketSetup {
                factory: ALONE.into(),
                repo: String::new(),
                tickets: settings::Tickets::Managed,
                markers: Default::default(),
                machine: Default::default(),
            },
            instance,
        }]);
    }

    /// The person asks for `path` on a connection that is the caller's to
    /// close. No answer is read.
    async fn asks_alone(&self, path: &str) -> TcpStream {
        let mut stream = TcpStream::connect(self.addr).await.unwrap();
        let cookie = &self.cookie;
        let ask = format!("GET {path} HTTP/1.1\r\nhost: {LANDING}\r\ncookie: {cookie}\r\n\r\n");
        stream.write_all(ask.as_bytes()).await.unwrap();
        stream
    }

    async fn request(&self, path: &str, cookie: Option<&str>) -> Response<Incoming> {
        self.request_as(LANDING, path, cookie).await
    }

    /// The same as `host`, with the proxy's word beside it.
    async fn request_as(&self, host: &str, path: &str, cookie: Option<&str>) -> Response<Incoming> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method("GET")
            .uri(path)
            .header("host", host)
            .header(settings::bridge::CALLER_WORD, WORD);
        if let Some(c) = cookie {
            req = req.header("cookie", c);
        }
        tx.send_request(req.body(Full::new(Bytes::new())).unwrap())
            .await
            .unwrap()
    }

    async fn send(&self, path: &str, cookie: Option<&str>) -> (u16, Value) {
        let resp = self.request(path, cookie).await;
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        )
    }
}

/// What says that the answer is the sign-in's own, and not the page's.
fn is_sign_in(body: &Value) -> bool {
    body.as_str()
        .is_some_and(|text| text.contains("/auth/signin"))
}

#[tokio::test]
async fn public_repo_pages_answer_without_a_sign_in() {
    // Public stays public: a page of a public repository can be read with
    // no sign-in at all, releases and their JSON among them.
    let r = rig(true).await;
    for path in pages() {
        let (status, body) = r.send(path, None).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert!(!is_sign_in(&body), "{path} answered the sign-in");
    }
    // The releases JSON is the releases view's own answer, not a refusal.
    let (status, body) = r.send("/factory/acme-web/releases.json", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.get("view").is_some() || body.get("error").is_some(),
        "not the releases answer: {body}"
    );
    let (status, body) = r.send("/factory/acme-web/milestones.json", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.get("view").is_some() || body.get("error").is_some(),
        "not the milestones answer: {body}"
    );
}

#[tokio::test]
async fn private_repo_refuses_a_signer_who_cannot_read() {
    // The owner's rule: reading a page requires read access to the
    // factory's repository, the same way the Obeya room checks. GitHub
    // hides the repository from the person, as it hides a private one.
    let r = rig(false).await;
    r.person.hide(true);
    for path in pages() {
        let (status, body) = r.send(path, Some(&r.cookie)).await;
        assert_eq!(status, 403, "{path}: {body}");
        assert_eq!(body["title"], NOT_A_READER, "{path}");
    }
}

#[tokio::test]
async fn private_repo_answers_a_reader() {
    let r = rig(false).await;
    for path in pages() {
        let (status, body) = r.send(path, Some(&r.cookie)).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert!(!is_sign_in(&body), "{path} answered the sign-in");
    }
    let (status, body) = r
        .send("/factory/acme-web/releases.json", Some(&r.cookie))
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.get("view").is_some() || body.get("error").is_some(),
        "not the releases answer: {body}"
    );
}

/// Under a name the host's proxy serves, the pages and the chat's stream
/// follow the repository as under the workshop's own.
#[tokio::test]
async fn under_a_proxys_name_a_page_follows_its_repository_too() {
    let stream = format!("/api/{FACTORY}/events?viewer=wa");
    let mut asks: Vec<(&str, &str)> = pages().map(|p| ("industry.tehas", p)).into();
    asks.push(("chat.tehas", &stream));
    let r = rig(false).await;
    // Before the workshop knows its proxy the name is none of its own.
    for (host, path) in &asks {
        let a = r.request_as(host, path, Some(&r.cookie)).await;
        assert_eq!(a.status(), 404, "{host}{path}");
    }
    let word = || redact::Secret::new(WORD);
    r.app.behind(std::net::Ipv4Addr::LOCALHOST, word());
    for (host, path) in &asks {
        let a = r.request_as(host, path, Some(&r.cookie)).await;
        assert_eq!(a.status(), 200, "{host}{path}");
        let kind = a.headers()["content-type"].to_str().unwrap();
        assert_eq!(kind == "text/event-stream", *path == stream, "{kind}");
    }
    // An answer to a reader is kept, so who may not read is asked anew.
    let r = rig(false).await;
    r.app.behind(std::net::Ipv4Addr::LOCALHOST, word());
    r.person.hide(true);
    for (host, path) in &asks {
        let a = r.request_as(host, path, Some(&r.cookie)).await;
        assert_eq!(a.status(), 403, "{host}{path}");
    }
}

#[tokio::test]
async fn private_repo_signed_out_stays_behind_the_sign_in() {
    // The sign-in gate stays for private repositories, for the page and
    // for the JSON, and the releases pair is no longer exempt: the
    // owner's ruling answers them behind the repository's rule too.
    let r = rig(false).await;
    for path in [
        "/factory/acme-web/releases.json",
        "/factory/acme-web/milestones.json",
    ] {
        let (status, body) = r.send(path, None).await;
        assert_eq!(status, 401, "{path}: {body}");
        assert_eq!(body["title"], "sign in first", "{path}");
    }
    for path in ["/factory/acme-web/releases", "/factory/acme-web"] {
        let (status, body) = r.send(path, None).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert!(
            is_sign_in(&body),
            "{path} answered the page, not the sign-in"
        );
    }
}

#[tokio::test]
async fn no_answer_from_github_answers_no_page() {
    // The check fails closed, as the Obeya gate does: what GitHub cannot
    // tells answers no page. A signed-in person whose standing GitHub
    // cannot tells gets no page at all, and a visitor with no session
    // meets the gate's own answer, the sign-in's, never the page.
    let unreachable = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    let r = rig(false).await;
    r.person.standing_fails(Some(unreachable.clone()));
    for path in ["/factory/acme-web", "/factory/acme-web/releases.json"] {
        let (status, body) = r.send(path, Some(&r.cookie)).await;
        assert_eq!(status, 502, "{path}: {body}");
    }
    let r = just_started(true).await;
    r.gate.fail_facts(Some(unreachable));
    r.read_ahead().await;
    // With no word from GitHub no page of the repository answers: the
    // visitor meets the gate's own answer, as before the rule.
    let (status, body) = r.send("/factory/acme-web/releases", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(
        is_sign_in(&body),
        "the releases page answered on a guess: {body}"
    );
    let (status, body) = r.send("/factory/acme-web/milestones.json", None).await;
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["title"], "sign in first", "{body}");
}

#[tokio::test]
async fn pages_that_name_no_factory_stay_behind_the_sign_in() {
    // The rule reads a factory's repository; a page that names no factory
    // has none to read, and the sign-in's gate keeps it, as before.
    let r = rig(true).await;
    for path in ["/", "/usage.json"] {
        let (status, body) = r.send(path, None).await;
        if path == "/usage.json" {
            assert_eq!(status, 401, "{path}: {body}");
            assert_eq!(body["title"], "sign in first", "{path}");
        } else {
            assert_eq!(status, 200, "{path}: {body}");
            assert!(
                is_sign_in(&body),
                "{path} answered the page, not the sign-in"
            );
        }
    }
}

#[tokio::test]
async fn the_kept_public_word_asks_the_site_once() {
    // The budget law: the facts are asked once, before the pages are.
    let r = rig(true).await;
    for _ in 0..2 {
        let (status, body) = r.send("/factory/acme-web", None).await;
        assert_eq!(status, 200, "{body}");
        assert!(!is_sign_in(&body), "the page answered the sign-in");
    }
    assert_eq!(r.gate.page_facts_asks(), 1, "the site was asked again");
}

#[tokio::test]
async fn an_unclear_answer_opens_no_page_and_is_not_asked_again_at_once() {
    // No answer is no page, and no page asks for another one.
    let unreachable = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    let r = just_started(true).await;
    r.gate.fail_facts(Some(unreachable));
    r.read_ahead().await;
    for _ in 0..2 {
        let (status, body) = r.send("/factory/acme-web", None).await;
        assert_eq!(status, 200, "{body}");
        assert!(is_sign_in(&body), "the page answered on a guess: {body}");
    }
    assert_eq!(r.gate.page_facts_asks(), 1, "it was asked again");
}

// --- How long a stream lasts ---------------------------------------------------

const CHAT: &str = "chat.example.org";
/// What a line says that is written once a stream's time is over.
const LATER: &str = "written later";

/// The streams of the factory: the chat's, a ticket's and the usage's.
fn streams() -> [(&'static str, &'static str); 3] {
    [
        (CHAT, "/api/acme-web/events?viewer=wa"),
        (LANDING, "/api/acme-web/ticket/1/events"),
        (LANDING, "/factory/acme-web/live"),
    ]
}

impl Rig {
    /// Each of [`streams`] opened with `cookie`, past its first bytes.
    async fn open_streams(&self, cookie: &str) -> Vec<Incoming> {
        let mut open = Vec::new();
        for (host, path) in streams() {
            let resp = self.request_as(host, path, Some(cookie)).await;
            assert_eq!(resp.status(), 200, "{path}");
            let mut body = resp.into_body();
            body.frame().await.expect("its first bytes").unwrap();
            open.push(body);
        }
        // What each still sends at its opening is on its way by now.
        tokio::time::sleep(Duration::from_millis(300)).await;
        open
    }

    /// Something for every stream to say.
    fn news(&self) {
        self.app.note(FACTORY, LATER);
        self.app.tickets_changed(FACTORY, &[1]);
        let _ = self.app.board().live.send(());
    }
}

/// What `body` still gives within `secs` seconds, and whether it ended.
async fn rest_of(body: &mut Incoming, secs: u64) -> (String, bool) {
    let mut text = String::new();
    let all = async {
        while let Some(Ok(frame)) = body.frame().await {
            if let Ok(data) = frame.into_data() {
                text.push_str(&String::from_utf8_lossy(&data));
            }
        }
    };
    let wait = Duration::from_secs(secs);
    let ended = tokio::time::timeout(wait, all).await.is_ok();
    (text, ended)
}

/// Each stream of `open` ends within the 15 seconds from one look to the
/// next, between two events, and says none of the news.
async fn all_end(r: &Rig, open: Vec<Incoming>) {
    ends_of(r, streams().map(|(_, path)| path).into_iter().zip(open)).await;
}

async fn ends_of(r: &Rig, open: impl Iterator<Item = (&'static str, Incoming)>) {
    r.news();
    let mut on = Vec::new();
    for (path, mut body) in open {
        let (text, ended) = rest_of(&mut body, 17).await;
        let told = text.contains(LATER);
        let whole = text.is_empty() || text.ends_with("\n\n");
        if !ended || told || !whole {
            on.push(format!("{path} (ended: {ended}, told: {told})"));
        }
    }
    assert!(on.is_empty(), "these went on: {on:?}");
}

/// A window whose person is signed in and may read goes on.
#[tokio::test]
async fn a_stream_goes_on_while_its_session_lives() {
    let r = rig(false).await;
    let mut open = r.open_streams(&r.cookie).await;
    r.news();
    let (text, ended) = rest_of(&mut open[0], 2).await;
    assert!(!ended && text.contains(LATER), "{text}");
    for body in &mut open[1..] {
        assert!(!rest_of(body, 2).await.1);
    }
}

#[tokio::test]
async fn a_stream_ends_with_the_sign_out() {
    let r = rig(false).await;
    let open = r.open_streams(&r.cookie).await;
    r.auth.sign_out(Some(&r.cookie), net::now());
    let (status, _) = r
        .send("/factory/acme-web/usage.json", Some(&r.cookie))
        .await;
    assert_eq!(status, 401);
    all_end(&r, open).await;
}

#[tokio::test]
async fn a_stream_ends_with_its_persons_token() {
    let r = rig(false).await;
    let ends = net::now() + 3;
    let short = Person::signed_in(READER.into(), "1".into(), "gho_fakeuser".into(), ends);
    let _ = r.world.clone().person(short.key(), READER);
    let id = r.auth.session_for(short, net::now()).unwrap();
    let open = r.open_streams(&format!("industry_session={id}")).await;
    while net::now() < ends {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    all_end(&r, open).await;
}

/// A stream that nobody is signed in for goes on while the kept word says
/// that the repository is public, and ends once it does not. It asks the
/// code host nothing. The chat's does not open.
#[tokio::test]
async fn a_stream_of_nobody_signed_in_ends_with_the_public_word() {
    let r = rig(true).await;
    let (host, chats) = streams()[0];
    let resp = r.request_as(host, chats, None).await;
    assert_eq!(resp.status(), 401, "{chats}");
    let (host, path) = streams()[2];
    let resp = r.request_as(host, path, None).await;
    assert_eq!(resp.status(), 200, "{path}");
    let mut body = resp.into_body();
    body.frame().await.expect("its first bytes").unwrap();
    let calls = || -> u32 { r.gate.pass.meter().iter().map(|m| m.calls).sum() };
    let before = calls();
    assert!(!rest_of(&mut body, 1).await.1, "{path} ended");
    assert_eq!(calls(), before, "a stream asked");
    // The settings name another repository, whose word is not read yet.
    r.app.set_known(Known {
        factories: [FACTORY.to_string()].into(),
        repos: BTreeMap::from([(FACTORY.to_string(), "acme/other".to_string())]),
        endpoints: Vec::new(),
    });
    ends_of(&r, [(path, body)].into_iter()).await;
    assert_eq!(calls(), before, "a stream asked");
}

/// The stream of a factory without a chat goes on while its person is one
/// of the labellers.
#[tokio::test]
async fn a_stream_of_a_factory_without_a_chat_ends_with_its_labeller() {
    let r = rig(false).await;
    r.app.set_known(Known {
        factories: [FACTORY, ALONE].map(str::to_owned).into(),
        repos: BTreeMap::from([(FACTORY.to_string(), REPO.to_string())]),
        endpoints: Vec::new(),
    });
    r.labellers(READER);
    let path = "/factory/acme-api/live";
    let resp = r.request(path, Some(&r.cookie)).await;
    assert_eq!(resp.status(), 200);
    let mut body = resp.into_body();
    body.frame().await.expect("its first bytes").unwrap();
    assert!(!rest_of(&mut body, 1).await.1, "it ended");
    r.labellers("mona");
    ends_of(&r, [(path, body)].into_iter()).await;
}

/// The person's standing is asked again once the kept word is old, so this
/// takes the five minutes a word is kept.
#[tokio::test]
#[ignore = "takes five minutes"]
async fn a_stream_ends_once_its_person_may_not_read() {
    let r = rig(false).await;
    let open = r.open_streams(&r.cookie).await;
    r.person.hide(true);
    tokio::time::sleep(Duration::from_secs(305)).await;
    let (status, _) = r
        .send("/factory/acme-web/usage.json", Some(&r.cookie))
        .await;
    assert_eq!(status, 403);
    all_end(&r, open).await;
}

// --- A factory without a chat ---------------------------------------------------

/// A factory of the settings that has no chat here answers its pages and
/// files to its labellers, however their login is spelled, and to nobody
/// else.
#[tokio::test]
async fn a_factory_without_a_chat_answers_its_pages_to_its_labellers() {
    let r = rig(false).await;
    let known = |repos: &[(&str, &str)]| Known {
        factories: [FACTORY, ALONE].map(str::to_owned).into(),
        repos: repos
            .iter()
            .map(|(f, repo)| ((*f).to_owned(), (*repo).to_owned()))
            .collect(),
        endpoints: Vec::new(),
    };
    r.app.set_known(known(&[(FACTORY, REPO)]));
    let own = ["", "/usage.json", "/live"].map(|page| format!("/factory/{ALONE}{page}"));
    let mut paths: Vec<(&str, String)> = own.iter().map(|p| (LANDING, p.clone())).collect();
    paths.extend(pages().map(|p| (LANDING, p.replace(FACTORY, ALONE))));
    paths.extend(
        ["chat/", "api/"]
            .iter()
            .zip(["", "/ticket/1"])
            .map(|(at, page)| (LANDING, format!("/{at}{ALONE}{page}"))),
    );
    paths.extend(["lines", "events", "waits"].map(|p| (CHAT, format!("/api/{ALONE}/{p}"))));
    let refused = async |why: &str| {
        for (host, path) in &paths {
            let resp = r.request_as(host, path, Some(&r.cookie)).await;
            assert_eq!(resp.status(), 403, "{why}: {host}{path}");
            let body = resp.into_body().collect().await.unwrap().to_bytes();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["title"], NOT_A_LABELLER, "{why}: {path}");
        }
    };
    refused("no list").await;
    r.labellers("");
    refused("nobody").await;
    r.labellers("mona jules-two");
    refused("others").await;
    let (status, body) = r.send("/factory/acme-web", Some(&r.cookie)).await;
    assert_eq!(status, 200, "the factory beside it: {body}");

    r.labellers("mona Jules");
    for (host, path) in &paths {
        let status = r.request_as(host, path, Some(&r.cookie)).await.status();
        assert_ne!(status, 403, "{path}");
        assert!(status == 200 || !own.contains(path), "{path}: {status}");
    }
    // Nobody signed in meets the sign-in.
    let (status, body) = r.send(&own[0], None).await;
    assert!(status == 200 && is_sign_in(&body), "{status}: {body}");
    let (status, _) = r.send(&own[1], None).await;
    assert_eq!(status, 401);
    // With a chat its pages follow its repository, whoever labels.
    r.app
        .set_known(known(&[(FACTORY, REPO), (ALONE, "acme/acme-api")]));
    let status = r.request(&own[0], Some(&r.cookie)).await.status();
    assert!(!status.is_success(), "{status}");
}

/// Whoever is not signed in is answered at once from what the workshop
/// last read, however long the code host takes.
#[tokio::test]
async fn signed_out_every_name_is_answered_at_once() {
    let r = rig(false).await;
    *r.gate.takes.lock().unwrap() = Duration::from_secs(2);
    for name in ["ghost", FACTORY] {
        let began = Instant::now();
        let (status, body) = r.send(&format!("/factory/{name}"), None).await;
        assert_eq!(status, 200, "{name}");
        assert!(is_sign_in(&body), "{name}: {body}");
        let took = began.elapsed();
        assert!(took < Duration::from_secs(1), "{name} took {took:?}");
    }
}

/// Requests of one moment share one read of a repository's public word.
#[tokio::test]
async fn requests_of_one_moment_share_one_read_of_the_public_word() {
    let r = Arc::new(rig(true).await);
    *r.gate.takes.lock().unwrap() = Duration::from_millis(300);
    let mut asks = tokio::task::JoinSet::new();
    for _ in 0..40 {
        let r = Arc::clone(&r);
        asks.spawn(async move { r.send("/factory/acme-web", None).await.0 });
    }
    while let Some(status) = asks.join_next().await {
        assert_eq!(status.unwrap(), 200);
    }
    let reads = r.gate.page_facts_asks();
    assert!(reads <= 1, "{reads} reads");
}

/// No request of somebody not signed in reads the code host, whatever the
/// page, how often, and whatever the last read came to.
#[tokio::test]
async fn signed_out_no_request_reads_the_code_host() {
    let unreachable = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    for (public, fails) in [(true, false), (false, false), (true, true)] {
        let r = rig(public).await;
        r.gate.fail_facts(fails.then(|| unreachable.clone()));
        let calls = |r: &Rig| -> u32 { r.gate.pass.meter().iter().map(|m| m.calls).sum() };
        let before = calls(&r);
        for path in pages() {
            for _ in 0..3 {
                r.send(path, None).await;
            }
        }
        assert_eq!(calls(&r), before, "public: {public}, fails: {fails}");
    }
}

/// Before the first word is read a page shows the sign-in and a file its
/// refusal, at once and never an error; then the page of a public
/// repository answers.
#[tokio::test]
async fn right_after_a_start_the_sign_in_stands_until_the_word_is_read() {
    let r = just_started(true).await;
    let (answer, held) = channel();
    *r.gate.held.lock().unwrap() = Some(held);
    tokio::spawn(Arc::clone(&r.app).keep_public_words(r.sites()));
    let (status, body) = r.send("/factory/acme-web", None).await;
    assert!(status == 200 && is_sign_in(&body), "{status}: {body}");
    let (status, body) = r.send("/factory/acme-web/milestones.json", None).await;
    assert_eq!((status, &body["title"]), (401, &"sign in first".into()));
    drop(answer);
    let until = Instant::now() + Duration::from_secs(20);
    while is_sign_in(&r.send("/factory/acme-web", None).await.1) {
        assert!(Instant::now() < until, "the page never answered");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// With a private repository the pages answer somebody not signed in with
/// the gate's own answer: its status, headers and body.
#[tokio::test]
async fn signed_out_the_pages_of_a_private_repository_give_the_gates_answer() {
    let r = rig(false).await;
    for path in pages() {
        let mut answers = Vec::new();
        for name in [FACTORY, "gone-web"] {
            let resp = r.request(&path.replace(FACTORY, name), None).await;
            let status = resp.status();
            let mut headers: Vec<(String, String)> = resp
                .headers()
                .iter()
                // The tag is made of the body, which holds the name.
                .filter(|(k, _)| *k != "date" && *k != "etag")
                .map(|(k, v)| (k.to_string(), format!("{v:?}")))
                .collect();
            headers.sort();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let body = String::from_utf8_lossy(&bytes).replace(name, "<name>");
            answers.push((status, headers, body));
        }
        assert_eq!(answers[0], answers[1], "{path}");
    }
}

/// A read gives its site a deadline, less than thirty seconds away, and on
/// a site that keeps to it no thread is left when the read has ended. The
/// site's clock runs thirty times as fast here.
#[tokio::test]
async fn a_read_of_the_public_word_ends_at_its_deadline() {
    let r = just_started(true).await;
    let (threads, given) = (Arc::new(()), Arc::new(Mutex::new(Vec::new())));
    let (held, times) = (Arc::downgrade(&threads), Arc::clone(&given));
    let until = move |pass: &PassSite, until: At| {
        let secs = until.secs() - net::now();
        times.lock().unwrap().push(secs);
        let held = held.clone();
        let wait = move |_: &dyn Site, _: &Actor, _: Caller| {
            let _here = held.upgrade();
            std::thread::sleep(Duration::from_secs(secs.unsigned_abs()) / 30);
            Err(Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            })
        };
        let hooks = Hooks {
            code_host: Some(Arc::new(wait)),
            ..Hooks::default()
        };
        Arc::new(PassSite::with(Arc::new(pass.clone()), hooks)) as Arc<dyn Site>
    };
    let hooks = Hooks {
        until: Some(Arc::new(until)),
        ..Hooks::default()
    };
    let site: Arc<dyn Site> = Arc::new(PassSite::with(r.gate.site(), hooks));
    let sites = BTreeMap::from([(FACTORY.to_owned(), site)]);
    r.app.read_public_words(&sites).await;
    assert_eq!(Arc::strong_count(&threads), 1, "a thread is left");
    let given = given.lock().unwrap().clone();
    assert!(matches!(given[..], [27..=28]), "{given:?}");
    assert_eq!(r.gate.page_facts_asks(), 0, "it went past the deadline");
}

/// What the site says to the App's own credential says nothing of the
/// person: the page is not answered, nothing is kept and they stay signed
/// in. Their own token refused signs them out.
#[tokio::test]
async fn the_apps_refused_credential_signs_nobody_out() {
    let r = rig(false).await;
    let path = "/factory/acme-web/releases.json";
    for refused in [Outcome::SignedOut, Outcome::Forbidden] {
        *r.person.app.lock().unwrap() = Some(refused);
        let (status, body) = r.send(path, Some(&r.cookie)).await;
        assert_eq!(status, 502, "{body}");
    }
    *r.person.app.lock().unwrap() = None;
    let (status, body) = r.send(path, Some(&r.cookie)).await;
    assert_eq!(status, 200, "{body}");

    let r = rig(false).await;
    r.person.fail_facts(Some(Outcome::SignedOut));
    let (status, body) = r.send(path, Some(&r.cookie)).await;
    assert_eq!(status, 401, "{body}");
    r.person.fail_facts(None);
    let (status, body) = r.send(path, Some(&r.cookie)).await;
    assert_eq!(status, 401, "{body}");
}

/// A repository the site forbids to the person as themselves is refused to
/// them, and their sign-in stays: nothing of it is kept.
#[tokio::test]
async fn a_person_who_is_forbidden_a_repository_stays_signed_in() {
    let r = rig(false).await;
    let path = "/factory/acme-web/releases.json";
    r.person.fail_facts(Some(Outcome::Forbidden));
    let (status, body) = r.send(path, Some(&r.cookie)).await;
    assert_eq!(status, 403, "{body}");
    r.person.fail_facts(None);
    let (status, body) = r.send(path, Some(&r.cookie)).await;
    assert_eq!(status, 200, "{body}");
}

/// What the site said of a person is kept for their sign-in alone: each reads
/// its own answer.
#[tokio::test]
async fn each_sign_in_of_a_login_reads_its_own_answer() {
    let r = rig(false).await;
    let ends = net::now() + 3600;
    let other = Person::signed_in(READER.into(), "2".into(), "gho_other".into(), ends);
    *r.person.hidden_from.lock().unwrap() = Some(PersonKey::new(other.key().to_owned()));
    let id = r.auth.session_for(other, net::now()).unwrap();
    let second = format!("industry_session={id}");
    let path = "/factory/acme-web/releases.json";
    for _ in 0..2 {
        for (cookie, wanted) in [(&r.cookie, 200), (&second, 403)] {
            let (status, body) = r.send(path, Some(cookie)).await;
            assert_eq!(status, wanted, "{body}");
        }
    }
}

/// A person asks for a page of the factory while the code host is slow, and
/// their browser goes before the answer. The question goes on: whoever asks
/// for a page next waits for the same answer, and no second one is asked.
#[tokio::test]
async fn a_question_outlasts_the_browser_that_began_it() {
    let r = rig(false).await;
    let before = r.person.asked.load(SeqCst);
    let (answer, held) = channel();
    *r.person.held.lock().unwrap() = Some(held);
    let mut browser = r.asks_alone("/factory/acme-web/releases.json").await;
    while r.person.held.lock().unwrap().is_some() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    browser.shutdown().await.unwrap();
    // The server has let go of the request once it closes its own end.
    let mut said = Vec::new();
    let _ = browser.read_to_end(&mut said).await;
    assert!(said.is_empty(), "it was answered before the code host was");
    let release = async { drop(answer) };
    let (status, ()) = tokio::join!(r.reads(&r.cookie), release);
    assert_eq!(status, 200);
    assert_eq!(r.person.asked.load(SeqCst) - before, 1, "the questions");
}

// --- The end of a sign-in, with the workshop's own lender ---------------------

const NEVER: i64 = i64::MAX;

/// A token that runs out while the code host is asked ends its own sign-in.
/// The same account's in another browser has a token of its own and stays.
#[tokio::test]
async fn a_token_that_runs_out_during_an_ask_ends_its_own_sign_in() {
    let r = rig(false).await;
    let (other, _) = r.signs_in(READER, "2", NEVER, None);
    assert_eq!(r.reads(&other).await, 200);
    let ends = net::now() + 2;
    let (short, _) = r.signs_in(READER, "2", ends, None);
    let (answer, held) = channel();
    *r.person.held.lock().unwrap() = Some(held);
    let ask = async {
        while net::now() < ends {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        drop(answer);
    };
    let (status, ()) = tokio::join!(r.reads(&short), ask);
    assert_eq!(status, 401);
    assert_eq!(r.reads(&other).await, 200, "the other sign-in went");
}

/// The same in the middle of a press: the page still took the person.
#[tokio::test]
async fn a_token_that_runs_out_during_a_press_ends_its_own_sign_in() {
    let r = rig(false).await;
    let (other, _) = r.signs_in(READER, "2", NEVER, None);
    // The token has to last until the press is under way. Where the machine
    // was too slow for that, a longer one is tried.
    for lasts in [2, 10, 60] {
        let ends = net::now() + lasts;
        let (short, _) = r.signs_in(READER, "2", ends, None);
        let read = r.reads(&short).await;
        let (answer, held) = channel();
        *r.person.held.lock().unwrap() = Some(held);
        let ask = async {
            while net::now() < ends {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            drop(answer);
        };
        let ((status, said), ()) = tokio::join!(r.press(&short), ask);
        assert_eq!(status, 401, "{said}");
        let pressed = r.person.held.lock().unwrap().take().is_none();
        assert_eq!(r.reads(&other).await, 200, "the other sign-in went");
        if pressed {
            assert_eq!(read, 200);
            return;
        }
    }
    panic!("it never pressed");
}

/// A refusal of one account says nothing of another, in the same browser or in
/// another, also where the second took the first one's place while it was asked
/// about.
#[tokio::test]
async fn a_refusal_of_an_account_leaves_another_accounts_sign_in() {
    for same_browser in [true, false] {
        let r = Arc::new(rig(false).await);
        let (first, key) = r.signs_in(READER, "1", NEVER, None);
        let (answer, held) = channel();
        *r.person.held.lock().unwrap() = Some(held);
        let asked = tokio::spawn({
            let (r, first) = (Arc::clone(&r), first.clone());
            async move { r.reads(&first).await }
        });
        while r.person.held.lock().unwrap().is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let held = same_browser.then_some(&*first);
        let (second, _) = r.signs_in(READER, "2", NEVER, held);
        r.person.refused.lock().unwrap().push(key);
        drop(answer);
        assert_eq!(asked.await.unwrap(), 401, "same browser: {same_browser}");
        assert_eq!(r.reads(&second).await, 200, "same browser: {same_browser}");
        assert_eq!(r.reads(&first).await, 401, "same browser: {same_browser}");
    }
}

/// A sign-out while the code host is asked ends its own sign-in alone, for a
/// page and for a stream: the question is lent no token after it, so none was
/// refused.
#[tokio::test]
async fn a_sign_out_during_an_ask_ends_no_other_browser() {
    for path in ["/factory/acme-web/releases.json", "/factory/acme-web/live"] {
        let r = Arc::new(rig(false).await);
        let (other, _) = r.signs_in(READER, "2", NEVER, None);
        let (own, _) = r.signs_in(READER, "2", NEVER, None);
        let (answer, held) = channel();
        *r.person.held.lock().unwrap() = Some(held);
        let asked = tokio::spawn({
            let (r, own) = (Arc::clone(&r), own.clone());
            async move { r.request(path, Some(&own)).await.status() }
        });
        while r.person.held.lock().unwrap().is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        r.auth.sign_out(Some(&own), net::now());
        drop(answer);
        assert_eq!(asked.await.unwrap(), 401, "{path}");
        assert_eq!(r.reads(&other).await, 200, "the other browser went: {path}");
        assert_eq!(r.reads(&own).await, 401, "{path}");
    }
}

/// An account keeps its number when its login is changed: a refusal ends
/// each sign-in of it, under the old login and the new, in every browser.
#[tokio::test]
async fn a_refusal_ends_the_account_under_each_of_its_logins() {
    let r = rig(false).await;
    let (old, key) = r.signs_in(READER, "2", NEVER, None);
    let (new, _) = r.signs_in("jules-renamed", "2", NEVER, None);
    assert_eq!(r.reads(&new).await, 200);
    r.person.refused.lock().unwrap().push(key);
    assert_eq!(r.reads(&old).await, 401);
    assert_eq!(r.reads(&new).await, 401, "the new login's sign-in stayed");
}
