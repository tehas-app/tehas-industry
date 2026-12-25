//! What the pages that show every factory say to whom: the landing page,
//! its usage file and its stream, and the chat's list. Each shows the
//! factories the person may read. The bar names every factory to whoever is
//! signed in.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Request, Response, body::Incoming};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, Fault, Faulty, IdentityOp, Op, World};
use tehas_ports::{AccountKind, Actor, Outcome, Passing, PersonKey, Sent, Site, Standing};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, Chatless};
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::Sink;
use workshop_sync::ticket_chat::Setup;
use workshop_sync::{Act, Known, Store};

use crate::ports_forward::{Hooks, PassSite};
use crate::support::{Quiet, seconds_now};

pub(crate) const LANDING: &str = "industry.example.org";
pub(crate) const CHAT: &str = "chat.example.org";
/// Everybody may read its repository.
pub(crate) const OPEN: &str = "acme-open";
/// Its repository is private: jules may read it, the stranger not.
pub(crate) const SHUT: &str = "acme-shut";
/// The workshop knows no repository of it; jules is on its list.
pub(crate) const ALONE: &str = "acme-alone";
const SAID: &str = "Industry is still finding out which factories you may read. \
                    What is missing comes by itself.";

/// How the code host answers a person's read of the private repository.
#[derive(Clone)]
pub(crate) enum Says {
    Lets,
    Hides,
    Fails,
    /// The sign-in is not taken any more.
    Refuses,
    /// No answer until it says something else.
    Waits,
}

/// The code host of the private repository: what it says to each person, by
/// their key, and how often each asked.
#[derive(Clone, Default)]
pub(crate) struct Host {
    says: Arc<Mutex<Vec<(Actor, Says)>>>,
    asked: Arc<Mutex<Vec<Actor>>>,
    /// Where the questions about accounts fail, if they do, and how.
    out: Arc<Mutex<Option<(Out, Fault)>>>,
}

/// Where the questions about accounts fail.
#[derive(Clone, Copy, Debug)]
enum Out {
    /// The factory's app, before it can ask.
    AppOpens,
    /// The factory's app, at its question for a person's standing.
    AppAsks,
    /// The person, at the question who they are.
    Person,
}

fn actor(p: &Person) -> Actor {
    Actor::Person(PersonKey::new(p.key().to_owned()))
}

impl Host {
    pub(crate) fn say(&self, p: &Person, says: Says) {
        let mut all = self.says.lock().unwrap();
        all.retain(|(a, _)| *a != actor(p));
        all.push((actor(p), says));
    }

    fn asked(&self, p: &Person) -> usize {
        let all = self.asked.lock().unwrap();
        all.iter().filter(|a| **a == actor(p)).count()
    }

    fn answer(&self, by: &Actor) -> Option<Outcome> {
        let says = || {
            let all = self.says.lock().unwrap();
            all.iter().find(|(a, _)| a == by).map(|(_, s)| s.clone())
        };
        // The end of a wait a failed law leaves behind.
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            match says() {
                Some(Says::Waits) if Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Some(Says::Waits) => return Some(Outcome::NotFound),
                Some(Says::Hides) => return Some(Outcome::NotFound),
                Some(Says::Fails) => {
                    return Some(Outcome::Unavailable {
                        why: Passing::Timeout,
                        sent: Sent::Maybe,
                    });
                }
                Some(Says::Refuses) => return Some(Outcome::SignedOut),
                Some(Says::Lets) | None => return None,
            }
        }
    }

    fn over(&self, world: &World) -> Arc<dyn Site> {
        let (host, out) = (self.clone(), Arc::clone(&self.out));
        let accounts = world.clone();
        let fails = move |op, fault| {
            let site = FakeSite::new(&accounts);
            Faulty::new(site).on(Op::Identity(op), fault)
        };
        let hooks = Hooks {
            identity: Some(Arc::new(move |site: &dyn Site, by, caller| {
                let out = *out.lock().unwrap();
                match out {
                    Some((Out::AppOpens, how)) if matches!(by, Actor::Ours(_)) => Err(match how {
                        Fault::SignedOut => Outcome::SignedOut,
                        _ => Outcome::Unavailable {
                            why: Passing::Server,
                            sent: Sent::Maybe,
                        },
                    }),
                    Some((Out::AppAsks, how)) => {
                        fails(IdentityOp::Standing, how).identity(by, caller)
                    }
                    Some((Out::Person, how)) => fails(IdentityOp::Me, how).identity(by, caller),
                    _ => site.identity(by, caller),
                }
            })),
            code_host: Some(Arc::new(move |site: &dyn Site, by, caller| {
                if matches!(by, Actor::Person(_)) {
                    host.asked.lock().unwrap().push(by.clone());
                    if let Some(o) = host.answer(by) {
                        return Err(o);
                    }
                }
                site.code_host(by, caller)
            })),
            // The view with a deadline asks the same host.
            until: Some(Arc::new(|site: &PassSite, at| {
                Arc::new(site.rebase(site.inner().until(at))) as Arc<dyn Site>
            })),
            ..Hooks::default()
        };
        Arc::new(PassSite::with(Arc::new(FakeSite::new(world)), hooks))
    }
}

