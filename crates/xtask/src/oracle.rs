//! `cargo xtask oracle-fixture <scratch-dir>`: the workshop's own router,
//! served in process on a free port, seeded with a sample world that
//! matches the prototype's default one, for the oracle's built pages
//! (#2095). Dev-only: it lives in xtask, ships nothing, and no route here
//! is reachable outside this program.
//!
//! The program answers on its public address with the site a path belongs
//! to: the chat's pages and API ride the chat's `Host`, the landing page
//! and the factory's pages the landing's, and the queue's ticket links
//! (`/host/ticket/<n>`) reach the chat site's ticket page. Every request
//! carries the seeded session, so the pages render signed-in without
//! GitHub; the "signed-out" sample carries none, and signs in by the
//! workshop's own road: the fixture stands in for the code host's page and
//! for the home row's credential port, and keeps a cookie jar per world
//! (fixture book).
//! The sample's repositories are private, and the made-up site knows the
//! signed-in person as a reader of them, so each page passes the workshop's
//! read gate as it does for a real person. In the "not-a-reader" sample the
//! site hides acme-api's repository from that person, and the gate refuses
//! its pages.
//! `POST /__oracle/reset` builds the next world in `<scratch-dir>`
//! and every following request answers from it; the body may name a
//! sample: "default", "empty-chat", "unread", "signed-out",
//! "not-a-reader".
//! `GET /__oracle/scripts` says where the pages' scripts are on disk, the
//! folder of the Interface crate this program is built with, which it also
//! prints as it starts: the oracle runs those files.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AccountKind, Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites,
    Credentials, Got, Identity, Mark, MeterRow, Named, Outcome, Realm, Scope, Site, SitePage,
    Standing, TicketWrites, Tickets, WebLink,
};
use workshop::ASSETS_DIR;
use workshop::web::{App, Chatless, CredentialOpener, ViewListAnnexes};
use workshop_auth::{Auth, COOKIE, Person, Sites};
use workshop_sessions::{Input, Keep as _, Line, Sink, WaitRow, Waits};
use workshop_sync::Known;
use workshop_sync::Store;
use workshop_sync::milestones::{self, Milestone, Setup as MilestoneSetup};
use workshop_sync::obeya::{Machine, ObeyaAccess};
use workshop_sync::ticket_chat::Setup as TicketSetup;

/// The two factories of the sample world, as the prototype names them.
const ACME_WEB: &str = "acme-web";
const ACME_API: &str = "acme-api";
/// A factory with neither a chat nor a repository the workshop knows.
const ACME_DOCS: &str = "acme-docs";
/// The signed-in person every request of the fixture carries.
const LOGIN: &str = "snap-person";
/// The landing site's origin the seeded sign-in is armed with: the
/// workshop's own `Host` classification reads the sites from it, and the
/// proxy names that `Host` for every forwarded request. The domain is the
/// prototype's, example.org, so the landing page is titled by it; no name
/// is ever looked up: the proxy forwards to the app's own address, and a
/// redirect to one of the sites comes back to the fixture's
/// ([`on_the_fixture`]).
const DOMAIN: &str = "example.org";
const INDUSTRY_LABEL: &str = "industry.example.org";
const CHAT_LABEL: &str = "chat.example.org";
/// The code the stand-in for the code host's sign-in page hands back, good
/// once in each world, and the client id the workshop's link names.
const SIGN_IN_CODE: &str = "snap-code";
const CLIENT_ID: &str = "oracle-client";
/// The fixture's own step that stands in for the code host's sign-in page.
const SIGN_IN_STEP: &str = "/sign-in";
/// The sample whose person may not read acme-api's repository.
const NOT_A_READER: &str = "not-a-reader";

/// A sink that drops what it is handed: the fixture answers nobody back.
struct Quiet;

impl Sink for Quiet {
    fn input(&self, _: Input) {}
}

/// The app answering now: its address and the cookie of the one session.
struct Current {
    addr: SocketAddr,
    /// The seeded session's cookie pair, empty when the sample is signed
    /// out: the fixture signs nobody in on its own.
    cookie: String,
    /// What `Set-Cookie` has handed the world since it was built: the
    /// fixture keeps a jar per world, its own book only.
    jar: Arc<std::sync::Mutex<BTreeMap<String, String>>>,
    /// The world's app and its sample name, kept so the fixture can
    /// re-send a deck when a page opens its stream and the islands are
    /// still mounting (the fixture's own courtesy, not a route of the
    /// build).
    app: Arc<App>,
    sample: String,
    /// The world's sessions and its made-up site, for a person who signs in.
    auth: Arc<Auth>,
    world: World,
}

/// The home row's credential port of the sample world: it trades the code
/// of [`SIGN_IN_STEP`], once, for the sample's person.
struct HomeRow(World);

impl CredentialOpener for HomeRow {
    fn open(&self) -> Result<Box<dyn Credentials>, String> {
        Ok(Box::new(FakeSite::new(&self.0)))
    }

    fn home_row(&self) -> workshop::web::HomeRow {
        workshop::web::HomeRow::Takes
    }
}

