//! Who may read a factory's repository, at the program's socket
//! (tehas-app/tehas-industry#2943). What the workshop shows of a public
//! repository answers without a sign-in, by a word that is read ahead. All
//! else asks for a person, whom the code host lets read it. An answer, and a
//! stream that is open, ends with the sign-in, with the right and with the
//! public word, and a refusal ends the sign-ins it is of and no other.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::Response;
use hyper::body::Incoming;
use port_site::callers;
use serde_json::json;
use tehas_adapter_api::site::Lender;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AccountKind, Actor, At, Caller, Outcome, Passing, PortName, Sent, Site, Standing,
};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::Moment;
use workshop::web::{App, Chatless, NOT_A_LABELLER};
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::Sink;
use workshop_sync::milestones::Setup as MilestoneSetup;
use workshop_sync::ticket_chat::Setup as TicketSetup;
use workshop_sync::{Known, Store};

use crate::doors::{Answer, Doors, send};
use crate::inside_reads::set_live;
use crate::ports_forward::{Hooks, PassSite};
use crate::support::{FACTORY, LANDING, OFF as ALONE, Quiet, REPO};

const READER: &str = "jules";
/// The word of the host's proxy, which counts once a workshop knows it.
const WORD: &str = "5ecre7";
/// Every read of the factory `f` on the socket.
fn reads_of(f: &str) -> Vec<String> {
    let routes = crate::inside_calls::routes().into_iter();
    let own = routes.filter(|(method, path)| method == "GET" && path.contains("{f}"));
    let own = own.map(|(_, path)| path.replace("{f}", f).replace("{n}", "1"));
    own.chain([live_of(f)]).collect()
}

fn releases_of(f: &str) -> String {
    format!("/v1/f/{f}/releases")
}

/// The live numbers of the factory `f`.
fn live_of(f: &str) -> String {
    format!("/v1/live?factory={f}")
}

/// The site under the gate: while `facts` holds an outcome, every facts
/// read answers it, as GitHub answers a call it cannot: the App's read of
/// a page's public word and the person's own read of a repository it may
/// hide from them alike. While `app` holds one, the App's identity does. With
/// a `lender` a person's call goes with the token it lends, as the adapter host's does:
/// none lent, or one of `refused`, and the call is signed out.
#[derive(Clone)]
struct GateSite {
    lender: Arc<Mutex<Option<Arc<dyn Lender>>>>,
    refused: Arc<Mutex<Vec<String>>>,
    pass: Arc<PassSite>,
    facts: Arc<Mutex<Option<Outcome>>>,
    app: Arc<Mutex<Option<Outcome>>>,
    /// How long each read of the facts takes.
    takes: Arc<Mutex<Duration>>,
    /// The next read of the facts waits until the other end is dropped.
    held: Arc<Mutex<Option<Receiver<()>>>>,
}