pub(crate) struct Rig {
    _dir: TestDir,
    pub(crate) addr: SocketAddr,
    pub(crate) app: Arc<App>,
    pub(crate) store: Arc<Store>,
    pub(crate) host: Host,
    pub(crate) jules: Person,
    /// The same person, signed in anew.
    again: Person,
    pub(crate) stranger: Person,
    pub(crate) auth: Arc<Auth>,
}

pub(crate) fn setup_of(factory: &str, repo: &str) -> Setup {
    Setup {
        factory: factory.to_owned(),
        repo: repo.to_owned(),
        tickets: settings::Tickets::Managed,
        markers: Default::default(),
        machine: Default::default(),
    }
}

/// The workshop with the three factories, the open and the private one with
/// a chat, and two people signed in.
pub(crate) async fn rig() -> Rig {
    let dir = TestDir::new("landing-reads");
    let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
    let sink = || Arc::new(Quiet) as Arc<dyn Sink>;
    let tabs = vec![(OPEN.to_owned(), sink()), (SHUT.to_owned(), sink())];
    let app = App::new(Arc::clone(&store), broadcast::channel(64).0, tabs);
    let auth = Arc::new(
        Auth::new(Sites {
            origin: format!("http://{LANDING}"),
        })
        .with_factories([OPEN.to_owned(), SHUT.to_owned()])
        .with_host_sites(true),
    );
    app.sign_in_with(Arc::clone(&auth));
    let jules = Person::new("jules".into(), "gho_jules".into());
    let again = Person::new("jules".into(), "gho_jules_2".into());
    let stranger = Person::new("mallory".into(), "gho_mallory".into());
    let world = |f: &str, private: bool| {
        let (w, said) = (World::new(), word(f));
        let mut w = w.ticket(1, |t| {
            t.title(&format!("ticket {said}"))
                .text(&format!("text {said}"))
                .comment("jules", &format!("comment {said}"))
        });
        for (p, login) in [(&jules, "jules"), (&again, "jules"), (&stranger, "mallory")] {
            w = w
                .with_account(login, AccountKind::Person, Standing::Read)
                .person(p.key(), login);
        }
        if private { w.private() } else { w }
    };
    let host = Host::default();
    host.say(&stranger, Says::Hides);
    let repo = |f: &str| format!("acme/{}", word(f));
    app.set_known(Known {
        factories: [OPEN, SHUT, ALONE].map(str::to_owned).into(),
        repos: [OPEN, SHUT].map(|f| (f.to_owned(), repo(f))).into(),
        endpoints: Vec::new(),
    });
    app.keep_tickets(
        [OPEN, SHUT].map(|f| setup_of(f, &repo(f))).into(),
        BTreeMap::from([
            (
                OPEN.to_owned(),
                Arc::new(FakeSite::new(&world(OPEN, false))) as Arc<dyn Site>,
            ),
            (SHUT.to_owned(), host.over(&world(SHUT, true))),
        ]),
    );
    let instance = dir.path().join("instance.env");
    std::fs::write(&instance, "TEHAS_ALLOWED_LABELERS=\"jules\"\n").unwrap();
    app.read_labellers(&[Chatless {
        setup: setup_of(ALONE, ""),
        instance,
    }]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::clone(&app).serve(listener));
    Rig {
        _dir: dir,
        addr,
        app,
        store,
        host,
        jules,
        again,
        stranger,
        auth,
    }
}