/// From now on the made-up site acts for `person` by their session's key,
/// as a host's site does through the workshop's lender. What they may read
/// is the world's to say: a key alone gives no right.
fn lend(world: &World, person: &Person) {
    world.clone().person(person.key(), &person.login);
}

/// The site of acme-api in the [`NOT_A_READER`] sample: a private
/// repository the signed-in person has no right to. A code host answers
/// them that there is none; the factory's App still reads it.
struct Hidden(Arc<dyn Site>);

impl Hidden {
    /// The site under it for whoever may see the repository.
    fn seen(&self, by: &Actor) -> Got<&dyn Site> {
        match by {
            Actor::Person(_) => Err(Outcome::NotFound),
            _ => Ok(self.0.as_ref()),
        }
    }
}

impl Site for Hidden {
    fn realms(&self) -> &[Realm] {
        self.0.realms()
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.seen(by)?.tickets(by, caller)
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.seen(by)?.ticket_writes(by, caller)
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.seen(by)?.blueprints(by, caller)
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.seen(by)?.blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.seen(by)?.code_host(by, caller)
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.seen(by)?.code_host_writes(by, caller)
    }
    /// Who a person is, the site still tells them.
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.0.identity(by, caller)
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.seen(by)?.board(by, caller)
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
    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(Hidden(self.0.until(until)))
    }
}

/// Seconds since the epoch, as the board's clock reads it.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
}

/// The GitHub-shaped issue #1 of the sample world: the snapshot, in
/// production, as the ticket page reads it.
fn put_issue(world: &World) {
    world.clone().ticket(1, |t| {
        t.title("Add the snapshot")
            .text("What the snapshot is for.")
            .author("jules")
            // The logbook, as the prototype's sample says it: the plan
            // comment and its approval, so the ticket page has its three
            // entries to draw (#2098, R15 sample truth).
            .comment(
                "acme-web",
                "Plan: one snapshot per route, with the headers and a short form of the body.",
            )
            .comment("snap-person", "Approved.")
    });
    let site = FakeSite::new(world);
    let mut writes = site
        .ticket_writes(&Actor::Ours(Scope::Full), Caller::new("industry-oracle"))
        .expect("the fixture may write its own sample");
    let key = world.key(1);
    // The two marks the sample stands on the ticket: tehas's ready act,
    // and the production phase carried by its own name.
    let marks = [
        tehas_ports::Mark::Act(tehas_ports::Act::Approve),
        tehas_ports::MarkName::new(queue::ticket::PRODUCTION)
            .map_or(tehas_ports::Mark::Unknown, tehas_ports::Mark::Project),
    ];
    for mark in &marks {
        writes.mark(&key, mark).expect("the sample's marks stand");
    }
}

/// The status the landing page draws its panels from, as `industry status
/// --json` would print it: the prototype's default world (#2098, R15
/// sample truth). acme-web has an alert, acme-api a problem that is
/// markup, the spare pool its own factory, and the line, the liveness, the
/// features and the disk each a panel.
fn status() -> wire::View {
    let at = now();
    let record = |factory: &str, lanes: u32, busy: u32, running: u32| {
        json!({
            "factory": factory, "at": at - 120, "fresh_for": 1800,
            "queue": {"read_at": at - 120,
                      "slots": {"lanes": lanes, "allowed": lanes, "busy": busy},
                      "counts": {"can_start": 3, "needs_approval": 1, "waits": 0, "stuck": 0,
                                 "running": running, "held": 1, "in_review": 0},
                      "oldest_approval": 7200},
            "shift": null
        })
    };
    let factory = |name: &str, priority: &str, tag: &str, running: u32| {
        json!({"name": name, "priority": priority, "tag": tag, "installed": tag,
               "running": running, "cycles": null, "plan": null, "why": null, "held": 0,
               "problem": null, "limit_at": null, "alerts": []})
    };
    let mut web = factory(ACME_WEB, "high", "v0.10.2", 1);
    let world: Value = serde_json::from_str(WORLD).expect("the fixture's own world reads");
    let alert = &world["alert"];
    let ago = alert["ago"].as_i64().expect("the alert says when");
    web["alerts"] = json!([{"kind": alert["kind"], "since": at - ago,
        "text": alert["text"], "link": alert["link"]}]);
    let mut api = factory(ACME_API, "low", "v0.9.0", 0);
    api["problem"] = json!("status: <script>alert(1)</script>");
    serde_json::from_value(json!({
        "api": 2,
        "at": at,
        "pools": [
            {"name": "main", "ceiling": 4, "max_wait": 86400, "factories": [web, api]},
            {"name": "spare", "ceiling": 1, "max_wait": 3600,
             "factories": [factory(ACME_DOCS, "normal", "v0.10.1", 0)]}
        ],
        "liveness": [
            {"name": "chat", "factory": null, "failing_since": null, "why": null},
            {"name": "gateway", "factory": null, "failing_since": null, "why": null},
            {"name": settings::view::annex::NAME, "factory": null, "failing_since": at - 300,
             "why": "no answer on /health"}
        ],
        "features": ["workshop", settings::view::annex::NAME, "archive"],
        "lines": [
            {"factory": ACME_WEB, "record": record(ACME_WEB, 4, 1, 1), "problem": null},
            {"factory": ACME_API, "record": record(ACME_API, 2, 0, 0), "problem": null}
        ],
        "disk": {"host": "forge", "holding": false,
                 "why": "Free space is above the floor of 200 GiB", "at": at - 60,
                 "stale": false,
                 "fs": {"source": "/srv/pool", "mount": "/", "free": 442_381_631_488_u64,
                        "total": 1_979_120_929_996_u64}}
    }))
    .expect("the fixture's own status reads")
}

