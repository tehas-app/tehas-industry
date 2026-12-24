//! The workshop's read gate (tehas-app/tehas-industry#2943): a page or a
//! file of a factory follows that factory's repository, the way the Obeya
//! room's check does. A public repository answers its pages without a
//! sign-in; a private one answers a signed-in person who may read the
//! repository, refuses one who may not, and answers no page when GitHub
//! cannot tell. The releases view and its JSON follow their repository
//! too, by the owner's ruling on the ticket's open question.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use port_site::callers;
use serde_json::Value;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{AccountKind, Actor, Outcome, Passing, PortName, Sent, Site, Standing};
use testing::TestDir;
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

const READER: &str = "jules";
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
/// read answers that too.
#[derive(Clone)]
struct GateSite {
    pass: Arc<crate::ports_forward::PassSite>,
    facts: Arc<Mutex<Option<Outcome>>>,
    standing_fails: Arc<Mutex<Option<Outcome>>>,
}

impl GateSite {
    fn new(inner: Arc<dyn Site>) -> GateSite {
        let facts: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let standing_fails: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let mut hooks = crate::ports_forward::Hooks::default();
        {
            let facts = Arc::clone(&facts);
            hooks.code_host = Some(Arc::new(move |site: &dyn Site, by, c| {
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
        let fails = Arc::clone(&standing_fails);
        hooks.identity = Some(Arc::new(move |site: &dyn Site, by, c| {
            if let Some(o) = fails.lock().unwrap().clone() {
                return Err(o);
            }
            site.identity(by, c)
        }));
        hooks.until = Some(Arc::new(|pass, _until| Arc::new(pass.clone())));
        GateSite {
            pass: Arc::new(crate::ports_forward::PassSite::with(inner, hooks)),
            facts,
            standing_fails,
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
    _world: World,
    addr: SocketAddr,
    app: Arc<App>,
    person: GateSite,
    gate: GateSite,
    cookie: String,
}

/// The workshop with one factory on, its tickets and milestones set, and
/// jules signed in on the landing site; `public` says whether GitHub says
/// the repository is public.
async fn rig(public: bool) -> Rig {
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
        }],
        Default::default(),
    );
    let id = auth.session_for(reader, net::now()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::clone(&app).serve(listener));
    Rig {
        dir,
        _world: world,
        addr,
        app,
        person,
        gate,
        cookie: format!("industry_session={id}"),
    }
}

impl Rig {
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

    async fn request(&self, path: &str, cookie: Option<&str>) -> Response<Incoming> {
        self.request_on(LANDING, path, cookie).await
    }

    async fn request_on(&self, host: &str, path: &str, cookie: Option<&str>) -> Response<Incoming> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method("GET")
            .uri(path)
            .header("host", host);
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
    let r = rig(true).await;
    r.gate.fail_facts(Some(unreachable));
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
    // The budget law: two anonymous reads of one page ask the facts once.
    let r = rig(true).await;
    for _ in 0..2 {
        let (status, body) = r.send("/factory/acme-web", None).await;
        assert_eq!(status, 200, "{body}");
        assert!(!is_sign_in(&body), "the page answered the sign-in");
    }
    assert_eq!(r.gate.page_facts_asks(), 1, "the site was asked again");
}

#[tokio::test]
async fn an_unclear_answer_is_not_kept() {
    // No answer is no page and no kept word: each read asks again.
    let unreachable = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    let r = rig(true).await;
    r.gate.fail_facts(Some(unreachable));
    for _ in 0..2 {
        let (status, body) = r.send("/factory/acme-web", None).await;
        assert_eq!(status, 200, "{body}");
        assert!(is_sign_in(&body), "the page answered on a guess: {body}");
    }
    assert_eq!(r.gate.page_facts_asks(), 2, "an unclear answer was kept");
}

// --- A factory without a chat ---------------------------------------------------

const CHAT: &str = "chat.example.org";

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
            let resp = r.request_on(host, path, Some(&r.cookie)).await;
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
        let status = r.request_on(host, path, Some(&r.cookie)).await.status();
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