impl Rig {
    /// `path` of `host`, asked by `who` or by somebody not signed in.
    pub(crate) async fn open(
        &self,
        who: Option<&Person>,
        host: &str,
        path: &str,
    ) -> Response<Incoming> {
        let cookie = who.map(|p| self.cookie(p));
        self.ask(
            host,
            path,
            cookie.map(|c| ("cookie", c)).into_iter().collect(),
        )
        .await
    }

    /// The landing site's session of `p`.
    pub(crate) fn cookie(&self, p: &Person) -> String {
        let id = self.auth.session_for(p.clone(), seconds_now()).unwrap();
        format!("industry_session={id}")
    }

    /// `path` of `host`, asked with `headers`.
    pub(crate) async fn ask(
        &self,
        host: &str,
        path: &str,
        headers: Vec<(&str, String)>,
    ) -> Response<Incoming> {
        self.send("GET", host, path, headers, "").await
    }

    async fn send(
        &self,
        method: &str,
        host: &str,
        path: &str,
        headers: Vec<(&str, String)>,
        body: &'static str,
    ) -> Response<Incoming> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        tx.send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap()
    }

    pub(crate) async fn get(&self, who: &Person, host: &str, path: &str) -> (u16, String) {
        let r = self.open(Some(who), host, path).await;
        let status = r.status().as_u16();
        let body = r.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// The landing page `who` gets, whole.
    async fn page(&self, who: &Person) -> String {
        let (status, page) = self.get(who, LANDING, "/").await;
        assert_eq!(status, 200, "{page}");
        page
    }

    /// What of it is not the bar, which names every factory.
    async fn cards(&self, who: &Person) -> String {
        beside_the_bar(&self.page(who).await)
    }
}

/// `page` without the shell's bar.
pub(crate) fn beside_the_bar(page: &str) -> String {
    let (before, rest) = page.split_once("<header class=\"shell-bar\">").unwrap();
    let (_, after) = rest.split_once("</header>").unwrap();
    format!("{before}{after}")
}

/// The word that stands in every text a factory gives, beside its name.
pub(crate) fn word(f: &str) -> String {
    f.replace("acme-", "kissa")
}

fn factory(f: &str, running: u32, now: i64) -> wire::Factory {
    let w = word(f);
    let some = || Some(w.clone());
    wire::Factory {
        name: f.to_owned(),
        priority: format!("priority {w}"),
        tag: format!("tag {w}"),
        installed: Some(format!("installed {w}")),
        running,
        cycles: Some(2),
        plan: Some(true),
        why: Some(format!("why {w}")),
        held: 0,
        passed_over: false,
        waiting: Some(3),
        stuck: true,
        stuck_for: 77,
        blockers: vec![format!("blocker {w}")],
        problem: Some(format!("problem {w}")),
        limit_at: None,
        hold: Some(wire::Hold {
            since: w.clone(),
            by: w.clone(),
            reason: some(),
            stopped: true,
        }),
        analytics: some(),
        versions: Some(factory_api::Versions {
            platform: factory_api::PlatformVersion {
                release: some(),
                latest: some(),
                behind: Some(true),
            },
            rukas: Default::default(),
        }),
        alerts: vec![wire::alerts::Alert {
            kind: wire::alerts::Kind::HeldByOne,
            since: now - 60,
            text: format!("alert {w}"),
            link: format!("https://example.org/{w}"),
        }],
        refreshes: Default::default(),
        adapter: wire::AdapterRow::unreadable(w.clone()),
    }
}