/// The sample's data that is the prototype's word for word: the landing
/// page's alert and acme-web's chat. Each entry says how many seconds
/// before the world is built it was said (`ago`).
const WORLD: &str = include_str!("../oracle-world.json");

/// The gate's last usage answer, as the workshop's own route tests read
/// it: the landing page's Token use panel and each factory's are drawn
/// from it.
fn usage() -> wire::Answer {
    serde_json::from_str(include_str!("../../workshop/tests/fixtures/usage.json"))
        .expect("the fixture's own usage reads")
}

/// The managed factory's milestones, worked toward 0.10.
fn milestone_setup() -> MilestoneSetup {
    MilestoneSetup {
        factory: ACME_WEB.to_owned(),
        repo: "acme/acme-web".to_owned(),
        release: Some(settings::Release {
            files: vec!["Cargo.toml".to_owned()],
            pattern: "version = \"{version}\"".to_owned(),
            roll: settings::Roll::Off,
        }),
        mode: settings::Milestones::Industry,
        control: None,
        allowed: Default::default(),
    }
}

/// The prototype's milestones of acme-web: 0.9 current, 0.10 next with
/// the Maps epic, 0.11 the backlog, and an epic in no release that can be
/// pulled in.
fn milestone_view(setup: &MilestoneSetup) -> milestones::View {
    let m = |number, title: &str, open, open_issues, closed_issues| Milestone {
        number,
        title: title.to_owned(),
        open,
        open_issues,
        closed_issues,
        due: None,
    };
    let epic = |number, title: &str, milestone, parts: &[u64]| milestones::Epic {
        number,
        title: title.to_owned(),
        milestone,
        parts: parts.to_vec(),
    };
    milestones::view(
        setup,
        &[
            m(1, "0.9 Ripeä Ilves", true, 0, 1),
            m(2, "0.10 Rohkea Karhu", true, 2, 0),
            m(3, "0.11 Viisas Ilves", true, 4, 0),
        ],
        &["v0.9.1".to_owned()],
        &[
            epic(1, "Maps", Some(2), &[2, 3]),
            epic(40, "Dark mode for the dashboard", None, &[]),
        ],
        Vec::new(),
        None,
    )
}

/// One queue as a sync hands it: the view and the issues marked to go
/// next.
struct Queue {
    view: queue::View,
    next: Vec<u64>,
}

/// The queues of acme-web and acme-api, as the prototype's default world
/// has them: acme-web works on the snapshot, with the Maps epic and a bug
/// in line and #2 marked to go next; acme-api's queue is empty, so its tab
/// says so. Every other sample's queues are empty.
fn queue_of(sample: &str) -> (Queue, Queue) {
    let empty = || Queue {
        view: queue::View::default(),
        next: Vec::new(),
    };
    if sample != "default" {
        return (empty(), empty());
    }
    let item = |issue, title: &str, state| queue::Item {
        issue,
        title: title.to_owned(),
        state,
    };
    let loose = BTreeMap::from([
        (1, item(1, "Add the snapshot", queue::State::Running)),
        (
            9,
            item(
                9,
                "The footer overlaps the chat on phones",
                queue::State::CanStart,
            ),
        ),
    ]);
    let epics = BTreeMap::from([(
        1,
        queue::Epic {
            epic: 1,
            title: "Maps".to_owned(),
            parts: vec![
                item(2, "Draw the map tiles", queue::State::CanStart),
                item(3, "Pin the shops on the map", queue::State::NeedsApproval),
            ],
        },
    )]);
    (
        Queue {
            view: queue::View {
                epics,
                loose,
                ..queue::View::default()
            },
            next: vec![2],
        },
        empty(),
    )
}

/// The chat of acme-web as the prototype's default world has it: a
/// factory's line, the administrator's question, millwright's answer and
/// its question with the issue's link, and what waits on the
/// administrator: the approval of #3. The question after the
/// administrator's last line is the tab's dot.
fn put_chat(app: &App, store: &Store) {
    let at = now();
    let world: Value = serde_json::from_str(WORLD).expect("the fixture's own world reads");
    let lines = world["lines"]
        .as_array()
        .cloned()
        .expect("the sample's lines");
    for l in &lines {
        let line = Line {
            kind: serde_json::from_value(l["kind"].clone()).expect("a kind of the sample"),
            text: l["text"].as_str().expect("a line's text").to_owned(),
            links: serde_json::from_value(l["links"].clone()).expect("a line's links"),
            at: at - l["ago"].as_i64().expect("a line says when"),
            from: None,
        };
        app.board().append(store, ACME_WEB, &line);
    }
    let rows = world["waits"]
        .as_array()
        .cloned()
        .expect("the sample's waits");
    let mut waits = Waits::default();
    waits.record(
        rows.iter()
            .map(|r| WaitRow {
                issue: r["issue"].as_u64().expect("a wait's issue"),
                question: r["question"]
                    .as_str()
                    .expect("a wait's question")
                    .to_owned(),
                options: serde_json::from_value(r["options"].clone()).expect("a wait's options"),
                link: r["link"].as_str().expect("a wait's link").to_owned(),
                at,
            })
            .collect(),
    );
    store
        .set_waits(ACME_WEB, &waits)
        .expect("the fixture may keep its own waits");
}