impl GateSite {
    fn new(inner: Arc<dyn Site>) -> GateSite {
        let facts: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let takes: Arc<Mutex<Duration>> = Arc::default();
        let held: Arc<Mutex<Option<Receiver<()>>>> = Arc::default();
        let lender: Arc<Mutex<Option<Arc<dyn Lender>>>> = Arc::default();
        let refused: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut hooks = Hooks::default();
        {
            let (lender, refused) = (Arc::clone(&lender), Arc::clone(&refused));
            let facts = Arc::clone(&facts);
            let takes = Arc::clone(&takes);
            let held = Arc::clone(&held);
            hooks.code_host = Some(Arc::new(move |site: &dyn Site, by, c| {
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
        let app: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let ours = Arc::clone(&app);
        hooks.identity = Some(Arc::new(move |site: &dyn Site, by, c| {
            if let (Actor::Ours(_), Some(o)) = (by, ours.lock().unwrap().clone()) {
                return Err(o);
            }
            site.identity(by, c)
        }));
        hooks.until = Some(Arc::new(|pass, _until| Arc::new(pass.clone())));
        GateSite {
            lender,
            refused,
            pass: Arc::new(PassSite::with(inner, hooks)),
            facts,
            app,
            takes,
            held,
        }
    }

    /// Every read of the repository's facts as the App answered `o`.
    fn fail_facts(&self, o: Option<Outcome>) {
        *self.facts.lock().unwrap() = o;
    }
    fn hide(&self, hidden: bool) {
        self.fail_facts(hidden.then_some(Outcome::NotFound));
    }
    /// The next read of the facts waits until what is given back is dropped.
    fn hold(&self) -> Sender<()> {
        let (answer, held) = channel();
        *self.held.lock().unwrap() = Some(held);
        answer
    }
    /// Waits until the read that [`GateSite::hold`] holds has begun.
    async fn until_asked(&self) {
        while self.held.lock().unwrap().is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    fn calls(&self) -> u32 {
        self.pass.meter().iter().map(|m| m.calls).sum()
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
    doors: Doors,
    app: Arc<App>,
    auth: Arc<Auth>,
    person: GateSite,
    gate: GateSite,
    /// The handle of the sign-in of [`READER`].
    reader: String,
}

/// The workshop with one factory on, its tickets and milestones set, and
/// jules signed in; `public` says whether GitHub says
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
    let doors = Doors::of(&app, dir.path());
    let reader = doors.handle(reader);
    Rig {
        dir,
        world,
        doors,
        app,
        auth,
        person,
        gate,
        reader,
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

    /// A sign-in as `account` under `login` with a token of its own, which is
    /// good until `ends`. Its handle, and its key.
    fn signs_in(&self, login: &str, account: &str, ends: i64) -> (String, String) {
        let token = format!("gho_fake{account}");
        let who = Person::signed_in(login.into(), account.into(), token, ends);
        let key = who.key().to_owned();
        let _ = self.world.clone().person(&key, login);
        // It was made an hour ago: a token about to end opens no sign-in.
        let mut then = Moment::now();
        then.wall -= 3600;
        let handle = self.app.people().open(who, then).unwrap();
        (handle.expose().to_owned(), key)
    }

    /// Holds the ticket, as the page's press does: the status and the kind.
    async fn press(&self, handle: &str) -> (u16, String) {
        let ask = ("POST", LANDING, "/api/acme-web/ticket/1/act");
        let hold = r#"{"kind":"hold","reason":"wait"}"#;
        let got = self.doors.ask(ask, Some(handle), &[], hold).await;
        got.refusal()
    }

    /// What `path` answers the sign-in of the handle `who`, or nobody.
    async fn get(&self, path: &str, who: Option<&str>) -> Answer {
        self.doors.get(path, who).await
    }

    /// What the releases of the factory answer the sign-in of `handle`: the
    /// status, and the kind of a refusal.
    async fn reads(&self, handle: &str) -> (u16, String) {
        self.get(&releases_of(FACTORY), Some(handle))
            .await
            .refusal()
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
}

/// What [`Rig::reads`] says to who may read.
fn may() -> (u16, String) {
    (200, String::new())
}

fn refused(status: u16, kind: &str) -> (u16, String) {
    (status, kind.to_owned())
}

/// The paths of a factory at the people's address: a page, a data file beside
/// it, the releases and their file, and a ticket's page.
const PAGES: [&str; 6] = [
    "/factory/acme-web",
    "/factory/acme-web/milestones",
    "/factory/acme-web/milestones.json",
    "/factory/acme-web/releases",
    "/factory/acme-web/releases.json",
    "/f/acme-web/t/1",
];

/// Under a name the host's proxy serves, the pages and the chat's stream
/// follow the repository as under the workshop's own, at the people's address.
#[tokio::test]
async fn under_a_proxys_name_a_page_follows_its_repository_too() {
    let stream = format!("/api/{FACTORY}/events?viewer=wa");
    let mut asks: Vec<(&str, &str)> = PAGES.map(|p| ("industry.tehas", p)).into();
    asks.push(("chat.tehas", &stream));
    // `path` of `host`, asked with the proxy's word by who has a session there.
    async fn asked(r: &Rig, at: SocketAddr, host: &str, path: &str) -> Response<Incoming> {
        let person = Person::new(READER.into(), "gho_fakeuser".into());
        let _ = r.world.clone().person(person.key(), READER);
        let id = r.auth.session_for(person, net::now()).unwrap();
        let cookie = format!("industry_session={id}");
        let with = [
            (settings::bridge::CALLER_WORD, WORD),
            ("cookie", cookie.as_str()),
        ];
        let stream = TcpStream::connect(at).await.unwrap();
        send(stream, ("GET", host, path), &with, Empty::<Bytes>::new()).await
    }
    let address = async |r: &Rig| {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(Arc::clone(&r.app).serve(listener));
        at
    };
    let r = rig(false).await;
    let at = address(&r).await;
    // Before the workshop knows its proxy the name is none of its own.
    for (host, path) in &asks {
        let a = asked(&r, at, host, path).await;
        assert_eq!(a.status(), 404, "{host}{path}");
    }
    let word = || redact::Secret::new(WORD);
    r.app.behind(std::net::Ipv4Addr::LOCALHOST, word());
    for (host, path) in &asks {
        let a = asked(&r, at, host, path).await;
        assert_eq!(a.status(), 200, "{host}{path}");
        let kind = a.headers()["content-type"].to_str().unwrap();
        assert_eq!(kind == "text/event-stream", *path == stream, "{kind}");
    }
    let r = rig(false).await;
    let at = address(&r).await;
    r.app.behind(std::net::Ipv4Addr::LOCALHOST, word());
    r.person.hide(true);
    for (host, path) in &asks {
        let a = asked(&r, at, host, path).await;
        assert_eq!(a.status(), 403, "{host}{path}");
    }
}

#[tokio::test]
async fn the_kept_public_word_asks_the_site_once() {
    // The budget law: the facts are asked once, before the calls are.
    let r = rig(true).await;
    for _ in 0..2 {
        let got = r.get(&releases_of(FACTORY), None).await;
        assert_eq!(got.refusal(), may(), "{got:?}");
    }
    assert_eq!(r.gate.page_facts_asks(), 1, "the site was asked again");
}

/// A read that got no answer opens nothing to nobody signed in, and no call
/// of theirs asks for another one.
#[tokio::test]
async fn an_unclear_answer_opens_nothing_and_is_not_asked_again_at_once() {
    let unreachable = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    let r = just_started(true).await;
    r.gate.fail_facts(Some(unreachable));
    r.read_ahead().await;
    for _ in 0..2 {
        for path in ["/v1/f/acme-web/releases", "/v1/f/acme-web/milestones"] {
            let got = r.get(path, None).await;
            assert_eq!(got.refusal(), refused(401, "sign-in"), "{path}: {got:?}");
        }
        let live = r.get(&live_of(FACTORY), None).await;
        assert_eq!(live.status, 404, "{live:?}");
        let reads = r.get("/v1/people/reads/acme-web", None).await;
        assert_eq!(reads.json()["reads"], "no");
    }
    assert_eq!(r.gate.page_facts_asks(), 1, "it was asked again");
}

// --- How long a stream lasts ---------------------------------------------------

const CHAT: &str = "chat.example.org";
/// What a line of the chat says that is written once a stream's time is over.
const LATER: &str = "written later";
/// The requests in flight that the live line says then.
const FLIGHTS: u64 = 90_210;

/// A stream that is open, and which one it is.
type Open = (&'static str, Incoming);

/// The answer `got` of a stream, past its first bytes.
async fn begun(name: &'static str, got: Response<Incoming>) -> Open {
    assert_eq!(got.status(), 200, "{name}");
    let mut body = got.into_body();
    body.frame().await.expect("its first bytes").unwrap();
    (name, body)
}

impl Rig {
    /// The streams of the factory for the sign-in of `handle`, past their first
    /// bytes: the chat's, a ticket's and the live numbers'.
    async fn open_streams(&self, handle: &str) -> Vec<Open> {
        let mut open = Vec::new();
        for (name, path) in [
            ("chat", "/api/acme-web/events?viewer=wa"),
            ("ticket", "/api/acme-web/ticket/1/events"),
        ] {
            let ask = ("GET", CHAT, path);
            let none = Empty::<Bytes>::new();
            let got = self.doors.open(ask, Some(handle), &[], none).await;
            open.push(begun(name, got).await);
        }
        let live = self.doors.read(&live_of(FACTORY), Some(handle)).await;
        open.push(begun("live", live).await);
        // What each still sends at its opening is on its way by now.
        tokio::time::sleep(Duration::from_millis(300)).await;
        open
    }

    /// Something for every stream to say.
    fn news(&self) {
        self.app.note(FACTORY, LATER);
        self.app.tickets_changed(FACTORY, &[1]);
        set_live(&self.app, FLIGHTS);
    }
}

/// Whether `text` has a word of [`Rig::news`].
fn has_news(text: &str) -> bool {
    text.contains(LATER) || text.contains(&FLIGHTS.to_string())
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

/// Each of `open` ends within the 15 seconds from one look to the next, between
/// two events, and says none of the news.
async fn all_end(r: &Rig, open: Vec<Open>) {
    r.news();
    let mut on = Vec::new();
    for (name, mut body) in open {
        let (text, ended) = rest_of(&mut body, 17).await;
        let told = has_news(&text);
        let whole = text.is_empty() || text.ends_with("\n\n");
        if !ended || told || !whole {
            on.push(format!("{name} (ended: {ended}, told: {told})"));
        }
    }
    assert!(on.is_empty(), "these went on: {on:?}");
}

/// A stream whose person is signed in and may read goes on.
#[tokio::test]
async fn a_stream_goes_on_while_its_session_lives() {
    let r = rig(false).await;
    let open = r.open_streams(&r.reader).await;
    r.news();
    for (name, mut body) in open {
        let (text, ended) = rest_of(&mut body, 2).await;
        assert!(!ended, "{name}: {text}");
        // Nothing of the ticket has changed.
        assert_eq!(has_news(&text), name != "ticket", "{name}: {text}");
    }
}

#[tokio::test]
async fn a_stream_ends_with_the_sign_out() {
    let r = rig(false).await;
    let open = r.open_streams(&r.reader).await;
    assert_eq!(r.doors.sign_out(&r.reader).await.status, 204);
    assert_eq!(r.reads(&r.reader).await, refused(401, "signed-out"));
    all_end(&r, open).await;
}

#[tokio::test]
async fn a_stream_ends_with_its_persons_token() {
    let r = rig(false).await;
    let ends = net::now() + 3;
    let (short, _) = r.signs_in(READER, "1", ends);
    let open = r.open_streams(&short).await;
    while net::now() < ends {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    all_end(&r, open).await;
}

/// The live numbers of a factory are open to nobody signed in while the kept
/// word says that its repository is public, and end once it does not. They ask
/// the code host nothing. Those of every factory go on, and say no more of
/// this one. The chat's stream does not open.
#[tokio::test]
async fn a_stream_of_nobody_signed_in_ends_with_the_public_word() {
    let r = rig(true).await;
    let chat = r.get("/v1/f/acme-web/events", None).await;
    assert_eq!(chat.refusal(), refused(401, "sign-in"));
    let mut own = begun("live", r.doors.read(&live_of(FACTORY), None).await).await;
    let mut all = begun("all", r.doors.read("/v1/live", None).await).await;
    let before = r.gate.calls();
    r.news();
    for (name, body) in [&mut own, &mut all] {
        let (text, ended) = rest_of(body, 1).await;
        assert!(!ended && has_news(&text), "{name}: {text}");
        assert!(text.contains(FACTORY), "{name}: {text}");
    }
    assert_eq!(r.gate.calls(), before, "a stream asked");
    // The settings name another repository, whose word is not read yet.
    r.app.set_known(Known {
        factories: [FACTORY.to_string()].into(),
        repos: BTreeMap::from([(FACTORY.to_string(), "acme/other".to_string())]),
        endpoints: Vec::new(),
    });
    all_end(&r, vec![own]).await;
    let (text, ended) = rest_of(&mut all.1, 1).await;
    // Its requests are in the total of the two factories, which names none.
    let total = (2 * FLIGHTS).to_string();
    assert!(!ended && text.contains(&total), "{text}");
    assert!(!text.contains(FACTORY), "{text}");
    assert_eq!(r.gate.calls(), before, "a stream asked");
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
    let got = r.doors.read(&live_of(ALONE), Some(&r.reader)).await;
    let mut live = begun("live", got).await;
    assert!(!rest_of(&mut live.1, 1).await.1, "it ended");
    r.labellers("mona");
    all_end(&r, vec![live]).await;
}

/// Each ends once the kept word is old and the next one says that its person
/// may not read.
#[tokio::test]
async fn a_stream_ends_once_its_person_may_not_read() {
    let r = rig(false).await;
    let open = r.open_streams(&r.reader).await;
    r.person.hide(true);
    r.app.rights_run_out();
    assert_eq!(r.reads(&r.reader).await, refused(403, "not-a-reader"));
    all_end(&r, open).await;
}

// --- A factory without a chat ---------------------------------------------------

/// A factory of the settings that has no chat here is read by its labellers,
/// however their login is spelled, and by nobody else.
#[tokio::test]
async fn a_factory_without_a_chat_answers_its_labellers() {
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
    let asks = format!("/v1/people/reads/{ALONE}");
    let mut paths = reads_of(ALONE);
    paths.retain(|path| *path != asks);
    let shut = async |why: &str| {
        for path in &paths {
            let got = r.get(path, Some(&r.reader)).await;
            assert_eq!(got.status, 403, "{why}: {path}");
            assert_eq!(got.json()["title"], NOT_A_LABELLER, "{why}: {path}");
        }
        let got = r.get(&asks, Some(&r.reader)).await;
        assert_eq!(got.json()["reads"], "no", "{why}");
        let named = r.get("/v1/known", Some(&r.reader)).await;
        assert_eq!(named.json()["factories"], json!([FACTORY]), "{why}");
    };
    shut("no list").await;
    r.labellers("");
    shut("nobody").await;
    r.labellers("mona jules-two");
    shut("others").await;
    assert_eq!(r.reads(&r.reader).await, may(), "the factory beside it");

    r.labellers("mona Jules");
    for path in &paths {
        // It may be a stream, which has no end to read to.
        let status = r.doors.read(path, Some(&r.reader)).await.status();
        let want = match path.rsplit('/').next().unwrap() {
            "held" => 200,
            _ if *path == live_of(ALONE) => 200,
            // The chat's stream wants a window.
            "events" if !path.contains("/ticket/") => 400,
            // What the workshop does not have of it is not there.
            _ => 404,
        };
        assert_eq!(status, want, "{path}");
    }
    let got = r.get(&asks, Some(&r.reader)).await;
    assert_eq!(got.json()["reads"], "yes");
    let named = r.get("/v1/known", Some(&r.reader)).await;
    assert_eq!(named.json()["factories"], json!([ALONE, FACTORY]));
    // Nobody signed in is told what they are of a name that is none.
    for (path, none) in reads_of(ALONE).iter().zip(reads_of("ghost")) {
        let (got, none) = (r.get(path, None).await, r.get(&none, None).await);
        assert_eq!((got.status, got.body), (none.status, none.body), "{path}");
    }
    // With a chat it follows its repository, whoever labels.
    r.app
        .set_known(known(&[(FACTORY, REPO), (ALONE, "acme/acme-api")]));
    let got = r.get(&releases_of(ALONE), Some(&r.reader)).await;
    assert_eq!(got.refusal(), refused(503, "unavailable"));
}

/// Whoever is not signed in is answered at once from what the workshop
/// last read, however long the code host takes, and the same of a private
/// repository as of a name that is no factory.
#[tokio::test]
async fn signed_out_every_name_is_answered_at_once() {
    let r = rig(false).await;
    *r.gate.takes.lock().unwrap() = Duration::from_secs(2);
    for (path, none) in reads_of(FACTORY).iter().zip(reads_of("ghost")) {
        let began = Instant::now();
        let (own, none) = (r.get(path, None).await, r.get(&none, None).await);
        let took = began.elapsed();
        assert!(took < Duration::from_secs(1), "{path} took {took:?}");
        assert_eq!((own.status, &own.body), (none.status, &none.body), "{path}");
        let reads = own.json()["reads"] == "no";
        let shut = match own.status {
            200 => reads,
            404 => *path == live_of(FACTORY),
            _ => own.refusal() == refused(401, "sign-in"),
        };
        assert!(shut, "{path}: {own:?}");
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
        asks.spawn(async move { r.get(&releases_of(FACTORY), None).await.status });
    }
    while let Some(status) = asks.join_next().await {
        assert_eq!(status.unwrap(), 200);
    }
    let reads = r.gate.page_facts_asks();
    assert!(reads <= 1, "{reads} reads");
}

/// No read of somebody not signed in asks the code host, whichever it is, how
/// often, and whatever the last word came to.
#[tokio::test]
async fn signed_out_no_request_reads_the_code_host() {
    let unreachable = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    let routes = crate::inside_calls::routes().into_iter();
    let of_all = routes.filter(|(method, path)| method == "GET" && !path.contains("{f}"));
    let mut paths: Vec<String> = of_all.map(|(_, path)| path).collect();
    paths.extend(reads_of(FACTORY));
    for (public, fails) in [(true, false), (false, false), (true, true)] {
        let r = rig(public).await;
        r.gate.fail_facts(fails.then(|| unreachable.clone()));
        let before = r.gate.calls();
        for path in &paths {
            for _ in 0..3 {
                // It may be a stream, which has no end to read to.
                let _ = r.doors.read(path, None).await;
            }
        }
        // A question may go on beside its answer.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(r.gate.calls(), before, "public: {public}, fails: {fails}");
    }
}

/// Before the first word is read nobody signed in is refused, at once and never
/// with an error; then a public repository answers.
#[tokio::test]
async fn right_after_a_start_the_sign_in_stands_until_the_word_is_read() {
    let r = just_started(true).await;
    let answer = r.gate.hold();
    tokio::spawn(Arc::clone(&r.app).keep_public_words(r.sites()));
    let ask = async || r.get(&releases_of(FACTORY), None).await.refusal();
    r.gate.until_asked().await;
    assert_eq!(ask().await, refused(401, "sign-in"));
    drop(answer);
    let until = Instant::now() + Duration::from_secs(20);
    while ask().await != may() {
        assert!(Instant::now() < until, "it never answered");
        tokio::time::sleep(Duration::from_millis(20)).await;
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
/// person: they are told that it is not known, nothing is kept and they stay
/// signed in. Their own token refused signs them out.
#[tokio::test]
async fn the_apps_refused_credential_signs_nobody_out() {
    let r = rig(false).await;
    for o in [Outcome::SignedOut, Outcome::Forbidden] {
        *r.person.app.lock().unwrap() = Some(o);
        assert_eq!(r.reads(&r.reader).await, refused(503, "unsure"));
    }
    *r.person.app.lock().unwrap() = None;
    assert_eq!(r.reads(&r.reader).await, may());

    let r = rig(false).await;
    r.person.fail_facts(Some(Outcome::SignedOut));
    assert_eq!(r.reads(&r.reader).await, refused(401, "signed-out"));
    r.person.fail_facts(None);
    assert_eq!(r.reads(&r.reader).await, refused(401, "signed-out"));
}

/// A repository the site forbids to the person as themselves is refused to
/// them, and their sign-in stays: nothing of it is kept.
#[tokio::test]
async fn a_person_who_is_forbidden_a_repository_stays_signed_in() {
    let r = rig(false).await;
    r.person.fail_facts(Some(Outcome::Forbidden));
    assert_eq!(r.reads(&r.reader).await, refused(403, "forbidden"));
    r.person.fail_facts(None);
    assert_eq!(r.reads(&r.reader).await, may());
}

// --- The end of a sign-in, with the workshop's own lender ---------------------

const NEVER: i64 = i64::MAX;

/// A token that runs out while the code host is asked ends its own sign-in.
/// The same account's in another browser has a token of its own and stays.
#[tokio::test]
async fn a_token_that_runs_out_during_an_ask_ends_its_own_sign_in() {
    let r = rig(false).await;
    let (other, _) = r.signs_in(READER, "2", NEVER);
    assert_eq!(r.reads(&other).await, may());
    let ends = net::now() + 2;
    let (short, _) = r.signs_in(READER, "2", ends);
    let answer = r.person.hold();
    let ask = async {
        while net::now() < ends {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        drop(answer);
    };
    let (said, ()) = tokio::join!(r.reads(&short), ask);
    assert_eq!(said, refused(401, "signed-out"));
    assert_eq!(r.reads(&other).await, may(), "the other sign-in went");
}

/// The same in the middle of a press: the read before it still took the person.
#[tokio::test]
async fn a_token_that_runs_out_during_a_press_ends_its_own_sign_in() {
    let r = rig(false).await;
    let (other, _) = r.signs_in(READER, "2", NEVER);
    // The token has to last until the press is under way. Where the machine
    // was too slow for that, a longer one is tried.
    for lasts in [2, 10, 60] {
        let ends = net::now() + lasts;
        let (short, _) = r.signs_in(READER, "2", ends);
        let read = r.reads(&short).await;
        let answer = r.person.hold();
        let ask = async {
            while net::now() < ends {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            drop(answer);
        };
        let (said, ()) = tokio::join!(r.press(&short), ask);
        assert_eq!(said, refused(401, "signed-out"));
        let pressed = r.person.held.lock().unwrap().take().is_none();
        assert_eq!(r.reads(&other).await, may(), "the other sign-in went");
        if pressed {
            assert_eq!(read, may());
            return;
        }
    }
    panic!("it never pressed");
}

/// A refusal of one account says nothing of another with the same login, also
/// where the second signs in while the first is asked about, and where the
/// program ends the first then, as it does when both are in one browser.
#[tokio::test]
async fn a_refusal_of_an_account_leaves_another_accounts_sign_in() {
    for same_browser in [true, false] {
        let r = rig(false).await;
        let (first, key) = r.signs_in(READER, "1", NEVER);
        let answer = r.person.hold();
        let meanwhile = async {
            r.person.until_asked().await;
            let (second, _) = r.signs_in(READER, "2", NEVER);
            if same_browser {
                assert_eq!(r.doors.sign_out(&first).await.status, 204);
            }
            r.person.refused.lock().unwrap().push(key);
            drop(answer);
            second
        };
        let (said, second) = tokio::join!(r.reads(&first), meanwhile);
        let (over, at) = (refused(401, "signed-out"), format!("{same_browser}"));
        assert_eq!(said, over, "same browser: {at}");
        assert_eq!(r.reads(&second).await, may(), "same browser: {at}");
        assert_eq!(r.reads(&first).await, over, "same browser: {at}");
    }
}

/// A sign-out while the code host is asked ends its own sign-in alone, for an
/// answer and for a stream: the question is lent no token after it, so none was
/// refused.
#[tokio::test]
async fn a_sign_out_during_an_ask_ends_no_other_browser() {
    for path in [releases_of(FACTORY), live_of(FACTORY)] {
        let r = rig(false).await;
        let (other, _) = r.signs_in(READER, "2", NEVER);
        let (own, _) = r.signs_in(READER, "2", NEVER);
        let answer = r.person.hold();
        let meanwhile = async {
            r.person.until_asked().await;
            assert_eq!(r.doors.sign_out(&own).await.status, 204);
            drop(answer);
        };
        let (said, ()) = tokio::join!(r.get(&path, Some(&own)), meanwhile);
        let over = refused(401, "signed-out");
        assert_eq!(said.refusal(), over, "{path}");
        assert_eq!(r.reads(&other).await, may(), "the other went: {path}");
        assert_eq!(r.reads(&own).await, over, "{path}");
    }
}

/// An account keeps its number when its login is changed: a refusal ends
/// each sign-in of it, under the old login and the new, in every browser.
#[tokio::test]
async fn a_refusal_ends_the_account_under_each_of_its_logins() {
    let r = rig(false).await;
    let (old, key) = r.signs_in(READER, "2", NEVER);
    let (new, _) = r.signs_in("jules-renamed", "2", NEVER);
    assert_eq!(r.reads(&new).await, may());
    r.person.refused.lock().unwrap().push(key);
    let over = refused(401, "signed-out");
    assert_eq!(r.reads(&old).await, over);
    assert_eq!(r.reads(&new).await, over, "the new login's sign-in stayed");
}