/// The industry's status: the open factory in the pool `main` beside the
/// private one, and the one with no known repository in a pool of its own.
/// Each has a liveness part that fails, a stale line, and an annex that is
/// on for it alone. Every field is written out, so a new one is looked at
/// here.
fn status(now: i64) -> wire::View {
    let all = [OPEN, SHUT, ALONE];
    let pool = |name: &str, factories| wire::Pool {
        name: name.to_owned(),
        ceiling: 8,
        max_wait: 10,
        factories,
    };
    let annex = |name: String, factories: &[&str]| wire::Annex {
        fault: Some(format!("fault {name}")),
        name,
        factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        release: None,
        reachable: Some(false),
        view_list_at: None,
        plugins: Vec::new(),
        plugins_fault: None,
    };
    let mut annexes = vec![annex("yard".into(), &all)];
    annexes.extend(all.map(|f| annex(format!("annex {}", word(f)), &[f])));
    wire::View {
        api: wire::API,
        at: now,
        pools: vec![
            pool("main", vec![factory(OPEN, 1, now), factory(SHUT, 4, now)]),
            pool(
                &format!("pool-{}", word(ALONE)),
                vec![factory(ALONE, 1, now)],
            ),
        ],
        liveness: all
            .iter()
            .map(|f| wire::Part {
                name: format!("{f} chat {}", word(f)),
                factory: Some((*f).to_owned()),
                failing_since: Some(now - 600),
                why: Some(format!("fails {}", word(f))),
            })
            .chain([wire::Part {
                name: "workshop".to_owned(),
                factory: None,
                failing_since: None,
                why: None,
            }])
            .collect(),
        alerts: all
            .map(|f| wire::Alert {
                at: now,
                part: word(f),
                factory: Some(f.to_owned()),
                failing: true,
                text: word(f),
            })
            .into(),
        features: vec!["ledger".to_owned()],
        lines: all
            .map(|f| wire::Line {
                factory: f.to_owned(),
                record: None,
                problem: Some(format!("line {}", word(f))),
            })
            .into(),
        disk: None,
        skill_repos: Vec::new(),
        view_lists: Vec::new(),
        annexes,
        events: Vec::new(),
        apis: BTreeMap::new(),
    }
}

/// The gate's usage: each factory's own work, and a person's local work on
/// it.
fn usage(now: i64) -> wire::Answer {
    let day = |fmt: &str| {
        chrono::DateTime::from_timestamp(now, 0)
            .unwrap()
            .format(fmt)
            .to_string()
    };
    let rows = |at: String| -> Vec<Value> {
        [OPEN, SHUT, ALONE]
            .iter()
            .flat_map(|f| {
                ["-".to_owned(), format!("person-{}", word(f))].map(|person| {
                    json!({"at": at, "factory": f, "person": person, "issue": null,
                           "pool": "main", "model": "m", "requests": 1, "unknown": 0,
                           "input": 60, "output": 40, "cached": 0})
                })
            })
            .collect()
    };
    let flights = rows(String::new());
    serde_json::from_value(json!({
        "at": day("%Y-%m-%dT%H:%M:%SZ"), "live_at": null, "behind_bytes": 0,
        "in_flight": flights, "last_5m": flights, "last_60m": flights,
        "minutes": rows(day("%Y-%m-%dT%H:%M")), "hours": rows(day("%Y-%m-%dT%H")),
        "days": rows(day("%Y-%m-%d")),
        "by_issue": {(SHUT): {"7": {"input": 1, "output": 1}}},
        "unreadable": 1, "first_error": word(SHUT),
    }))
    .unwrap()
}