/// The known factories: the repositories the ticket rows carry, and the
/// names the landing page's tokens link leads to.
fn known() -> Known {
    Known {
        factories: [ACME_WEB, ACME_API, ACME_DOCS].map(str::to_owned).into(),
        repos: BTreeMap::from([
            (ACME_WEB.to_owned(), "acme/acme-web".to_owned()),
            (ACME_API.to_owned(), "acme/acme-api".to_owned()),
        ]),
        endpoints: vec![settings::view::Endpoint {
            pool: "main".to_owned(),
            url: "http://gateway.example.org/main/v1".to_owned(),
            models: vec!["m".to_owned(), "large".to_owned()],
        }],
    }
}

/// Build the next world under `dir`, name it `sample`, and start serving
/// it: the store, the seeded board, the sign-in's one session.
async fn build(
    dir: &Path,
    public: u16,
    sample: &str,
    n: u32,
    obeya: &(String, SocketAddr),
) -> Result<Current, String> {
    let world_dir = dir.join(format!("world-{n}"));
    std::fs::create_dir_all(&world_dir).map_err(|e| format!("scratch: {e}"))?;
    let store = Arc::new(Store::open(&world_dir.join("chat.db"))?);
    let kept = Arc::clone(&store);
    let (notify, _) = tokio::sync::broadcast::channel(64);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(
        store,
        notify,
        vec![
            (ACME_WEB.to_owned(), Arc::clone(&sink) as Arc<dyn Sink>),
            (ACME_API.to_owned(), sink),
        ],
    );

    app.set_known(known());
    if sample != "unread" {
        app.set_status(status());
        app.set_usage(usage(), now())?;
    }
    let (web, api) = queue_of(sample);
    app.synced(ACME_WEB, web.view, web.next).await?;
    app.synced(ACME_API, api.view, api.next).await?;
    if sample == "default" {
        put_chat(&app, &kept);
        app.note(ACME_WEB, "hello from the snapshot");
    }

    // The repositories are private, so a page is shown only to a person the
    // site says may read them.
    let world = World::new()
        .private()
        .with_account(LOGIN, AccountKind::Person, Standing::Read)
        .with_code(SIGN_IN_CODE, LOGIN);
    world.set_now(At::new(now()));
    put_issue(&world);
    let person = Person::new(LOGIN.to_owned(), "tok-oracle".to_owned());
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let api_site: Arc<dyn Site> = if sample == NOT_A_READER {
        Arc::new(Hidden(Arc::clone(&site)))
    } else {
        Arc::clone(&site)
    };
    let markers: BTreeSet<String> = [LOGIN.to_owned(), "jules".to_owned()].into_iter().collect();
    app.keep_tickets(
        vec![
            TicketSetup {
                factory: ACME_WEB.to_owned(),
                repo: "acme/acme-web".to_owned(),
                tickets: settings::Tickets::Managed,
                markers: markers.clone(),
                machine: Machine::default(),
            },
            TicketSetup {
                factory: ACME_API.to_owned(),
                repo: "acme/acme-api".to_owned(),
                tickets: settings::Tickets::Labels,
                markers,
                machine: Machine::default(),
            },
        ],
        BTreeMap::from([(ACME_WEB.to_owned(), site), (ACME_API.to_owned(), api_site)]),
    );

    // acme-docs has no chat and no repository the workshop knows, so it is
    // shown to the people on its own list.
    let instance = world_dir.join("instance.env");
    std::fs::write(&instance, format!("TEHAS_ALLOWED_LABELERS=\"{LOGIN}\"\n"))
        .map_err(|e| format!("scratch: {e}"))?;
    app.read_labellers(&[Chatless {
        setup: TicketSetup {
            factory: ACME_DOCS.to_owned(),
            repo: String::new(),
            tickets: settings::Tickets::Managed,
            markers: BTreeSet::new(),
            machine: Machine::default(),
        },
        instance,
    }]);

    let setup = milestone_setup();
    let view = milestone_view(&setup);
    app.keep_milestones(vec![setup], Default::default());
    app.milestones_read(ACME_WEB, Ok(view));
    if sample != "unread" && sample != "signed-out" {
        app.obeya_with(
            ObeyaAccess::new(obeya.0.clone(), "oracle-key-not-real".to_owned())
                .with_door(obeya.1)
                .with_factories([ACME_WEB.to_owned()]),
        );
    }
    // The list poll asks the registered annexes (#2262): the stand-in is
    // the annex, registered at its own origin, reached over its door.
    app.view_list_annexes(ViewListAnnexes::one_at(obeya.0.clone()));

    let auth = Arc::new(
        Auth::new(Sites {
            origin: format!("http://{INDUSTRY_LABEL}:{public}"),
        })
        .with_factories([ACME_WEB.to_owned(), ACME_API.to_owned()]),
    );
    let cookie = if sample == "signed-out" {
        String::new()
    } else {
        lend(&world, &person);
        format!("{COOKIE}={}", auth.open_session(person, now())?)
    };
    app.sign_in_with(Arc::clone(&auth));
    // The workshop's own sign-in: its link, its state and nonce, and its
    // trade of the code on the home row's port.
    app.sign_in_via(CLIENT_ID.to_owned());
    app.credential_via(Arc::new(HomeRow(world.clone())));

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("bind: {e}"))?;
    let addr = listener.local_addr().map_err(|e| format!("addr: {e}"))?;
    let serving = Arc::clone(&app);
    tokio::spawn(app.clone().serve(listener));
    // The shell's menu reads the parts' kept lists: the keeper asks the
    // stand-in for the sample's list now, as it asks every part (#2098).
    tokio::spawn(Arc::clone(&serving).keep_view_lists());
    eprintln!("oracle-fixture: inner http://{addr} for {sample} #{n}");
    Ok(Current {
        addr,
        cookie,
        jar: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
        app: serving,
        sample: sample.to_owned(),
        auth,
        world,
    })
}

/// Where a public path belongs: the `Host` it is forwarded under and the
/// path it carries onward. The public address is one origin; the
/// workshop's own router reads the site from the `Host`, so the proxy
/// names the site the path is of. The chat's page answers at `/` of the
/// chat's host, so the fixture's `/chat` spells go there, and the queue's
/// `/host/ticket/<n>` links reach the chat site's ticket page.
fn route(path: &str) -> (&'static str, String) {
    if path == "/chat" || path.starts_with("/chat/") {
        (CHAT_LABEL, path.to_owned())
    } else if let Some(n) = path.strip_prefix("/host/ticket/") {
        (CHAT_LABEL, format!("/{ACME_WEB}/ticket/{n}"))
    } else if path.starts_with("/api/") {
        (CHAT_LABEL, path.to_owned())
    } else {
        // The landing page, the factory's pages and their files, the
        // pages' hashed scripts and styles: the landing site answers all
        // of them, and the chat site answers the same files.
        (INDUSTRY_LABEL, path.to_owned())
    }
}

/// The oracle's fixture: build the default world, answer on a free port,
/// and end never (the kit ends it). `dir` is the scratch folder the kit
/// hands and removes itself.
pub fn run(dir: &Path) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("runtime: {e}"))?;
    rt.block_on(serve(dir))
}