/// What of the open factory is older than everything of the others.
fn acts(now: i64) -> Vec<Act> {
    let act = |seq: i64, at: i64, f: &str| Act {
        seq,
        at,
        factory: f.to_owned(),
        issue: 7,
        verb: "file".to_owned(),
        detail: format!("act {}", word(f)),
    };
    let mut all = vec![act(1, now - 9000, OPEN)];
    for n in 0..30 {
        all.push(act(10 + n, now - 100 + n, SHUT));
        all.push(act(50 + n, now - 100 + n, ALONE));
    }
    all
}

impl Rig {
    /// Every read of the pages that show all factories, with each factory's
    /// word in each of its texts.
    pub(crate) fn fill(&self) {
        let now = seconds_now();
        self.app.set_status(status(now));
        self.app.set_usage(usage(now), now).unwrap();
        self.app.board().set_activity(acts(now));
        for (n, f) in [OPEN, SHUT, ALONE].iter().enumerate() {
            let closed = chrono::DateTime::from_timestamp(now - 7200, 0).unwrap();
            let started = chrono::DateTime::from_timestamp(now - 10800, 0).unwrap();
            let said =
                |t: chrono::DateTime<chrono::Utc>| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
            let issue = 7 + n;
            let items = crate::ports_fake::closed_items(&[json!({
                "__typename": "Issue", "number": issue, "title": format!("title {}", word(f)),
                "state": "CLOSED", "stateReason": "COMPLETED", "closedAt": said(closed),
                "body": format!("body {}", word(f)), "labels": {"nodes": []},
                "subIssues": {"nodes": []}, "closedByPullRequestsReferences": {"nodes": []},
            })]);
            let board = self.app.board();
            board.closed_read(f, workshop_sync::Closed::read(items, now - 90000), now);
            let ran = json!({"kind": "work", "issue": issue, "started": said(started),
                             "ended": said(closed), "outcome": "merged"});
            let lines = crate::achievements_panel::history_lines(vec![ran], false);
            board.history_read(f, lines, now);
            board.history_failed(f, format!("history {}", word(f)), now);
        }
    }
}

/// The bar names every factory with a chat to whoever is signed in, and
/// the sentence of the page rests on that.
#[tokio::test]
async fn the_bar_names_the_factories_to_whoever_is_signed_in() {
    let r = rig().await;
    let page = r.page(&r.stranger).await;
    let bar = page.split_once("</header>").unwrap().0;
    for f in [OPEN, SHUT] {
        assert!(
            bar.contains(&format!("href=\"/factory/{f}\">{f}</a>")),
            "{bar}"
        );
    }
}

/// The landing page shows a person the factories they may read, and says
/// nothing of the others beside the bar: no name, no count, no card.
#[tokio::test]
async fn the_landing_page_shows_what_a_person_may_read() {
    let r = rig().await;
    r.fill();
    let (reads, not) = (r.cards(&r.jules).await, r.cards(&r.stranger).await);
    let mut wrong = Vec::new();
    for f in [OPEN, SHUT, ALONE] {
        for text in [
            "alert", "why", "problem", "blocker", "tag", "fails", "line", "act", "title",
        ] {
            let text = format!("{text} {}", word(f));
            if !reads.contains(&text) {
                wrong.push(format!("jules does not see {text:?}"));
            }
            if not.contains(&text) != (f == OPEN) {
                wrong.push(format!(
                    "the stranger and {text:?}: {}",
                    not.contains(&text)
                ));
            }
        }
        if not.contains(f) != (f == OPEN) {
            wrong.push(format!("the stranger and the name {f}"));
        }
    }
    let counts = [
        // The parts and annexes that fail, and the lines that are missing.
        ("3 of 4 failing", "7 of 8 failing"),
        ("0 stale, 1 missing", "0 stale, 3 missing"),
        // A total of the pool names nobody.
        ("5 of 8 cycles running", "5 of 8 cycles running"),
    ];
    for (few, all) in counts {
        if !not.contains(few) {
            wrong.push(format!("the stranger does not see {few:?}"));
        }
        if !reads.contains(all) {
            wrong.push(format!("jules does not see {all:?}"));
        }
    }
    for page in [&reads, &not] {
        if page.contains(SAID) || page.contains("on for no factory") {
            wrong.push("a settled page says what is not so".to_owned());
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Somebody who may read no factory at all is told so, with no word on what
/// there is.
#[tokio::test]
async fn a_person_who_may_read_no_factory_is_told_so() {
    let r = rig().await;
    r.fill();
    r.app.set_known(Known {
        factories: [SHUT, ALONE].map(str::to_owned).into(),
        repos: [(SHUT.to_owned(), "acme/kissashut".to_owned())].into(),
        endpoints: Vec::new(),
    });
    let page = r.cards(&r.stranger).await;
    assert!(
        page.contains("No factory here that you may read."),
        "{page}"
    );
    for not in [
        "No pools",
        "id=\"activity\"",
        "id=\"achievements\"",
        SAID,
        "acme-",
    ] {
        assert!(!page.contains(not), "{not}: {page}");
    }
}

/// The names of the people whose local work a factory's use holds are told
/// to its readers; the totals are everybody's.
#[tokio::test]
async fn the_use_names_people_to_the_readers_of_their_factory() {
    let r = rig().await;
    r.fill();
    let person = |f: &str| format!("local work, person-{}: 100 tokens", word(f));
    for path in ["/", "/usage.json"] {
        let (_, reads) = r.get(&r.jules, LANDING, path).await;
        let (_, not) = r.get(&r.stranger, LANDING, path).await;
        for f in [OPEN, SHUT, ALONE] {
            assert!(reads.contains(&person(f)), "{path}, jules: {f}");
            assert_eq!(
                not.contains(&person(f)),
                f == OPEN,
                "{path}, the stranger: {f}"
            );
        }
        assert!(
            not.contains("local work, others: 200 tokens"),
            "{path}: {not}"
        );
        for page in [&reads, &not] {
            assert!(page.contains("m: 600 tokens"), "{path}: the total stays");
            assert!(page.contains("<b>300</b> tokens were local work"), "{path}");
        }
    }
}

/// The chat lists the factories a person may read, whole or not at all.
#[tokio::test]
async fn the_chat_lists_what_a_person_may_read() {
    let r = rig().await;
    for (who, want) in [(&r.jules, vec![OPEN, SHUT]), (&r.stranger, vec![OPEN])] {
        let mut want = want;
        want.sort_unstable();
        let (status, body) = r.get(who, CHAT, "/api/factories").await;
        assert_eq!(status, 200, "{body}");
        let list: Vec<Value> = serde_json::from_str(&body).unwrap();
        let names: Vec<&str> = list.iter().map(|f| f["name"].as_str().unwrap()).collect();
        assert_eq!(names, want, "{}", who.login);
    }
}

/// While a right is not known the page shows the rest and says that it is
/// being asked, never that there is nothing; once it is known, the next
/// look has the cards and the sentence is gone.
#[tokio::test]
async fn a_right_that_is_not_known_yet_is_said_and_the_cards_come() {
    let r = rig().await;
    r.fill();
    r.host.say(&r.jules, Says::Waits);
    let shut = format!("why {}", word(SHUT));
    let page = r.cards(&r.jules).await;
    assert!(page.contains(SAID), "{page}");
    assert!(page.contains(&format!("why {}", word(OPEN))) && !page.contains(&shut));
    assert!(!page.contains(SHUT), "it says which: {page}");
    let (status, body) = r.get(&r.jules, CHAT, "/api/factories").await;
    assert!(status == 202 && !body.contains(SHUT), "{status} {body}");
    r.host.say(&r.jules, Says::Lets);
    let page = r.cards(&r.jules).await;
    assert!(page.contains(&shut) && !page.contains(SAID), "{page}");
    assert_eq!(r.get(&r.jules, CHAT, "/api/factories").await.0, 200);
    assert_eq!(r.host.asked(&r.jules), 1);
}

/// One question goes to the code host for each person and factory in the
/// time its answer is kept, however many pages and files are asked for at
/// once, whatever the answer is.
#[tokio::test]
async fn one_question_for_each_person_and_factory_is_asked() {
    for says in [Says::Lets, Says::Hides, Says::Fails] {
        let r = rig().await;
        r.fill();
        r.host.say(&r.jules, Says::Waits);
        let shut = format!("/factory/{SHUT}");
        let paths = [
            (LANDING, "/"),
            (LANDING, "/usage.json"),
            (CHAT, "/api/factories"),
            (LANDING, shut.as_str()),
        ];
        let all = (0..5).flat_map(|_| paths);
        let tabs = futures_all(
            all.map(|(host, path)| r.get(&r.jules, host, path))
                .collect(),
        );
        let then = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(r.host.asked(&r.jules), 1, "while it is under way");
            r.host.say(&r.jules, says.clone());
        };
        tokio::join!(tabs, then);
        for _ in 0..3 {
            for (host, path) in &paths[..3] {
                r.get(&r.jules, host, path).await;
            }
        }
        assert_eq!(r.host.asked(&r.jules), 1);
        assert_eq!(r.host.asked(&r.stranger), 0);
        // An answer that was no answer is not a no: the page goes on saying
        // that it is asking.
        let page = r.cards(&r.jules).await;
        assert_eq!(page.contains(SAID), matches!(says, Says::Fails), "{page}");
    }
}

/// Runs them side by side to their ends.
pub(crate) async fn futures_all<F: Future>(mut all: Vec<F>) {
    let mut all: Vec<_> = all.drain(..).map(|f| Some(Box::pin(f))).collect();
    std::future::poll_fn(|cx| {
        for f in &mut all {
            if f.as_mut().is_some_and(|f| f.as_mut().poll(cx).is_ready()) {
                *f = None;
            }
        }
        if all.iter().all(Option::is_none) {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
}

impl Rig {
    /// The landing page and the chat's list answer the session of `cookie`
    /// with what jules may read, twice.
    async fn stays(&self, cookie: &str) {
        let all = [(LANDING, "/"), (CHAT, "/api/factories")];
        for (host, path) in all.iter().chain(&all) {
            let r = self
                .ask(host, path, vec![("cookie", cookie.to_owned())])
                .await;
            let status = r.status().as_u16();
            let body = r.into_body().collect().await.unwrap().to_bytes();
            let body = String::from_utf8_lossy(&body);
            assert!(
                status == 200 && body.contains(&word(SHUT)),
                "{path}: {status} {body}"
            );
        }
    }

    fn lives(&self, cookie: &str) -> bool {
        self.auth.person(Some(cookie), seconds_now()).is_some()
    }
}

/// A sign-in the code host takes no more ends its session, and the next
/// sign-in of the same person stays: the refusal was of the one before.
#[tokio::test]
async fn a_new_sign_in_stays_after_one_that_was_refused() {
    let r = rig().await;
    r.fill();
    r.host.say(&r.jules, Says::Refuses);
    let old = r.cookie(&r.jules);
    r.ask(LANDING, "/", vec![("cookie", old.clone())]).await;
    assert!(!r.lives(&old), "the refused sign-in ends");
    let page = r.ask(LANDING, "/", vec![("cookie", old)]).await;
    let page = page.into_body().collect().await.unwrap().to_bytes();
    assert!(!String::from_utf8_lossy(&page).contains(&word(OPEN)));
    r.stays(&r.cookie(&r.again)).await;
}

/// A question asked with one sign-in is under way when the person signs in
/// again. Its refusal ends the session that asked, and the newer one asks with
/// its own sign-in.
#[tokio::test]
async fn a_refusal_that_comes_late_ends_the_session_that_asked() {
    let r = rig().await;
    r.fill();
    r.host.say(&r.jules, Says::Waits);
    let old = r.cookie(&r.jules);
    r.ask(LANDING, "/", vec![("cookie", old.clone())]).await;
    let new = r.cookie(&r.again);
    let refused = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        r.host.say(&r.jules, Says::Refuses);
    };
    tokio::join!(r.stays(&new), refused);
    // The newer sign-in waits for no question of the older one, so its pages
    // may be done before the refusal is heard.
    let heard = async {
        while r.lives(&old) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(5), heard).await;
    assert!(!r.lives(&old) && r.lives(&new));
    assert_eq!((r.host.asked(&r.jules), r.host.asked(&r.again)), (1, 1));
}

/// The code host refuses the app of one factory of three, or gives it no
/// answer, and the person's own sign-in is good: that factory is not found
/// out, the two others show, and the person stays signed in, on its own page
/// and at a press too.
#[tokio::test]
async fn a_factory_whose_app_is_refused_signs_nobody_out() {
    let server = Fault::Server { applied: false };
    for out in [
        (Out::AppOpens, Fault::SignedOut),
        (Out::AppAsks, Fault::SignedOut),
        (Out::AppOpens, server),
        (Out::AppAsks, server),
        (Out::AppAsks, Fault::Timeout),
    ] {
        let r = rig().await;
        r.fill();
        *r.host.out.lock().unwrap() = Some(out);
        let cookie = r.cookie(&r.jules);
        let with = || vec![("cookie", cookie.clone())];
        let text = async |r: Response<Incoming>| {
            let status = r.status().as_u16();
            let body = r.into_body().collect().await.unwrap().to_bytes();
            (status, String::from_utf8_lossy(&body).into_owned())
        };
        for _ in 0..2 {
            let (status, page) = text(r.ask(LANDING, "/", with()).await).await;
            assert_eq!(status, 200, "{out:?}: {page}");
            for f in [OPEN, ALONE] {
                assert!(page.contains(&format!("why {}", word(f))), "{out:?}: {f}");
            }
            assert!(
                page.contains(SAID) && !page.contains(&word(SHUT)),
                "{out:?}"
            );
            let (status, list) = text(r.ask(CHAT, "/api/factories", with()).await).await;
            assert!(
                status == 202 && list.contains(OPEN),
                "{out:?}: {status} {list}"
            );
            assert!(!list.contains(SHUT), "{out:?}: {list}");
        }
        let page = format!("/factory/{SHUT}");
        let ticket = format!("/api/{SHUT}/ticket/1/say");
        let mut press = with();
        press.push(("origin", format!("http://{CHAT}")));
        press.push(("content-type", "application/json".to_owned()));
        for (what, answer) in [
            ("page", r.ask(LANDING, &page, with()).await),
            (
                "press",
                r.send("POST", CHAT, &ticket, press, r#"{"text":"Noted."}"#)
                    .await,
            ),
        ] {
            let (status, said) = text(answer).await;
            assert_eq!(status, 502, "{out:?}, {what}: {said}");
            assert!(
                said.contains("read the repository"),
                "{out:?}, {what}: {said}"
            );
            let says = "no longer takes the adapter's app's token";
            let refused = matches!(out.1, Fault::SignedOut);
            assert_eq!(said.contains(says), refused, "{out:?}, {what}: {said}");
            assert!(!said.contains("your sign-in"), "{out:?}, {what}: {said}");
            assert!(r.lives(&cookie), "{out:?}, {what}");
        }
        assert!(
            r.store
                .chat(
                    SHUT,
                    1,
                    workshop_sync::Whose {
                        login: "jules",
                        account: "1"
                    }
                )
                .unwrap()
                .is_empty()
        );
    }
}

/// The person's own sign-in refused at the question who they are ends it.
#[tokio::test]
async fn a_person_whose_sign_in_is_refused_is_signed_out() {
    let r = rig().await;
    *r.host.out.lock().unwrap() = Some((Out::Person, Fault::SignedOut));
    let cookie = r.cookie(&r.jules);
    r.ask(LANDING, "/", vec![("cookie", cookie.clone())]).await;
    assert!(!r.lives(&cookie));
}