async fn serve(dir: &Path) -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("bind: {e}"))?;
    let public = listener
        .local_addr()
        .map_err(|e| format!("addr: {e}"))?
        .port();
    let counter = Arc::new(AtomicU32::new(0));
    let (obeya_origin, obeya_door) = obeya_stand_in().await?;
    let obeya_url = Arc::new((obeya_origin, obeya_door));
    let first = build(dir, public, "default", next(&counter), &obeya_url).await?;
    let current = Arc::new(RwLock::new(first));
    eprintln!("oracle-fixture: the pages' scripts are in {ASSETS_DIR}");
    eprintln!("oracle-fixture: listening on http://127.0.0.1:{public}");

    let client: Client<hyper_util::client::legacy::connect::HttpConnector, Incoming> =
        Client::builder(TokioExecutor::new()).build_http();
    let posting: Client<hyper_util::client::legacy::connect::HttpConnector, Full<Bytes>> =
        Client::builder(TokioExecutor::new()).build_http();
    loop {
        let (stream, _) = listener
            .accept()
            .await
            .map_err(|e| format!("accept: {e}"))?;
        let app = Arc::clone(&current);
        let client = client.clone();
        let posting = posting.clone();
        let dir = dir.to_path_buf();
        let counter = Arc::clone(&counter);
        let obeya_url = Arc::clone(&obeya_url);
        tokio::spawn(async move {
            let service = hyper::service::service_fn(move |req: Request<Incoming>| {
                let app = Arc::clone(&app);
                let client = client.clone();
                let posting = posting.clone();
                let dir = dir.clone();
                let counter = Arc::clone(&counter);
                let obeya_url = Arc::clone(&obeya_url);
                async move {
                    let (addr, cookie, jar, deck_app, deck_sample, auth, world) = {
                        match app.read() {
                            Ok(guard) => (
                                guard.addr,
                                guard.cookie.clone(),
                                Arc::clone(&guard.jar),
                                Arc::clone(&guard.app),
                                guard.sample.clone(),
                                Arc::clone(&guard.auth),
                                guard.world.clone(),
                            ),
                            Err(_) => {
                                return Ok::<_, std::io::Error>(answer(error(
                                    StatusCode::INTERNAL_SERVER_ERROR,
                                    "fixture",
                                )));
                            }
                        }
                    };
                    let raw = req.uri().path().to_owned();
                    let query = req.uri().query().map(str::to_owned);
                    let method = req.method().clone();
                    // The base is "/w": only that whole segment comes off,
                    // so "/w/chat" is "/chat" and "/watch.js" stays as is.
                    let path = if raw == "/w" {
                        "/".to_owned()
                    } else if let Some(rest) = raw.strip_prefix("/w/") {
                        format!("/{rest}")
                    } else {
                        raw.clone()
                    };
                    if path == "/__oracle/reset" && method == Method::POST {
                        let body = req
                            .into_body()
                            .collect()
                            .await
                            .map(|c| c.to_bytes())
                            .unwrap_or_else(|_| Bytes::new());
                        let text = String::from_utf8_lossy(&body).to_string();
                        let sample = serde_json::from_str::<Value>(&text)
                            .ok()
                            .and_then(|v| {
                                v.get("sample").and_then(Value::as_str).map(str::to_owned)
                            })
                            .unwrap_or_else(|| "default".to_owned());
                        let n = next(&counter);
                        return match build(&dir, public, &sample, n, &obeya_url).await {
                            Ok(next) => {
                                if let Ok(mut guard) = app.write() {
                                    *guard = next;
                                }
                                Ok(answer(json_answer(
                                    StatusCode::OK,
                                    &json!({"ok": sample}).to_string(),
                                )))
                            }
                            Err(e) => Ok(answer(error(StatusCode::INTERNAL_SERVER_ERROR, &e))),
                        };
                    }
                    if path == "/__oracle/scripts" {
                        let said = json!({"dir": ASSETS_DIR}).to_string();
                        return Ok(answer(json_answer(StatusCode::OK, &said)));
                    }
                    if path == SIGN_IN_STEP {
                        return Ok(answer(signed_in_there(query.as_deref())));
                    }
                    let (label, inner) = route(&path);
                    let starts_sign_in = inner == "/auth/signin";
                    // A page's islands mount a beat after its first
                    // bytes, and the deck sent when the world was built
                    // can land while they are still loading: the queue
                    // would then stay at its placeholder. So when a page
                    // opens a factory's stream, the fixture sends that
                    // deck once more a moment later. It rides the
                    // fixture's own book, not the build: no new route,
                    // no product behaviour change.
                    let deck = (method == Method::GET && inner.ends_with("/events"))
                        .then(|| {
                            inner
                                .strip_prefix("/api/")
                                .and_then(|r| r.strip_suffix("/events"))
                        })
                        .flatten();
                    let mut pairs: Vec<String> = Vec::new();
                    if !cookie.is_empty() {
                        pairs.push(cookie.clone());
                    }
                    if let Ok(j) = jar.lock() {
                        pairs.extend(j.iter().map(|(k, v)| format!("{k}={v}")));
                    }
                    // The sample's person is at the controls of the chat
                    // they read, as the prototype's world has it ("you
                    // have control"). A window is at the controls only once
                    // it has taken them, so when a signed-in page opens a
                    // factory's stream, the fixture takes control for that
                    // window through the chat's own control route, as the
                    // page's Take control would. The fixture's own book:
                    // the product's rule stands, and nothing here grants
                    // what the route would refuse.
                    if let (Some(factory), Some(viewer)) =
                        (deck, query.as_deref().and_then(viewer_of))
                        && !pairs.is_empty()
                    {
                        let ask = take_control(addr, public, factory, viewer, &pairs.join("; "));
                        let posting = posting.clone();
                        tokio::spawn(async move {
                            let said = control_said(posting.request(ask).await.map(|r| r.status()));
                            if let Some(said) = said {
                                eprintln!("{said}");
                            }
                        });
                    }
                    if let Some(factory) = deck {
                        let factory = factory.to_owned();
                        tokio::spawn(async move {
                            let (web, api) = queue_of(&deck_sample);
                            let Queue { view, next } = if factory == ACME_WEB { web } else { api };
                            // A few beats, not one: on a page's first
                            // load the islands finish mounting at
                            // their own pace, and the deck must
                            // arrive after the last listener is up.
                            for delay_ms in [600u64, 2500, 6000] {
                                tokio::time::sleep(std::time::Duration::from_millis(delay_ms))
                                    .await;
                                let _ = deck_app.synced(&factory, view.clone(), next.clone()).await;
                            }
                        });
                    }
                    let at = match &query {
                        Some(q) => format!("{inner}?{q}"),
                        None => inner,
                    };
                    // The client reads the destination from the URI's
                    // authority; the site's own name rides the `Host`
                    // header below, as the workshop's router reads it.
                    let uri = format!("http://{addr}{at}")
                        .parse()
                        .expect("an address of the fixture's own making");
                    let (mut parts, body) = req.into_parts();
                    parts.uri = uri;
                    let headers = &mut parts.headers;
                    headers.insert(
                        hyper::header::HOST,
                        format!("{label}:{public}")
                            .parse()
                            .expect("a host of the fixture's own making"),
                    );
                    if !pairs.is_empty() {
                        headers.insert(
                            hyper::header::COOKIE,
                            pairs
                                .join("; ")
                                .parse()
                                .expect("a cookie of the fixture's own making"),
                        );
                    }
                    if headers.contains_key(hyper::header::ORIGIN) {
                        headers.insert(
                            hyper::header::ORIGIN,
                            format!("http://{label}:{public}")
                                .parse()
                                .expect("an origin of the fixture's own making"),
                        );
                    }
                    match client.request(Request::from_parts(parts, body)).await {
                        Ok(mut r) => {
                            if let Some(to) = r
                                .headers()
                                .get(hyper::header::LOCATION)
                                .and_then(|l| l.to_str().ok())
                                .and_then(|l| {
                                    if starts_sign_in {
                                        to_the_stand_in(l, public)
                                    } else {
                                        on_the_fixture(l, public)
                                    }
                                })
                                && let Ok(v) = to.parse()
                            {
                                r.headers_mut().insert(hyper::header::LOCATION, v);
                            }
                            for c in r.headers().get_all(hyper::header::SET_COOKIE) {
                                if let Ok(v) = c.to_str() {
                                    let pair = v.split(';').next().unwrap_or("");
                                    // A session the workshop just opened:
                                    // the site acts for its person from
                                    // here on.
                                    if let Some(person) = auth.person(Some(pair), now()) {
                                        lend(&world, &person);
                                    }
                                    if let Some((k, val)) = pair.split_once('=')
                                        && let Ok(mut j) = jar.lock()
                                    {
                                        j.insert(k.to_owned(), val.to_owned());
                                    }
                                }
                            }
                            Ok(answer(r))
                        }
                        Err(e) => Ok(answer(error(
                            StatusCode::BAD_GATEWAY,
                            &format!("{e:?} {e}"),
                        ))),
                    }
                }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

/// The list the Obeya stand-in answers for every world: the two views of
/// the sample, as menu entries of the shell's bar (#2098, fixture book).
/// The part is named by the annex module, which owns the annexes' names.
fn view_list() -> String {
    json!({
        "list": 1,
        "part": settings::view::annex::NAME,
        "version": "1.1.0-sample",
        "views": [
            {"id": "milestones", "title": "Milestones", "place": {"kind": "menu", "order": 450},
             "source": {"kind": "surface", "path": "/factory/acme-web/milestones"}, "for": "signed-in"},
            {"id": "releases", "title": "Releases", "place": {"kind": "menu", "order": 460},
             "source": {"kind": "surface", "path": "/factory/acme-web/releases"}, "for": "signed-in"}
        ]
    })
    .to_string()
}

/// The part's own server: it answers `/view-list` with the sample's list
/// and everything else with 404, so the keeper keeps what the sample's
/// menu needs and nothing more. The key never rides the list ask, so any
/// key arms it. The fixture's book: no route of the build.
async fn obeya_stand_in() -> Result<(String, SocketAddr), String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("obeya bind: {e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("obeya addr: {e}"))?;
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let service = hyper::service::service_fn(|req: Request<Incoming>| async move {
                    let r = if req.uri().path() == "/view-list" {
                        json_answer(StatusCode::OK, &view_list())
                    } else {
                        error(StatusCode::NOT_FOUND, "no such part")
                    };
                    Ok::<_, std::io::Error>(answer(r))
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    Ok((format!("http://{addr}"), addr))
}

/// A redirect to one of the sample's sites (`http://<site>.example.org:<public>/…`),
/// as the fixture's one address that stands for all of them: the same
/// path on `127.0.0.1`, where the fixture names the site again by the path.
/// No name of the domain is ever looked up, so a client that follows the
/// redirect itself comes back here, never to the real domain. Any other
/// location is left as it is.
fn on_the_fixture(location: &str, public: u16) -> Option<String> {
    let rest = location.strip_prefix("http://")?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = authority.rsplit_once(':')?;
    let ours = host == DOMAIN || host.ends_with(&format!(".{DOMAIN}"));
    (ours && port == public.to_string()).then(|| {
        let path = if path.is_empty() { "/" } else { path };
        format!("http://127.0.0.1:{public}{path}")
    })
}

/// The workshop's link to the code host's sign-in page, as the fixture's own
/// step that stands in for it, with the link's query. No one who follows it
/// leaves the fixture.
fn to_the_stand_in(location: &str, public: u16) -> Option<String> {
    let (_, query) = location.split_once('?')?;
    Some(format!("http://127.0.0.1:{public}{SIGN_IN_STEP}?{query}"))
}

/// What the code host's sign-in page does once the person agrees: it sends
/// the browser to the workshop's callback with the code and the state the
/// link carried. A link with no state is no sign-in of the workshop's.
fn signed_in_there(query: Option<&str>) -> Response<Full<Bytes>> {
    let state = query
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("state="))
        .filter(|s| !s.is_empty());
    let Some(state) = state else {
        return error(StatusCode::BAD_REQUEST, "a sign-in with no state");
    };
    Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(
            hyper::header::LOCATION,
            format!("/auth/callback?code={SIGN_IN_CODE}&state={state}"),
        )
        .body(Full::new(Bytes::new()))
        .expect("a redirect of the fixture's own making")
}

/// The window a stream's query names (`viewer=<id>`), as the page made it.
fn viewer_of(query: &str) -> Option<&str> {
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix("viewer="))
        .filter(|v| !v.is_empty())
}

/// The chat's own Take control for `viewer` on `factory`, as the page
/// sends it: on the chat's site, with the person's cookies and the site's
/// origin.
fn take_control(
    addr: SocketAddr,
    public: u16,
    factory: &str,
    viewer: &str,
    cookies: &str,
) -> Request<Full<Bytes>> {
    Request::builder()
        .method(Method::POST)
        .uri(format!("http://{addr}/api/{factory}/control"))
        .header(hyper::header::HOST, format!("{CHAT_LABEL}:{public}"))
        .header(
            hyper::header::ORIGIN,
            format!("http://{CHAT_LABEL}:{public}"),
        )
        .header(hyper::header::COOKIE, cookies)
        .header("x-viewer", viewer)
        .body(Full::new(Bytes::new()))
        .expect("a request of the fixture's own making")
}

/// What the fixture says on its error output about a Take control it
/// sent: nothing when the chat granted it, else the refusal's status or the
/// error that kept the ask from arriving. A refused control is never
/// silent.
fn control_said<E: std::fmt::Display>(outcome: Result<StatusCode, E>) -> Option<String> {
    match outcome {
        Ok(code) if code.is_success() => None,
        Ok(code) => Some(format!("oracle-fixture: take control refused: {code}")),
        Err(e) => Some(format!("oracle-fixture: take control: {e}")),
    }
}

/// One world number for the next store under the scratch folder.
fn next(counter: &AtomicU32) -> u32 {
    counter.fetch_add(1, Ordering::Relaxed)
}

/// The one body type both roads answer with.
fn answer<B>(r: Response<B>) -> Response<BoxBody<Bytes, std::io::Error>>
where
    B: hyper::body::Body<Data = Bytes> + Send + Sync + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    r.map(|b| BoxBody::new(b.map_err(|e| std::io::Error::other(e.into()))))
}

fn error(code: StatusCode, why: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(code)
        .body(Full::new(Bytes::from(format!("oracle-fixture: {why}"))))
        .unwrap()
}

fn json_answer(code: StatusCode, body: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(code)
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body.to_owned())))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::{control_said, on_the_fixture, signed_in_there, to_the_stand_in, viewer_of};
    use hyper::StatusCode;

    #[test]
    fn a_redirect_to_a_sample_site_comes_back_to_the_fixture() {
        assert_eq!(
            on_the_fixture("http://chat.example.org:4100/chat/acme-api", 4100).as_deref(),
            Some("http://127.0.0.1:4100/chat/acme-api")
        );
        assert_eq!(
            on_the_fixture("http://industry.example.org:4100", 4100).as_deref(),
            Some("http://127.0.0.1:4100/")
        );
        assert_eq!(
            on_the_fixture("http://example.org:4100/auth/signin?back=%2F", 4100).as_deref(),
            Some("http://127.0.0.1:4100/auth/signin?back=%2F")
        );
    }

    #[test]
    fn any_other_location_is_left_as_it_is() {
        for l in [
            "/auth/callback?code=snap-code",
            "http://chat.example.org:4101/",
            "http://chat.example.org/",
            "https://chat.example.org:4100/",
            "http://notexample.org:4100/",
            "https://elsewhere.example.net/login",
        ] {
            assert_eq!(on_the_fixture(l, 4100), None, "{l}");
        }
    }

    #[test]
    fn a_sign_in_stays_on_the_fixture_and_brings_its_state_back() {
        assert_eq!(
            to_the_stand_in("https://codehost.example.net/authorize?a=b&state=s1", 4100).as_deref(),
            Some("http://127.0.0.1:4100/sign-in?a=b&state=s1")
        );
        let r = signed_in_there(Some("a=b&state=s1"));
        assert_eq!(r.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            r.headers()[hyper::header::LOCATION],
            "/auth/callback?code=snap-code&state=s1"
        );
        for q in [None, Some("a=b"), Some("state=")] {
            assert_eq!(signed_in_there(q).status(), StatusCode::BAD_REQUEST);
        }
    }

    #[test]
    fn the_viewer_is_read_from_the_streams_query() {
        assert_eq!(viewer_of("viewer=v-1&tail=200"), Some("v-1"));
        assert_eq!(viewer_of("tail=200&viewer=v-2"), Some("v-2"));
        assert_eq!(viewer_of("tail=200"), None);
        assert_eq!(viewer_of("viewer=&tail=200"), None);
    }

    #[test]
    fn a_control_the_chat_refuses_is_said() {
        assert_eq!(control_said::<String>(Ok(StatusCode::OK)), None);
        assert_eq!(control_said::<String>(Ok(StatusCode::NO_CONTENT)), None);
        for code in [
            StatusCode::FORBIDDEN,
            StatusCode::BAD_REQUEST,
            StatusCode::CONFLICT,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::FOUND,
        ] {
            let said = control_said::<String>(Ok(code)).expect("a refusal is said");
            assert!(said.contains(code.as_str()), "{said}");
        }
        let said = control_said(Err("connection refused")).expect("an error is said");
        assert!(said.contains("connection refused"), "{said}");
    }
}
