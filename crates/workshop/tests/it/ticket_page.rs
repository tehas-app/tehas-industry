//! The ticket page (spec `docs/specs/2026-11-05-ticket-state.md`, "The
//! ticket page"): served by workshop's chat site and, its home under the host
//! bridge (spec `docs/specs/2026-11-08-host-bridge.md`), on each factory's
//! own site under `/host/`, with GitHub stood in for.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use queue::ticket::Source;
use queue::{Epic, Pin, State, View};
use serde_json::{Value, json};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::pages;
use workshop::web::{self, App};
use workshop::{
    KIT_JS, LANDING_JS, STREAM_JS, SWAP_JS, THEME_BEESKNEES26_CSS, THEME_INDUSTRY_CSS, TICKET_CSS,
    TICKET_JS,
};
use workshop_auth::{Auth, COOKIE, HOST_COOKIE, HOST_NONCE, IDLE, Person, Sites};
use workshop_sessions::Sink;
use workshop_sync::Floor;
use workshop_sync::assistant::{self, Answer, Ask, Call, Message, Runs, Tool};

use crate::ports_fake;
use crate::support::{Quiet, item, seconds};
use workshop_sync::ticket_chat::{self, Fut, Setup};
use workshop_sync::{ChatKind, ChatRow, HistoryRow, Store, Whose};

const MANAGED: &str = "acme-web";
const LABELS: &str = "acme-api";
const CHAT: &str = "chat.example.org";

fn dir() -> TestDir {
    TestDir::new("workshop-ticket")
}

fn stamp() -> String {
    chrono::DateTime::from_timestamp(seconds(), 0)
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn comment(who: &str, body: &str) -> Value {
    json!({
        "createdAt": "2026-11-04T09:00:00Z",
        "author": {"login": who},
        "editor": null,
        "body": body,
    })
}

fn issue(n: u64, labels: &[&str], comments: Vec<Value>) -> Value {
    json!({
        "__typename": "Issue",
        "number": n,
        "title": format!("Issue {n}"),
        "state": "OPEN",
        "url": format!("https://github.com/acme/acme-web/issues/{n}"),
        "createdAt": "2026-11-04T08:40:00Z",
        "body": format!("What issue {n} asks for."),
        "author": {"login": "jules"},
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "comments": {"nodes": comments},
        "timelineItems": {"nodes": []},
    })
}

/// GitHub, as the ticket page reaches it: tehas's fake World behind a
/// site that counts each ticket's reads, and while `held` is set holds a
/// read until it is cleared. `issues` keeps each issue as the test wrote
/// it, the 1.x read's shape, for the sync's copy of the queue.
struct Fake {
    site: ports_fake::Counted,
    issues: Mutex<BTreeMap<u64, Value>>,
    /// The plugin skills the factory's floor answers; none read: an error.
    skills: Mutex<Option<factory_api::PluginSkills>>,
    /// Every answer asked of the factory's `tehas answer`.
    answers: Mutex<Vec<factory_api::factory::AnswerAsk>>,
    /// Every ticket asked of the factory's `tehas question`.
    questions: Mutex<Vec<u64>>,
    /// What its `tehas question` prints in place of tehas's sample of a
    /// planning question.
    asks: Mutex<Option<&'static str>>,
    /// The `planning` of the factory's `tehas status --json`: none of its
    /// own turns unless a test sets another shape, null among them for
    /// turns that did not read.
    planning: Mutex<Value>,
}

/// One press as GitHub got it: the note and its markers, the labels taken
/// off and put on, and the close, from the World's writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Pressed {
    comment: String,
    markers: Vec<tehas_ports::Marker>,
    remove: Vec<String>,
    add: Vec<String>,
    close: Option<tehas_ports::CloseReason>,
}

/// tehas's samples of `tehas question --json`: a planning question and a
/// stop.
const QUESTION_PLAN: &str = include_str!("../../../../vendor/tehas/api/question.plan.json");
const QUESTION_PARK: &str = include_str!("../../../../vendor/tehas/api/question.sample.json");

impl Default for Fake {
    fn default() -> Self {
        let world = tehas_ports::fake::World::new();
        // GitHub's clock is ours, as a press's time is read against it.
        world.set_now(tehas_ports::At::new(seconds()));
        // The people signed in: jules may set marks, the teammate too, and
        // a reader may only comment. `ghost` is one whose token GitHub
        // stops taking, once a test says so (`Server::ghost_out`).
        for (login, standing) in [
            ("jules", tehas_ports::Standing::Write),
            ("teammate", tehas_ports::Standing::Write),
            ("reader", tehas_ports::Standing::Read),
            ("ghost", tehas_ports::Standing::Read),
        ] {
            world
                .clone()
                .with_account(login, tehas_ports::AccountKind::Person, standing);
        }
        Fake {
            site: ports_fake::Counted::new(&world),
            issues: Mutex::default(),
            skills: Mutex::default(),
            answers: Mutex::default(),
            questions: Mutex::default(),
            asks: Mutex::default(),
            planning: Mutex::new(json!([])),
        }
    }
}

impl Fake {
    /// `person` is known to the World by the key of their own session.
    fn sign_in(&self, person: &Person) {
        self.site
            .world()
            .clone()
            .person(person.key(), person.login.as_str());
    }

    fn world(&self) -> &tehas_ports::fake::World {
        self.site.world()
    }

    fn reads(&self, n: u64) -> u32 {
        self.site.reads(n)
    }

    /// Waits until issue `n` was read `count` times.
    async fn read_times(&self, n: u64, count: u32) {
        self.site.read_times(n, count).await;
    }

    /// While set, a read waits until it is cleared.
    fn hold(&self, held: bool) {
        self.site.hold(held);
    }

    /// Issue `v` as GitHub holds it now: its comments and labels are those
    /// of `v` alone.
    fn put(&self, v: Value) {
        let n = v["number"].as_u64().unwrap();
        let named = ports_fake::replace(self.world(), &v);
        self.site.name(&named);
        self.issues.lock().unwrap().insert(n, v);
    }

    /// Each press a person made, in order: the ticket, what it wrote, and
    /// the token of the person who pressed.
    fn writes(&self) -> Vec<(u64, Pressed, String)> {
        use tehas_ports::{AccountKind, TicketKey, Write};
        let mut out: Vec<(u64, Pressed, String)> = Vec::new();
        for w in self.world().wrote() {
            if w.by.kind == AccountKind::Ours {
                continue;
            }
            let token = format!("tok-{}", w.by.login.as_str().replace("teammate", "mate"));
            let n = |k: &TicketKey| match k {
                TicketKey::Number(n) => n.get(),
                _ => 0,
            };
            let label = queue::ticket::label_of;
            match w.what {
                Write::TicketNote {
                    ticket,
                    body,
                    markers,
                } => out.push((
                    n(&ticket),
                    Pressed {
                        comment: match body {
                            tehas_ports::Body::Text(t) => t,
                            _ => String::new(),
                        },
                        markers,
                        ..Pressed::default()
                    },
                    token,
                )),
                Write::Mark { ticket, mark } => {
                    last(&mut out, n(&ticket), token).add.push(label(&mark))
                }
                Write::Unmark { ticket, mark } => {
                    last(&mut out, n(&ticket), token).remove.push(label(&mark));
                }
                Write::Close { ticket, reason } => {
                    last(&mut out, n(&ticket), token).close = Some(reason)
                }
                _ => {}
            }
        }
        out
    }

    fn set_labels(&self, n: u64, labels: &[&str]) {
        let labels: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
        ports_fake::set_labels(self.world(), n, &labels);
    }

    /// What `tehas status --json` gives for `planning`: the empty list by
    /// default, or null for turns that did not read.
    fn set_planning(&self, turns: Value) {
        *self.planning.lock().unwrap() = turns;
    }
}

/// The press `n`'s write belongs to: the last one, or a new one when the
/// last is of another ticket or person.
fn last(out: &mut Vec<(u64, Pressed, String)>, n: u64, token: String) -> &mut Pressed {
    if !out.last().is_some_and(|(m, _, t)| *m == n && *t == token) {
        out.push((n, Pressed::default(), token));
    }
    &mut out.last_mut().unwrap().1
}

/// The factory as the gate reads it for the progress line: a cycle on #400
/// at step 9 of 11, and one planning turn before it. The labels factory
/// does not answer.
/// The factory's floor, with the plugin skills `Fake` holds.
struct Floors(Arc<Fake>);

impl Floor for Floors {
    fn status<'a>(&'a self, factory: &'a str) -> Fut<'a, factory_api::Status> {
        Box::pin(async move {
            if factory != MANAGED {
                return Err("the gate did not answer in time".to_owned());
            }
            let since = chrono::DateTime::from_timestamp(seconds(), 0)
                .unwrap()
                .to_rfc3339();
            factory_api::Status::parse(
                &json!({
                    "api": 1, "time": since, "age": 1, "stale": false, "state": "pass",
                    "reasons": [], "paused": {"local": false, "label": false},
                    "limit": {"state": "none"},
                    "running": [{"issue": 400, "since": since, "progress": {
                        "step": "lens-review", "stepNumber": 9, "stepTotal": 11, "round": 2,
                        "roundLimit": 3, "stepSince": since}}],
                    "planning": self.0.planning.lock().unwrap().clone(),
                })
                .to_string(),
            )
            .map_err(|e| e.to_string())
        })
    }

    fn history<'a>(&'a self, _: &'a str, n: u64) -> Fut<'a, factory_api::History> {
        Box::pin(async move {
            factory_api::History::parse(
                &json!({"api": 1, "runs": [
                    {"kind": "plan", "issue": n, "turn": 1,
                     "started": "2026-11-04T09:00:00Z", "ended": "2026-11-04T09:10:00Z"},
                    {"kind": "plan", "issue": n + 1, "turn": 1}
                ]})
                .to_string(),
            )
            .map_err(|e| e.to_string())
        })
    }
    fn skills<'a>(
        &'a self,
        _: &'a str,
        _: factory_api::ChatHost,
    ) -> Fut<'a, factory_api::PluginSkills> {
        let got = self.0.skills.lock().unwrap().clone();
        Box::pin(async move { got.ok_or_else(|| "not read here".to_owned()) })
    }

    /// tehas's sample of a planning question, or what the test set, as that
    /// ticket's, read as the gate reads what tehas printed.
    fn question<'a>(
        &'a self,
        _: &'a str,
        n: u64,
    ) -> Fut<'a, factory_api::factory::QuestionOutcome> {
        self.0.questions.lock().unwrap().push(n);
        let printed = self.0.asks.lock().unwrap().unwrap_or(QUESTION_PLAN);
        Box::pin(async move {
            let out = factory_api::factory::Output {
                status: Some(0),
                stdout: printed
                    .replace(r#""issue": 12"#, &format!(r#""issue": {n}"#))
                    .into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            };
            factory_api::factory::QuestionOutcome::read(n, &out)
        })
    }

    /// Recorded, as tehas's sample records a stop's retry, read as the gate
    /// reads what tehas printed.
    fn answer<'a>(
        &'a self,
        _: &'a str,
        ask: &'a factory_api::factory::AnswerAsk,
    ) -> workshop_sync::Answering<'a> {
        self.0.answers.lock().unwrap().push(ask.clone());
        Box::pin(async move {
            use factory_api::factory::Choice;
            const SAMPLE: &str = include_str!("../../../../vendor/tehas/api/answer.sample.json");
            const OPTION: &str = include_str!("../../../../vendor/tehas/api/answer.option.json");
            // tehas's sample of the kind of question answered, recording
            // the choice asked.
            let word = ask.choice().word().unwrap_or_else(|| "text".to_owned());
            let sample = match ask.choice() {
                Choice::Retry | Choice::RetryText | Choice::Park => {
                    SAMPLE.replace(r#""choice": "retry""#, &format!(r#""choice": "{word}""#))
                }
                Choice::Option(k) => OPTION.replace(r#""option": 2"#, &format!(r#""option": {k}"#)),
                Choice::Update => OPTION.replace(r#""choice": "option""#, r#""choice": "update""#),
                _ => OPTION
                    .replace(r#""choice": "option""#, &format!(r#""choice": "{word}""#))
                    .replace(r#""option": 2"#, r#""option": null"#),
            };
            let printed = sample
                .replace(r#""issue": 12"#, &format!(r#""issue": {}"#, ask.issue()))
                .replace(r#""by": "alice""#, &format!(r#""by": "{}""#, ask.by()));
            let out = factory_api::factory::Output {
                status: Some(0),
                stdout: printed.into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            };
            ask.outcome(&out)
                .map_err(workshop_sync::AnswerFault::Failed)
        })
    }
}

/// Epic #405 with parts #423, #424 and #425, in that order, #425 marked
/// blocked on #423; loose #398,
/// #399 and #400.
fn view() -> View {
    let mut epics = BTreeMap::new();
    epics.insert(
        405,
        Epic {
            epic: 405,
            title: "Ticket state".into(),
            parts: vec![
                item(423, State::CanStart),
                item(424, State::NeedsApproval),
                item(425, State::Waits(vec![423])),
            ],
        },
    );
    let mut loose = BTreeMap::new();
    for n in [398, 399, 400] {
        loose.insert(n, item(n, State::CanStart));
    }
    View {
        epics,
        loose,
        ..View::default()
    }
}

struct Server {
    _dir: TestDir,
    app: Arc<App>,
    auth: Arc<Auth>,
    addr: SocketAddr,
    store: Arc<Store>,
    fake: Arc<Fake>,
    jules: String,
    mate: String,
    /// Signed in, and may only comment on GitHub.
    reader: String,
    /// Signed in, with a token GitHub stops taking (`Server::ghost_out`).
    ghost: String,
    /// The key the ghost's session holds, for what the World was sent.
    ghost_key: String,
}

async fn server() -> Server {
    server_with(None).await
}

/// The server, with the assistant answering through `assistant` when given:
/// the model and the factory's status.
async fn server_with(assistant: Option<(Arc<dyn Ask>, Arc<dyn Runs>)>) -> Server {
    server_on(assistant, "http://industry.example.org", false).await
}

/// The server with the landing site at `landing`, and host sites when
/// `host_sites`.
async fn server_on(
    assistant: Option<(Arc<dyn Ask>, Arc<dyn Runs>)>,
    landing: &str,
    host_sites: bool,
) -> Server {
    server_read(assistant, landing, host_sites, Some(true), "jules", true).await
}

/// [`server_on`], with the factory's features read as `answer` says:
/// whether they list `answer`, or None for a sync that has not read them;
/// and jules written in `TEHAS_ALLOWED_LABELERS` as `labeller`. The workshop
/// knows both factories' repositories, `private` or not, and every person
/// here may read them.
async fn server_read(
    assistant: Option<(Arc<dyn Ask>, Arc<dyn Runs>)>,
    landing: &str,
    host_sites: bool,
    answer: Option<bool>,
    labeller: &str,
    private: bool,
) -> Server {
    let d = dir();
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(
        store.clone(),
        notify,
        vec![
            (MANAGED.to_owned(), sink.clone()),
            (LABELS.to_owned(), sink),
        ],
    );
    app.synced(MANAGED, view(), Vec::new()).await.unwrap();
    app.synced(LABELS, view(), Vec::new()).await.unwrap();
    let auth = Arc::new(
        Auth::new(Sites {
            origin: landing.into(),
        })
        .with_factories([MANAGED.to_owned(), LABELS.to_owned()])
        .with_host_sites(host_sites),
    );
    let at = seconds();
    let jules = Person::new("jules".into(), "tok-jules".into());
    // Each has an account of their own: a refusal of a token ends each sign-in
    // of its account.
    let of = |login: &str, account: &str, token: &str| {
        Person::signed_in(login.into(), account.into(), token.into(), i64::MAX)
    };
    let ghost = of("ghost", "2", "tok-ghost");
    let mate = of("teammate", "3", "tok-mate");
    let reader = of("reader", "4", "tok-reader");
    let jules_id = auth.open_session(jules.clone(), at).unwrap();
    let mate_id = auth.open_session(mate.clone(), at).unwrap();
    let reader_id = auth.open_session(reader.clone(), at).unwrap();
    let ghost_id = auth.open_session(ghost.clone(), at).unwrap();
    app.sign_in_with(auth.clone());
    let fake = Arc::new(Fake::default());
    // The World knows each by the key of their own session.
    for p in [&jules, &mate, &reader, &ghost] {
        fake.sign_in(p);
    }
    if private {
        fake.world().clone().private();
    }
    app.set_known(both_known());
    for n in [398, 399, 423, 424, 425] {
        fake.put(issue(n, &["tehas:ready"], Vec::new()));
    }
    fake.put(issue(400, &["tehas:ready", "tehas:running"], Vec::new()));
    let markers: BTreeSet<String> = [labeller.to_owned()].into();
    app.keep_tickets(
        vec![
            Setup {
                factory: MANAGED.into(),
                repo: "acme/acme-web".into(),
                tickets: settings::Tickets::Managed,
                markers: markers.clone(),
                machine: workshop_sync::obeya::Machine {
                    millwright: "tehas-app[bot]".into(),
                    factory: "tehas-app[bot]".into(),
                },
            },
            Setup {
                factory: LABELS.into(),
                repo: "acme/acme-api".into(),
                tickets: settings::Tickets::Labels,
                markers,
                machine: Default::default(),
            },
        ],
        BTreeMap::from([
            (MANAGED.to_owned(), fake.site.site()),
            (LABELS.to_owned(), fake.site.site()),
        ]),
    );
    if let Some((ask, runs)) = assistant {
        app.keep_assistant(ask, [(MANAGED.to_owned(), runs)].into());
    }
    app.keep_floor(Arc::new(Floors(fake.clone())));
    // A tehas 2.0 factory, as the sync reads its features.
    if let Some(has) = answer {
        app.board().answer_read(MANAGED, has);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.clone().serve(listener));
    Server {
        _dir: d,
        app,
        auth,
        addr,
        store,
        fake,
        jules: jules_id,
        mate: mate_id,
        reader: reader_id,
        ghost: ghost_id,
        ghost_key: ghost.key().to_owned(),
    }
}

impl Server {
    async fn send(
        &self,
        method: &str,
        path: &str,
        session: Option<&str>,
        body: Option<Value>,
    ) -> hyper::Response<Incoming> {
        let here = format!("http://{CHAT}");
        self.send_from(method, path, session, body, Some(&here))
            .await
    }

    /// A request as a browser sends it from the page at `origin`.
    async fn send_from(
        &self,
        method: &str,
        path: &str,
        session: Option<&str>,
        body: Option<Value>,
        origin: Option<&str>,
    ) -> hyper::Response<Incoming> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", CHAT);
        if let Some(s) = session {
            // By either name: the site reads its own scheme's.
            req = req.header("cookie", format!("{COOKIE}={s}; {HOST_COOKIE}={s}"));
        }
        if let Some(o) = origin {
            req = req.header("origin", o);
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        tx.send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap()
    }

    async fn ask(
        &self,
        method: &str,
        path: &str,
        session: Option<&str>,
        body: Option<Value>,
    ) -> (u16, String) {
        let resp = self.send(method, path, session, body).await;
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    async fn view(&self, session: &str, f: &str, n: u64) -> Value {
        let (status, body) = self
            .ask("GET", &format!("/api/{f}/ticket/{n}"), Some(session), None)
            .await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    async fn say(&self, session: &str, n: u64, text: &str) -> Value {
        let (status, body) = self
            .ask(
                "POST",
                &format!("/api/{MANAGED}/ticket/{n}/say"),
                Some(session),
                Some(json!({"text": text})),
            )
            .await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    async fn act(&self, session: &str, f: &str, n: u64, press: Value) -> (u16, Value) {
        let (status, body) = self
            .ask(
                "POST",
                &format!("/api/{f}/ticket/{n}/act"),
                Some(session),
                Some(press),
            )
            .await;
        (status, serde_json::from_str(&body).unwrap_or(Value::Null))
    }

    /// GitHub takes the ghost's token no longer.
    fn ghost_out(&self) {
        let key = tehas_ports::PersonKey::new(self.ghost_key.clone());
        self.fake.world().sign_out(&key);
    }

    async fn stream(&self, session: &str, n: u64) -> Stream {
        let resp = self
            .send(
                "GET",
                &format!("/api/{MANAGED}/ticket/{n}/events"),
                Some(session),
                None,
            )
            .await;
        assert_eq!(resp.status(), 200);
        Stream {
            body: resp.into_body(),
            buf: String::new(),
        }
    }
}

struct Stream {
    body: Incoming,
    buf: String,
}

impl Stream {
    /// The next whole view as the stream sends it: every part, as HTML,
    /// by name. A stream's first view is whole, and so is a full view after
    /// a first one, whose every part drops the first's mark.
    async fn view(&mut self) -> BTreeMap<String, String> {
        let mut parts = BTreeMap::new();
        while parts.len() < workshop::PARTS.len() {
            let (name, data) = self.event().await;
            let html = data.as_str().expect("a part is HTML").to_owned();
            assert!(parts.insert(name.clone(), html).is_none(), "{name} twice");
        }
        parts
    }

    /// The next part named `name`, as HTML.
    async fn part(&mut self, name: &str) -> String {
        loop {
            let (n, data) = self.event().await;
            if n == name {
                return data.as_str().expect("a part is HTML").to_owned();
            }
        }
    }

    /// The next named event: its name and its data.
    async fn event(&mut self) -> (String, Value) {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let event: String = self.buf.drain(..end + 2).collect();
                let data: String = event
                    .lines()
                    .filter_map(|l| l.strip_prefix("data: "))
                    .collect();
                if let Some(name) = event.lines().find_map(|l| l.strip_prefix("event: ")) {
                    return (name.to_owned(), serde_json::from_str(&data).unwrap());
                }
                continue;
            }
            let frame = tokio::time::timeout(Duration::from_secs(10), self.body.frame())
                .await
                .expect("an event within ten seconds")
                .expect("the stream is open")
                .unwrap();
            if let Ok(data) = frame.into_data() {
                self.buf.push_str(&String::from_utf8_lossy(&data));
            }
        }
    }
}

/// A press GitHub stopped after its note (the reader may comment, not
/// take a label off): the note is in the logbook, so the chat keeps the
/// press as cut short, logged at the note; nothing waits as pending, and
/// the answer says what stopped it.
#[tokio::test]
async fn a_press_cut_after_its_note_is_kept_as_cut_and_waits_for_nothing() {
    let s = server().await;
    let (status, why) = s
        .act(
            &s.reader,
            MANAGED,
            398,
            json!({"kind": "hold", "reason": "not yet"}),
        )
        .await;
    assert_eq!(status, 502, "{why}");
    let error = why["title"].as_str().unwrap_or("");
    let says = workshop::web::says(&tehas_ports::Outcome::Forbidden);
    assert!(error.contains(&says), "{why}");
    assert!(error.contains("Press it again"), "{why}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert!(writes[0].1.remove.is_empty(), "{writes:?}");
    let rows = s.store.chat(MANAGED, 398, who("reader")).unwrap();
    let press = rows.iter().find(|r| r.kind == ChatKind::Press).unwrap();
    assert!(press.text.ends_with("(cut short)"), "{}", press.text);
    assert!(press.logged.as_deref().is_some_and(|l| !l.is_empty()));
    assert_eq!(s.store.pending(MANAGED, 398).unwrap(), None);
}

/// A token GitHub no longer takes ends the person's sessions once: the
/// press answers 401, the session is gone, and the next press reaches no
/// site at all.
#[tokio::test]
async fn a_signed_out_press_ends_the_sessions_once() {
    let s = server().await;
    let ghost = tehas_ports::Actor::Person(tehas_ports::PersonKey::new(s.ghost_key.clone()));
    let row = s.say(&s.ghost, 398, "Noted.").await["chat"][0]["id"].clone();
    s.ghost_out();
    let (status, why) = s
        .act(&s.ghost, MANAGED, 398, json!({"kind": "log", "row": row}))
        .await;
    assert_eq!(status, 401, "{why}");
    assert_eq!(why["title"], "sign in first");
    let sent = s.fake.world().sent_by(&ghost);
    let (status, _) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/398"),
            Some(&s.ghost),
            None,
        )
        .await;
    assert_eq!(status, 401, "the session ended");
    let (status, _) = s
        .act(&s.ghost, MANAGED, 398, json!({"kind": "log", "row": row}))
        .await;
    assert_eq!(status, 401);
    assert_eq!(s.fake.world().sent_by(&ghost), sent, "nothing sent again");
    assert!(s.fake.writes().is_empty());
}

/// A number the site holds no ticket for is no ticket: the view is 404,
/// and a change's number is no ticket a duplicate may name.
#[tokio::test]
async fn not_found_means_no_ticket() {
    let s = server().await;
    let (status, _) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/9999"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 404);
    s.fake
        .world()
        .clone()
        .change(500, "work-500", |c| c.state(tehas_ports::ChangeState::Open));
    let (status, why) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"kind": "close", "reason": "duplicate", "of": 500}),
        )
        .await;
    assert_eq!(status, 409, "{why}");
    assert_eq!(why["title"], "There is no ticket #500 here.", "{why}");
    assert!(s.fake.writes().is_empty());
}

#[tokio::test]
async fn a_cold_open_reads_the_issue_once() {
    let s = server().await;
    let mut stream = s.stream(&s.jules, 398).await;
    assert!(stream.part("head").await.contains("#398</a>"));
    assert_eq!(s.fake.reads(398), 1);
}

#[tokio::test]
async fn two_streams_opened_together_read_the_issue_once() {
    let s = server().await;
    s.fake.hold(true);
    let mut first = s.stream(&s.jules, 398).await;
    let mut second = s.stream(&s.mate, 398).await;
    s.fake.read_times(398, 1).await;
    // Room for the second stream to reach the read the first holds.
    tokio::time::sleep(Duration::from_millis(100)).await;
    s.fake.hold(false);
    assert!(first.part("head").await.contains("#398</a>"));
    assert!(second.part("head").await.contains("#398</a>"));
    assert_eq!(s.fake.reads(398), 1);
}

#[tokio::test]
async fn a_stream_that_cannot_read_the_ticket_says_why() {
    let s = server().await;
    let mut stream = s.stream(&s.jules, 9999).await;
    let (name, data) = stream.event().await;
    assert_eq!(name, "failed");
    assert_eq!(data["status"], 404, "{data}");
    assert_eq!(data["error"], "The server answered 404.", "{data}");
}

fn texts(view: &Value) -> Vec<String> {
    view["chat"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["text"].as_str().unwrap().to_owned())
        .collect()
}

fn action<'a>(view: &'a Value, kind: &str) -> &'a Value {
    view["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == kind)
        .unwrap_or_else(|| panic!("no {kind} in {view}"))
}

/// `TEHAS_ALLOWED_LABELERS` keeps the spelling it was written in, GitHub's,
/// while a person's login is the identity port's, folded to lower case:
/// jules, listed as `JuleS`, still presses, and their chat from before 2.0,
/// kept under `JuleS`, is still theirs.
#[tokio::test]
async fn a_labeller_listed_in_another_case_presses_and_keeps_their_chat() {
    let s = server_read(
        None,
        "http://industry.example.org",
        false,
        Some(true),
        "JuleS",
        true,
    )
    .await;
    s.store
        .chat_answer(
            MANAGED,
            398,
            who("JuleS"),
            seconds(),
            "Kept before 2.0.",
            false,
        )
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(texts(&v), ["Kept before 2.0."], "{v}");
    // Held by someone else, Release assigns work, so it is jules's alone.
    let (status, v) = s
        .act(
            &s.mate,
            MANAGED,
            398,
            json!({"kind": "hold", "reason": "waits for the spec"}),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(action(&v, "release")["enabled"], false, "{v}");
    let (status, v) = s
        .act(&s.mate, MANAGED, 398, json!({"kind": "release"}))
        .await;
    assert_eq!(status, 409, "{v}");
    assert_eq!(v["title"], ticket_chat::NOT_ALLOWED);
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(action(&v, "release")["enabled"], true, "{v}");
    let (status, v) = s
        .act(&s.jules, MANAGED, 398, json!({"kind": "release"}))
        .await;
    assert_eq!(status, 200, "{v}");
    let (_, _, token) = s.fake.writes().last().cloned().unwrap();
    assert_eq!(token, "tok-jules");
}

#[tokio::test]
async fn a_chat_is_seen_only_by_its_person() {
    let s = server().await;
    let mine = s.say(&s.jules, 398, "Only for me to read").await;
    assert_eq!(texts(&mine), ["Only for me to read"]);
    assert_eq!(mine["chat"][0]["kind"], "say");
    let theirs = s.view(&s.mate, MANAGED, 398).await;
    assert!(!theirs.to_string().contains("Only for me"), "{theirs}");
    let other_ticket = s.view(&s.jules, MANAGED, 399).await;
    assert!(!other_ticket.to_string().contains("Only for me"));
    // Their stream starts from their own view too.
    let mut stream = s.stream(&s.mate, 398).await;
    assert!(!stream.part("chat").await.contains("Only for me"));
    // A row of someone else's chat cannot be logged by naming its id.
    let id = mine["chat"][0]["id"].as_i64().unwrap();
    let (status, _) = s
        .act(&s.mate, MANAGED, 398, json!({"kind": "log", "row": id}))
        .await;
    assert_eq!(status, 404);
    assert!(s.fake.writes().is_empty());
}

/// Two accounts that had one login after each other: neither reads the
/// other's chat on the page, in its first view, by a row's id or through
/// the assistant, and a turn under way for one is not the other's. A press
/// is everyone's, so the other sees it as a line.
#[tokio::test]
async fn a_login_another_account_had_shows_none_of_its_chat() {
    let model = Arc::new(Script {
        answers: Mutex::new([says("To the first."), says("To the second.")].into()),
        gate: Some(tokio::sync::Semaphore::new(0)),
        ..Script::default()
    });
    let s = server_with(Some((model.clone(), status()))).await;
    let mut sessions = Vec::new();
    for account in ["11", "22"] {
        let token = format!("tok-{account}");
        let p = Person::signed_in("jules".into(), account.into(), token, i64::MAX);
        s.fake.sign_in(&p);
        sessions.push(s.auth.open_session(p, seconds()).unwrap());
    }
    let (first, second) = (&sessions[0], &sessions[1]);
    let thinks = |v: &Value| v["assistant"]["thinking"] == true;

    let mine = s.say(first, 398, "Only for the first").await;
    assert!(thinks(&mine), "{mine}");
    let theirs = s.view(second, MANAGED, 398).await;
    assert!(!thinks(&theirs), "{theirs}");
    assert_eq!(theirs["chat"], json!([]));
    let id = mine["chat"][0]["id"].clone();
    let log = json!({"kind": "log", "row": id});
    let (status, why) = s.act(second, MANAGED, 398, log).await;
    assert_eq!(status, 404, "{why}");
    assert!(s.fake.writes().is_empty());

    // Each has a turn of their own, and it reads their own chat.
    assert!(thinks(&s.say(second, 398, "From the second").await));
    model.gate.as_ref().unwrap().add_permits(2);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let of = |account| Whose {
        login: "jules",
        account,
    };
    let rows = |account| s.store.chat(MANAGED, 398, of(account)).unwrap();
    while rows("11").len() < 2 || rows("22").len() < 2 {
        assert!(tokio::time::Instant::now() < deadline, "no answers");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let seen = model.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    let asked: Vec<String> = seen.iter().map(|(m, _)| format!("{m:?}")).collect();
    let of_second = asked.iter().find(|m| m.contains("From the second"));
    let of_second = of_second.expect("the second's turn");
    assert!(!of_second.contains("Only for the first"), "{of_second}");

    let hold = json!({"kind": "hold", "reason": "not yet"});
    let (status, v) = s.act(first, MANAGED, 398, hold).await;
    assert_eq!(status, 200, "{v}");
    let held = |v: &Value| {
        let chat = v["chat"].as_array().unwrap();
        let of = |r: &&Value| r["text"] == "jules held this: not yet";
        let kinds = chat.iter().filter(of).map(|r| r["kind"].clone());
        kinds.collect::<Vec<_>>()
    };
    assert_eq!(held(&v), ["press"], "{v}");
    let theirs = s.view(second, MANAGED, 398).await;
    assert_eq!(held(&theirs), ["line"], "{theirs}");
    assert!(!theirs.to_string().contains("the first"), "{theirs}");
    let mut stream = s.stream(second, 398).await;
    let part = stream.part("chat").await;
    assert!(part.contains("From the second"), "{part}");
    assert!(!part.contains("the first"), "{part}");
}

#[tokio::test]
async fn a_stream_for_398_carries_nothing_of_399() {
    let s = server().await;
    let mut stream = s.stream(&s.jules, 398).await;
    let first = stream.part("chat").await;
    assert!(first.contains("Your chat about #398"), "{first}");
    s.say(&s.jules, 399, "about the other one").await;
    s.act(
        &s.mate,
        MANAGED,
        399,
        json!({"kind": "hold", "reason": "not yet"}),
    )
    .await;
    s.say(&s.jules, 398, "about this one").await;
    loop {
        let (name, data) = stream.event().await;
        let text = data.as_str().unwrap().to_owned();
        assert!(
            name != "chat" || text.contains("Your chat about #398"),
            "{text}"
        );
        assert!(
            !text.contains("other one") && !text.contains("not yet"),
            "{text}"
        );
        if text.contains("about this one") {
            break;
        }
    }
}

/// The sync holds what GitHub holds of each of `numbers`, as the queue's
/// read would have left it.
fn synced_as_github(s: &Server, numbers: &[u64]) {
    let open = numbers
        .iter()
        .map(|&n| (n, s.fake.issues.lock().unwrap()[&n].clone()))
        .collect();
    s.app.board().open_read(
        MANAGED,
        crate::ports_fake::open_items(open),
        BTreeMap::new(),
    );
}

#[tokio::test]
async fn a_ticket_in_the_sync_paints_from_it_before_github_answers() {
    let s = server().await;
    s.fake.put(issue(
        398,
        &["tehas:ready"],
        vec![comment("teammate", "A comment from GitHub.")],
    ));
    synced_as_github(&s, &[398]);
    // The first view paints from the ticket as a page last read it, else
    // as the sync read it (the board's WorkItem since slice 18): this say
    // reads it.
    s.say(&s.jules, 398, "Kept in the workshop").await;
    s.fake.hold(true);
    let mut stream = s.stream(&s.jules, 398).await;
    let parts = stream.view().await;
    let head = &parts["head"];
    assert!(
        head.contains("data-partial") && head.contains("#398</a> Issue 398</h1>"),
        "{head}"
    );
    let book = &parts["logbook"];
    assert!(
        book.contains("data-partial") && book.contains("data-count=\"2\""),
        "{book}"
    );
    let jules = book.find("<b>jules</b> opened the issue").unwrap();
    let asks = book.find("<p>What issue 398 asks for.</p>").unwrap();
    let comment = book.find("<p>A comment from GitHub.</p>").unwrap();
    assert!(jules < asks && asks < comment, "{book}");
    let chat = &parts["chat"];
    assert!(
        chat.contains("data-partial") && chat.contains("<p>Kept in the workshop</p>"),
        "{chat}"
    );
    // What needs GitHub or the factory is unknown until the full view.
    let line = &parts["progress"];
    assert!(
        line.contains("tk-pending") && line.contains("data-partial") && !line.contains("tk-sn"),
        "{line}"
    );
    assert!(!chat.contains("data-open=\"withdraw\""), "{chat}");
}

/// `chat` with the question's answers and its note left out.
fn without_answers(chat: &str) -> String {
    let Some(at) = chat.find("<div class=\"tk-question\">") else {
        return chat.to_owned();
    };
    let end = chat[at..].find("<div class=\"tk-compose\">").unwrap() + at;
    format!("{}{}", &chat[..at], &chat[end..])
}

#[tokio::test]
async fn the_first_and_the_full_view_agree_on_state() {
    let s = server().await;
    let hold = hold_comment("jules", "not now", &[]);
    s.fake
        .put(issue(399, &["tehas:ready"], vec![comment("jules", &hold)]));
    let ask = "Which one, the first or the second?";
    s.fake.put(issue(
        423,
        &["tehas:ready", "tehas:question"],
        vec![comment("tehas-bot", ask)],
    ));
    let numbers = [398, 399, 400, 423, 424, 425];
    synced_as_github(&s, &numbers);
    let mut states = BTreeSet::new();
    for n in numbers {
        // A page read first: the first view paints from what a page last
        // read, not from the sync's copy (no board read until slice 18).
        s.view(&s.jules, MANAGED, n).await;
        let mut stream = s.stream(&s.jules, n).await;
        let first_parts = stream.view().await;
        let full_parts = stream.view().await;
        // The head, the chat and the logbook are the same but for the first
        // view's mark, so the full view sends them again unmarked: the
        // state, the lock, what waits, the question, the actions and the
        // chat agree. A question's answers need the factory's `tehas
        // question`, so only the full view offers them.
        for part in ["head", "chat", "logbook"] {
            assert!(first_parts[part].contains(" data-partial"), "#{n}: {part}");
            let unmarked = first_parts[part].replacen(" data-partial", "", 1);
            let (first, full) = (
                without_answers(&unmarked),
                without_answers(&full_parts[part]),
            );
            assert_eq!(first, full, "#{n}: {part}");
        }
        if n == 423 {
            assert!(!first_parts["chat"].contains("&quot;choice&quot;"), "#{n}");
            // Not asked is not a failed read.
            assert!(
                first_parts["chat"].contains("has not been asked yet"),
                "#{n}"
            );
            assert!(
                full_parts["chat"].contains("&quot;choice&quot;:&quot;end&quot;"),
                "#{n}"
            );
        }
        assert!(full_parts["progress"].contains("class=\"tk-sn "), "#{n}");
        let says = full_parts["head"]
            .split("class=\"tk-state\"")
            .nth(1)
            .unwrap();
        states.insert(says.split("</span>").next().unwrap().to_owned());
    }
    assert!(states.len() >= 4, "{states:?}");
}

#[tokio::test]
async fn a_ticket_the_sync_does_not_hold_waits_for_the_full_view() {
    let s = server().await;
    synced_as_github(&s, &[399]);
    let mut stream = s.stream(&s.jules, 398).await;
    let parts = stream.view().await;
    assert!(
        parts.values().all(|p| !p.contains("data-partial")),
        "{parts:?}"
    );
    let line = &parts["progress"];
    assert!(
        line.contains("class=\"tk-sn ") && !line.contains("data-partial"),
        "{line}"
    );
}

/// A change re-sends only the parts it changed: a message in the person's
/// chat sends the chat, and nothing of the head, the progress line or the
/// logbook, which it did not change.
#[tokio::test]
async fn a_message_re_sends_the_chat_alone() {
    let s = server().await;
    let mut stream = s.stream(&s.jules, 398).await;
    let parts = stream.view().await;
    assert_eq!(
        parts.keys().map(String::as_str).collect::<Vec<_>>(),
        ["chat", "head", "logbook", "progress"]
    );
    s.say(&s.jules, 398, "only the chat moves").await;
    loop {
        let (name, data) = stream.event().await;
        assert_eq!(name, "chat", "{data}");
        if data
            .as_str()
            .unwrap()
            .contains("<p>only the chat moves</p>")
        {
            break;
        }
    }
}

#[tokio::test]
async fn add_to_logbook_posts_one_comment_as_the_person() {
    let s = server().await;
    let v = s.say(&s.jules, 398, "Hold it until the spec merges.").await;
    let id = v["chat"][0]["id"].as_i64().unwrap();
    let (status, after) = s
        .act(&s.jules, MANAGED, 398, json!({"kind": "log", "row": id}))
        .await;
    assert_eq!(status, 200, "{after}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1);
    let (n, step, token) = &writes[0];
    assert_eq!((*n, token.as_str()), (398, "tok-jules"));
    assert_eq!(step.comment, "Hold it until the spec merges.");
    assert!(step.add.is_empty() && step.remove.is_empty());
    let row = &after["chat"][0];
    assert_eq!(row["id"], id);
    assert!(row["logged"].as_str().unwrap().contains("/n/comment-"));
    // The answer brings the page's parts too, which the page puts in place.
    let chat = after["parts"]["chat"].as_str().unwrap();
    // The World's link to the note is not GitHub's, so the page links no
    // way out to it; the words are there.
    assert!(chat.contains("In the logbook as jules"), "{chat}");
    for part in workshop::PARTS {
        assert!(after["parts"][part].is_string(), "{part}");
    }
    // The logbook has it, as jules's.
    let last = after["logbook"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["who"], "jules");
    assert_eq!(last["text"], "Hold it until the spec merges.");
    // Pressed again, nothing more is posted.
    let (again, _) = s
        .act(&s.jules, MANAGED, 398, json!({"kind": "log", "row": id}))
        .await;
    assert_eq!(again, 409);
    assert_eq!(s.fake.writes().len(), 1);
    // A press names a row of the person's chat; text alone posts nothing.
    let (status, _) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"kind": "log", "text": "made up"}),
        )
        .await;
    assert_eq!(status, 400);
    assert_eq!(s.fake.writes().len(), 1);
}

#[tokio::test]
async fn an_answer_goes_to_the_logbook_as_the_person_left_it_in_the_dialog() {
    let s = server().await;
    let id = s
        .store
        .chat_add(
            MANAGED,
            398,
            who("jules"),
            1,
            ChatKind::Assistant,
            "Four things are missing.",
        )
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    let row = v["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(
        (row["kind"].as_str(), row["may_log"].as_bool()),
        (Some("assistant"), Some(true))
    );
    let text = "Asked the assistant what is missing:\n\nFour things are missing.";
    let (status, after) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"kind": "log", "row": id, "text": text}),
        )
        .await;
    assert_eq!(status, 200, "{after}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (
            writes[0].0,
            writes[0].1.comment.as_str(),
            writes[0].2.as_str()
        ),
        (398, text, "tok-jules")
    );
    let row = after["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap()
        .clone();
    assert!(
        row["logged"].as_str().unwrap().contains("/n/comment-"),
        "{row}"
    );
    // Once posted it is not posted again, edited or not.
    let (again, _) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"kind": "log", "row": id, "text": "again"}),
        )
        .await;
    assert_eq!(again, 409);
    // Another person cannot post this person's answer.
    let other = s
        .store
        .chat_add(
            MANAGED,
            398,
            who("jules"),
            2,
            ChatKind::Assistant,
            "Another answer.",
        )
        .unwrap();
    let (theirs, _) = s
        .act(
            &s.mate,
            MANAGED,
            398,
            json!({"kind": "log", "row": other, "text": "x"}),
        )
        .await;
    assert_eq!(theirs, 404);
    // Blank, too long or not text: nothing posts.
    for (body, want) in [
        (json!({"kind": "log", "row": other, "text": "  \n "}), 409),
        (
            json!({"kind": "log", "row": other, "text": "x".repeat(web::LOG_MAX + 1)}),
            400,
        ),
        (json!({"kind": "log", "row": other, "text": 7}), 400),
    ] {
        let (status, _) = s.act(&s.jules, MANAGED, 398, body.clone()).await;
        assert_eq!(status, want, "{body}");
    }
    assert_eq!(s.fake.writes().len(), 1);
}

#[tokio::test]
async fn a_failed_turn_is_not_offered_for_the_logbook() {
    let s = server().await;
    let id = s
        .store
        .chat_add(
            MANAGED,
            398,
            who("jules"),
            1,
            ChatKind::Assistant,
            assistant::NO_ANSWER,
        )
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    let row = v["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(row["may_log"], false);
    let (status, _) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"kind": "log", "row": id, "text": "posted anyway"}),
        )
        .await;
    assert_eq!(status, 409);
    assert!(s.fake.writes().is_empty());
}

#[tokio::test]
async fn a_press_on_a_locked_ticket_is_refused() {
    let s = server().await;
    let v = s.view(&s.jules, MANAGED, 400).await;
    assert!(v["lock"].as_str().unwrap().contains("A cycle runs on it"));
    for a in v["actions"].as_array().unwrap() {
        assert_eq!(a["enabled"], false, "{a}");
    }
    let (status, why) = s
        .act(
            &s.jules,
            MANAGED,
            400,
            json!({"kind": "hold", "reason": "wait"}),
        )
        .await;
    assert_eq!(status, 409);
    assert!(
        why["title"].as_str().unwrap().contains("until it stops"),
        "{why}"
    );
    let row = s.say(&s.jules, 400, "Is it going well?").await["chat"][0]["id"].clone();
    let (status, _) = s
        .act(&s.jules, MANAGED, 400, json!({"kind": "log", "row": row}))
        .await;
    assert_eq!(status, 409);
    // A page drawn before the cycle started still offers Hold; the server
    // reads the ticket again when the press comes.
    let before = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(action(&before, "hold")["enabled"], true);
    s.fake.set_labels(398, &["tehas:ready", "tehas:running"]);
    let (status, _) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"kind": "hold", "reason": "wait"}),
        )
        .await;
    assert_eq!(status, 409);
    assert!(s.fake.writes().is_empty());
}

#[tokio::test]
async fn a_waiting_part_cannot_be_started() {
    let s = server().await;
    s.fake.set_labels(425, &[]);
    let v = s.view(&s.jules, MANAGED, 425).await;
    let line = v["waits"]["text"].as_str().unwrap();
    // It waits on what its marker names, not on #424 before it.
    assert_eq!(
        line,
        "Part 3 of epic #405. It waits on #423, and can be assigned to be worked on once it closes."
    );
    assert_eq!(v["waits"]["on"], json!([423]));
    for kind in ["start", "retry", "plan"] {
        assert_eq!(action(&v, kind)["enabled"], false, "{kind}");
    }
    assert_eq!(action(&v, "hold")["enabled"], true);
    assert_eq!(action(&v, "top")["enabled"], true);
    for kind in ["start", "plan", "refine", "retry"] {
        let (status, why) = s.act(&s.jules, MANAGED, 425, json!({"kind": kind})).await;
        assert_eq!(status, 409, "{kind}");
        assert!(why["title"].as_str().unwrap().contains("#423"), "{why}");
    }
    assert!(s.fake.writes().is_empty());
    // The logbook stays open.
    let row = s.say(&s.jules, 425, "Noted.").await["chat"][0]["id"].clone();
    let (status, _) = s
        .act(&s.jules, MANAGED, 425, json!({"kind": "log", "row": row}))
        .await;
    assert_eq!(status, 200);
    // The first part waits on nothing, and nor does the second: an epic's
    // order only ranks.
    let first = s.view(&s.jules, MANAGED, 423).await;
    assert!(first["waits"].is_null());
    let second = s.view(&s.jules, MANAGED, 424).await;
    assert!(second["waits"].is_null(), "{second}");
}

#[tokio::test]
async fn a_decision_by_anyone_shows_in_every_chat() {
    let s = server().await;
    let (status, v) = s
        .act(
            &s.mate,
            MANAGED,
            398,
            json!({"kind": "hold", "reason": "waits for the spec"}),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    let (_, step, token) = &s.fake.writes()[0];
    assert_eq!(token, "tok-mate");
    assert_eq!(step.remove, ["tehas:ready"]);
    assert_eq!(v["state"]["says"], "Held: waits for the spec");
    assert_eq!(v["chat"][0]["kind"], "press");
    let jules = s.view(&s.jules, MANAGED, 398).await;
    let line = &jules["chat"][0];
    assert_eq!(line["kind"], "line");
    assert_eq!(line["text"], "teammate held this: waits for the spec");
    assert!(line["logged"].is_string());
    // Held, the button is Release, which assigns work, so it is jules's.
    assert_eq!(action(&jules, "release")["enabled"], true);
    assert_eq!(action(&v, "release")["enabled"], false);
    assert_eq!(
        action(&v, "release")["why"],
        json!(ticket_chat::NOT_ALLOWED)
    );
}

/// The logbook marks as the question the one comment `tehas question` names
/// by its id, and no other: a comment that looks like a question is not one.
#[tokio::test]
async fn the_logbook_marks_the_comment_tehas_question_names() {
    let s = server().await;
    let at = |id: u64, body: &str| {
        let mut c = comment("tehas-app[bot]", body);
        c["url"] = json!(format!(
            "https://github.com/acme/acme-web/issues/398#issuecomment-{id}"
        ));
        c
    };
    s.fake.put(issue(
        398,
        &["tehas:question"],
        vec![
            at(4001, "An earlier question, answered?"),
            at(4002, "The plan has one open point."),
        ],
    ));
    let v = s.view(&s.jules, MANAGED, 398).await;
    let kinds: Vec<(&str, &str)> = v["logbook"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["id"].as_str().unwrap(), e["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [("opened", "opened"), ("4001", ""), ("4002", "question")]
    );
}

/// What a factory's `tehas question` might print for a kind industry does
/// not know (tehas may add one in 2.x): tehas's planning sample with a
/// made-up kind and a choice in a word of its own.
fn question_made_up() -> &'static str {
    QUESTION_PLAN
        .replace(r#""kind": "plan""#, r#""kind": "survey""#)
        .replace(r#""choice": "option:1""#, r#""choice": "rate:5""#)
        .leak()
}

/// A question of a kind industry does not know is drawn by its text, the
/// comment `tehas question` names marked as the question in the logbook,
/// with no press: no button, whichever block the labels show, the block's
/// note saying why, and a proposed answer greyed out with the same words.
#[tokio::test]
async fn a_question_of_an_unknown_kind_is_drawn_by_its_text_with_no_press() {
    let s = server().await;
    *s.fake.asks.lock().unwrap() = Some(question_made_up());
    let mut asked = comment("tehas-app[bot]", "How was this cycle?");
    asked["url"] = json!("https://github.com/acme/acme-web/issues/398#issuecomment-4002");
    s.fake
        .put(issue(398, &["tehas:question"], vec![asked.clone()]));
    s.fake
        .put(issue(399, &[queue::ticket::NEEDS_PERSON], vec![asked]));
    let proposed = json!({"kind": "answer", "choice": "end"});
    s.store
        .chat_turn(
            MANAGED,
            398,
            who("jules"),
            seconds(),
            ChatKind::Propose,
            &proposed.to_string(),
            false,
        )
        .unwrap();
    let none = json!({"answers": [], "why": ticket_chat::UNKNOWN_KIND});
    for (n, block) in [(398, "question"), (399, "stop")] {
        let v = s.view(&s.jules, MANAGED, n).await;
        assert_eq!(v[block], none, "#{n}");
        let question = v["logbook"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "question")
            .cloned()
            .unwrap_or_else(|| panic!("#{n}: the question's comment is marked"));
        assert_eq!(question["id"], "4002", "#{n}");
        assert_eq!(question["html"], "<p>How was this cycle?</p>", "#{n}");
        let chat = workshop::chat(&v);
        // The block holds no button, and its note says why.
        let drawn = format!(
            "<div class=\"tk-choices\"></div><div class=\"tk-note\">{}</div>",
            ticket_chat::UNKNOWN_KIND
        );
        assert!(chat.contains(&drawn), "#{n}: {chat}");
    }
    let v = s.view(&s.jules, MANAGED, 398).await;
    let row = v["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "propose")
        .cloned()
        .unwrap();
    assert_eq!(
        (&row["enabled"], &row["why"]),
        (&json!(false), &json!(ticket_chat::UNKNOWN_KIND))
    );
    // The press route asks the factory again and refuses before any
    // answer is sent, whatever page or proposal the press came from: a
    // word of either kind, and words.
    for press in [
        json!({"issue": 398, "choice": "end", "by": "jules"}),
        json!({"issue": 399, "choice": "retry", "by": "jules"}),
        json!({"issue": 398, "choice": "text", "text": "Five stars.", "by": "jules"}),
    ] {
        let n = press["issue"].as_u64().unwrap();
        let asked = s.fake.questions.lock().unwrap().len();
        let (status, v) = s.act(&s.jules, MANAGED, n, press.clone()).await;
        assert_eq!(status, 409, "{press}: {v}");
        assert_eq!(v["title"], ticket_chat::UNKNOWN_KIND, "{press}");
        assert!(s.fake.questions.lock().unwrap().len() > asked, "{press}");
    }
    assert!(s.fake.answers.lock().unwrap().is_empty());
    assert!(s.fake.writes().is_empty());
}

/// The page offers the choices the factory's `tehas question` gives, each
/// a button that sends the answer press of its word as the person; only an
/// account the factory takes work from may press them. The old press, a
/// box's label, is no press.
#[tokio::test]
async fn the_choices_are_tehas_question_s_and_press_their_words() {
    use factory_api::factory::{AnswerAsk, Choice};
    let s = server().await;
    let body = "The plan has one open point.\n\n1. Update this issue\n2. End this planning session\n\n<!-- tehas:question kind=plan issue=398 turn=1 -->";
    let question = comment("tehas-app[bot]", body);
    s.fake.put(issue(398, &["tehas:question"], vec![question]));
    let offered = json!([
        {"label": "Adopt all", "choice": "option:1"},
        {"label": "Update this issue", "choice": "update"},
        {"label": "End this planning session", "choice": "end"},
    ]);
    let theirs = s.view(&s.mate, MANAGED, 398).await;
    assert_eq!(theirs["question"]["answers"], offered);
    assert_eq!(
        theirs["question"]["why"],
        json!(ticket_chat::NOT_ALLOWED),
        "an account the factory takes no work from"
    );
    let mine = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(mine["question"], json!({"answers": offered, "why": null}));
    assert!(s.fake.questions.lock().unwrap().iter().all(|n| *n == 398));
    // The button's press is the new press of its word.
    let chat = workshop::chat(&mine);
    let press = json!({"issue": 398, "choice": "update", "by": "jules"}).to_string();
    let escaped = press.replace('"', "&quot;");
    assert!(chat.contains(&escaped), "{chat}");
    let (status, v) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            serde_json::from_str(&press).unwrap(),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        *s.fake.answers.lock().unwrap(),
        [AnswerAsk::new(398, Choice::Update, "jules").unwrap()]
    );
    // The old press, a box's label, is no press for anyone.
    for who in [&s.mate, &s.jules] {
        let (status, v) = s
            .act(
                who,
                MANAGED,
                398,
                json!({"kind": "answer", "choice": "Update this issue"}),
            )
            .await;
        assert_eq!(status, 400, "{v}");
    }
    assert!(s.fake.writes().is_empty());
    assert_eq!(s.fake.answers.lock().unwrap().len(), 1);
}

/// A proposed answer on a ticket where no question or stop waits says so,
/// and asks the factory nothing.
#[tokio::test]
async fn a_proposed_answer_with_no_question_says_none_waits() {
    let s = server().await;
    s.fake.put(issue(398, &["tehas:ready"], vec![]));
    s.store
        .chat_turn(
            MANAGED,
            398,
            who("jules"),
            seconds(),
            ChatKind::Propose,
            &json!({"kind": "answer", "choice": "end"}).to_string(),
            false,
        )
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    let row = v["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "propose")
        .cloned()
        .unwrap();
    assert_eq!(
        (&row["enabled"], &row["why"]),
        (&json!(false), &json!(ticket_chat::NO_QUESTION))
    );
    assert!(s.fake.questions.lock().unwrap().is_empty());
}

/// A stopped ticket offers the stop's choices as `stop.answers`, from the
/// same read, and a button presses the stop's word.
#[tokio::test]
async fn a_stop_offers_its_choices_from_tehas_question() {
    let s = server().await;
    *s.fake.asks.lock().unwrap() = Some(QUESTION_PARK);
    s.fake
        .put(issue(398, &[queue::ticket::NEEDS_PERSON], vec![]));
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(v["question"], Value::Null);
    assert_eq!(
        v["stop"],
        json!({"answers": [
            {"label": "Retry with the issue and all its comments", "choice": "retry"},
            {"label": "Retry with the issue text only", "choice": "retry-text"},
            {"label": "Leave it parked", "choice": "park"},
        ], "why": null})
    );
    let chat = workshop::chat(&v);
    let press = json!({"issue": 398, "choice": "park", "by": "jules"})
        .to_string()
        .replace('"', "&quot;");
    assert!(chat.contains(&press), "{chat}");
    // A planning question's choices are no stop's.
    *s.fake.asks.lock().unwrap() = Some(QUESTION_PLAN);
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(
        v["stop"],
        json!({"answers": [], "why": ticket_chat::ANSWERED})
    );
}

/// From the sync's read of the features to the press and the page: a pass
/// of a factory that lists `answer` and `question` lets the press through
/// to `tehas answer`, and one of a factory without them refuses it with
/// 409. The page's answers and a proposed answer are greyed out with the
/// route's own reason without them, and before any read, and offered with
/// them.
#[tokio::test]
async fn the_sync_s_features_decide_the_answer_press_and_the_page() {
    let s = server_read(
        None,
        "http://industry.example.org",
        false,
        None,
        "jules",
        true,
    )
    .await;
    let body = "The plan has one open point.\n\n1. Update this issue\n2. End this planning session\n\n<!-- tehas:question kind=plan issue=398 turn=1 -->";
    s.fake.put(issue(
        398,
        &["tehas:question"],
        vec![comment("tehas-app[bot]", body)],
    ));
    let proposed = json!({"kind": "answer", "choice": "update"});
    s.store
        .chat_turn(
            MANAGED,
            398,
            who("jules"),
            seconds(),
            ChatKind::Propose,
            &proposed.to_string(),
            false,
        )
        .unwrap();
    let press = json!({"issue": 398, "choice": "update", "by": "jules"});
    let says = |v: &Value| {
        let row = v["chat"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == "propose")
            .cloned()
            .unwrap();
        assert_eq!(row["press"], press, "a proposed answer is the new press");
        (
            v["question"]["why"].clone(),
            row["enabled"].clone(),
            row["why"].clone(),
        )
    };
    let v = s.view(&s.jules, MANAGED, 398).await;
    let why = json!(ticket_chat::ANSWERS_UNREAD);
    assert_eq!(says(&v), (why.clone(), json!(false), why), "{v}");
    assert!(s.fake.questions.lock().unwrap().is_empty(), "asked nothing");
    let (status, v) = s.act(&s.jules, MANAGED, 398, press.clone()).await;
    assert_eq!(
        (status, &v["title"]),
        (503, &json!(ticket_chat::ANSWERS_UNREAD))
    );

    // A factory that lacks a feature industry needs is not tehas 2.0: the
    // sync refuses it, and it takes no answer.
    for lacks in ["answer", "question"] {
        let features: Vec<&str> = factory_api::NEEDED
            .into_iter()
            .filter(|f| *f != lacks)
            .collect();
        let e = crate::watch::pass_on(&s.app, &s.store, features)
            .await
            .unwrap_err();
        assert!(e.contains(&format!("lacks {lacks:?}")), "{e}");
        // The features were read: the view and the press say which one it
        // lacks, never that they were not read.
        let v = s.view(&s.jules, MANAGED, 398).await;
        let why = json!(ticket_chat::lacks(lacks));
        assert_eq!(says(&v), (why.clone(), json!(false), why.clone()), "{v}");
        assert_eq!(v["question"]["answers"], json!([]));
        let (status, v) = s.act(&s.jules, MANAGED, 398, press.clone()).await;
        assert_eq!((status, &v["title"]), (503, &why));
    }
    assert!(s.fake.answers.lock().unwrap().is_empty());
    assert!(s.fake.questions.lock().unwrap().is_empty(), "asked nothing");

    crate::watch::pass_on(&s.app, &s.store, factory_api::NEEDED.to_vec())
        .await
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(says(&v), (Value::Null, json!(true), Value::Null), "{v}");
    let row = v["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "propose")
        .unwrap();
    assert_eq!(row["text"], "Answer: Update this issue");
    let (status, v) = s.act(&s.jules, MANAGED, 398, press).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(s.fake.answers.lock().unwrap().len(), 1);
    assert!(s.fake.writes().is_empty());
}

/// The ticket page's answer press of industry 2.0 goes to the factory's
/// `tehas answer` as the person, and only from an account the factory
/// takes work from.
#[tokio::test]
async fn the_answer_press_goes_to_tehas_answer_from_the_ticket_page() {
    use factory_api::factory::{AnswerAsk, Choice};
    let s = server().await;
    let (status, v) = s
        .act(
            &s.mate,
            MANAGED,
            398,
            json!({"issue": 398, "choice": "retry", "by": "teammate"}),
        )
        .await;
    assert_eq!(status, 409, "{v}");
    assert_eq!(v["title"], ticket_chat::NOT_ALLOWED);
    let (status, v) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"issue": 398, "choice": "retry", "by": "teammate"}),
        )
        .await;
    assert_eq!(status, 403, "{v}");
    assert!(s.fake.answers.lock().unwrap().is_empty());
    let (status, v) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"issue": 398, "choice": "retry", "by": "jules"}),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        *s.fake.answers.lock().unwrap(),
        [AnswerAsk::new(398, Choice::Retry, "jules").unwrap()]
    );
    assert!(s.fake.writes().is_empty());
    assert_eq!(v["pending"]["kind"], "answer");
    assert_eq!(v["pending"]["choice"], "retry");
    // A factory kept by labels has no answer press.
    let (status, v) = s
        .act(
            &s.jules,
            LABELS,
            398,
            json!({"issue": 398, "choice": "retry", "by": "jules"}),
        )
        .await;
    assert_eq!(status, 409, "{v}");
}

#[tokio::test]
async fn to_the_top_puts_it_first_in_priority() {
    let s = server().await;
    let (status, _) = s.act(&s.jules, MANAGED, 399, json!({"kind": "top"})).await;
    assert_eq!(status, 200);
    assert_eq!(s.store.order(MANAGED).unwrap().priority, [Pin::Issue(399)]);
    assert_eq!(s.fake.writes().len(), 1);
}

#[tokio::test]
async fn the_logbook_has_no_box_and_no_buttons() {
    let s = server().await;
    s.fake.put(issue(
        398,
        &["tehas:ready"],
        vec![comment("teammate", "Decided: the chat stays in industry.")],
    ));
    let v = s.view(&s.jules, MANAGED, 398).await;
    let book = v["logbook"].as_array().unwrap();
    assert_eq!(book.len(), 2);
    assert_eq!(book[0]["kind"], "opened");
    assert_eq!(book[1]["text"], "Decided: the chat stays in industry.");
    for e in book {
        let keys: BTreeSet<&str> = e.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["at", "html", "id", "kind", "more", "text", "url", "who"].into()
        );
    }
    // The server renders the logbook as a list with no form, box or button.
    let logbook = workshop::logbook(&v);
    assert_eq!(logbook.matches("<li>").count(), 2, "{logbook}");
    for control in ["<button", "<textarea", "<input", "<form", "<select"] {
        assert!(!logbook.contains(control), "the logbook has a {control}");
    }
}

/// The logbook and the assistant's answers are Markdown, rendered on the
/// server by the one renderer and sent as `html` beside the text; a person's
/// own message is text and has none.
#[tokio::test]
async fn markdown_comes_rendered_by_the_server() {
    let s = server().await;
    s.fake.put(issue(
        398,
        &["tehas:ready"],
        vec![comment(
            "teammate",
            "**Decided**: see #12.\n\n<img src=x onerror=boom><!-- tehas:marker -->",
        )],
    ));
    let said = s
        .store
        .chat_add(MANAGED, 398, who("jules"), 1, ChatKind::Say, "**mine**")
        .unwrap();
    let answer = s
        .store
        .chat_add(
            MANAGED,
            398,
            who("jules"),
            2,
            ChatKind::Assistant,
            "It waits on `#12`.",
        )
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    let book = v["logbook"].as_array().unwrap();
    assert_eq!(book[0]["html"], "<p>What issue 398 asks for.</p>");
    assert_eq!(
        book[1]["html"],
        "<p><strong>Decided</strong>: see <a href=\"12\">#12</a>.</p><p>&lt;img src=x onerror=boom&gt;</p>"
    );
    let row = |id: i64| {
        v["chat"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(row(answer)["html"], "<p>It waits on <code>#12</code>.</p>");
    assert_eq!(row(answer)["text"], "It waits on `#12`.");
    assert!(row(said).get("html").is_none(), "{}", row(said));
}

/// An answer of a turn plugin skills shaped has no live link: its links and
/// addresses are the text written. One the skills did not shape keeps them.
#[tokio::test]
async fn a_shaped_answers_links_are_text() {
    let s = server().await;
    let text = "See [the docs](https://docs.example.org/a) or https://x.example.org/b, #12.";
    let shaped = s
        .store
        .chat_answer(MANAGED, 398, who("jules"), 1, text, true)
        .unwrap();
    let plain = s
        .store
        .chat_answer(MANAGED, 398, who("jules"), 2, text, false)
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    let row = |id: i64| {
        v["chat"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(
        row(shaped)["html"],
        "<p>See [the docs](https://docs.example.org/a) or https://x.example.org/b, #12.</p>"
    );
    assert_eq!(row(shaped)["shaped"], true);
    let live = row(plain)["html"].as_str().unwrap().to_owned();
    assert!(
        live.contains("<a href=\"https://docs.example.org/a\""),
        "{live}"
    );
}

/// An answer plugin skills shaped is not posted to the logbook: the press is
/// refused, so nothing reaches GitHub, and the chat says why where the
/// button would be. One the skills did not shape keeps its button.
#[tokio::test]
async fn a_shaped_answer_never_goes_to_the_logbook() {
    let s = server().await;
    let shaped = s
        .store
        .chat_answer(MANAGED, 398, who("jules"), 1, "Shaped words.", true)
        .unwrap();
    let plain = s
        .store
        .chat_answer(MANAGED, 398, who("jules"), 2, "Plain words.", false)
        .unwrap();
    for press in [
        json!({"kind": "log", "row": shaped}),
        json!({"kind": "log", "row": shaped, "text": "my own words"}),
    ] {
        let (status, said) = s.act(&s.jules, MANAGED, 398, press).await;
        assert_eq!(status, 409, "{said}");
    }
    assert!(s.fake.writes().is_empty());
    let (status, after) = s
        .act(&s.jules, MANAGED, 398, json!({"kind": "log", "row": plain}))
        .await;
    assert_eq!(status, 200, "{after}");
    assert_eq!(s.fake.writes().len(), 1);
    let chat = after["parts"]["chat"].as_str().unwrap();
    let reason = format!(
        "<span class=\"tk-nolog\">{}</span>",
        workshop::SHAPED_NO_LOG
    );
    assert!(chat.contains(&reason), "{chat}");
    assert!(!chat.contains(&format!("data-log=\"{shaped}\"")), "{chat}");
}

#[test]
fn a_store_from_before_shaped_answers_gains_the_column() {
    let dir = testing::TestDir::new("workshop-chat-shaped");
    let path = dir.join("workshop.db");
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE ticket_chat (
                id INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
                issue INTEGER NOT NULL, login TEXT NOT NULL, at INTEGER NOT NULL,
                kind TEXT NOT NULL, text TEXT NOT NULL, logged TEXT);
             INSERT INTO ticket_chat (factory, issue, login, at, kind, text)
             VALUES ('acme', 398, 'jules', 1, 'assistant', 'Old.');",
        )
        .unwrap();
    }
    let store = workshop_sync::Store::open(&path).unwrap();
    store
        .chat_answer("acme", 398, who("jules"), 2, "New.", true)
        .unwrap();
    let rows = store.chat("acme", 398, who("jules")).unwrap();
    let got: Vec<(&str, bool)> = rows.iter().map(|r| (r.text.as_str(), r.shaped)).collect();
    assert_eq!(got, [("Old.", false), ("New.", true)]);
}

#[tokio::test]
async fn the_page_has_its_progress_line_from_the_factory() {
    let s = server().await;
    let running = s.view(&s.jules, MANAGED, 400).await;
    let p = &running["progress"];
    let marks: Vec<&str> = p["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["mark"].as_str().unwrap())
        .collect();
    assert_eq!(marks, ["done", "done", "done", "now", "todo", "todo"]);
    assert_eq!(
        p["stages"][2]["fact"]["text"], "1 turn",
        "only #400's lines"
    );
    assert_eq!(p["stages"][3]["fact"]["text"], "step 9 of 11");
    assert_eq!(
        p["detail"]["rows"][0][0]["text"],
        "Reviewing through lenses"
    );
    assert_eq!(p["detail"]["ticks"], json!({"at": 9, "total": 11}));
    assert!(!p.to_string().contains("lens-review"), "{p}");

    // #398 is first in line: the queue rule keeps a lane for the first
    // loose ticket, and nothing is ahead of it.
    let queued = s.view(&s.jules, MANAGED, 398).await;
    let p = &queued["progress"];
    assert_eq!(p["detail"]["at"], 1);
    assert_eq!(
        p["stages"][0]["mark"], "done",
        "it is in line, so the idea is done"
    );
    assert_eq!(
        p["detail"]["rows"],
        json!([[{"kind": "what", "text": "1st in line"}]])
    );

    // A factory whose gate does not answer still has its line, from the
    // state alone.
    s.fake
        .put(issue(400, &["tehas:ready", "tehas:running"], Vec::new()));
    let labels = s.view(&s.jules, LABELS, 400).await;
    let p = &labels["progress"];
    assert_eq!(p["stages"][3]["mark"], "now");
    assert_eq!(p["detail"]["rows"][0][0]["text"], "At work");
    assert_eq!(p["detail"]["ticks"], Value::Null);
}

/// The whole-read rule for the field the progress line rests on: when the
/// factory answers but its `planning` is not there, the page says the turns
/// were not read rather than counting none.
#[tokio::test]
async fn planning_turns_that_did_not_read_are_said_as_not_read() {
    let s = server().await;
    s.fake
        .put(issue(398, &["tehas:ready", "tehas:planning"], Vec::new()));
    s.fake.set_planning(json!(null));
    let p = &s.view(&s.jules, MANAGED, 398).await["progress"];
    let marks: Vec<&str> = p["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["mark"].as_str().unwrap())
        .collect();
    assert_eq!(marks, ["done", "done", "now", "todo", "todo", "todo"]);
    assert_eq!(p["stages"][2]["fact"]["text"], "not read");
    assert_eq!(p["detail"]["rows"][0][0]["text"], "Drafting the plan");
    assert_eq!(
        p["detail"]["rows"][0][1]["text"],
        "The factory's planning turns could not be read."
    );
}

#[tokio::test]
async fn the_page_names_no_label() {
    let s = server().await;
    let hold = hold_comment("jules", "waits for #423", &[]);
    s.fake.put(issue(398, &[], vec![comment("jules", &hold)]));
    s.fake.put(issue(
        399,
        &["tehas:question", "needs-human-attention", "tehas:blocked"],
        vec![comment(
            "tehas-app[bot]",
            "- retry: Retry\n- park: Leave it parked",
        )],
    ));
    s.store
        .set_ticket(
            MANAGED,
            398,
            &queue::ticket::Ticket::Queued,
            Some(1),
            &[HistoryRow {
                at: 1,
                before: "Not assigned".into(),
                after: "Assigned to be worked on".into(),
                source: Source::Person("jules".into()),
                what: queue::ticket::words("tehas:ready", true, Some("jules")),
            }],
            1,
        )
        .unwrap();
    for (f, n) in [
        (MANAGED, 398),
        (MANAGED, 399),
        (MANAGED, 400),
        (LABELS, 398),
    ] {
        let v = s.view(&s.jules, f, n).await.to_string();
        assert!(
            !v.contains("tehas:") && !v.contains("needs-human"),
            "{f} #{n}: {v}"
        );
    }
    let held = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(held["state"]["says"], "Held: waits for #423");
    assert_eq!(held["logbook"][1]["kind"], "hold");
    assert_eq!(
        held["logbook"][1]["text"],
        "jules held this: waits for #423"
    );
    let (status, page) = s
        .ask(
            "GET",
            &format!("/{MANAGED}/ticket/398"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 200);
    let js = include_str!("../../assets/ticket.js");
    for text in [page.as_str(), js] {
        assert!(!text.contains("tehas:") && !text.contains("needs-human"));
    }
}

#[tokio::test]
async fn an_issue_number_out_of_range_is_400_and_unknown_is_404() {
    let s = server().await;
    for bad in ["0", "01", "abc", "-1", "1000000000", "18446744073709551616"] {
        let (status, _) = s
            .ask(
                "GET",
                &format!("/api/{MANAGED}/ticket/{bad}"),
                Some(&s.jules),
                None,
            )
            .await;
        assert_eq!(status, 400, "{bad}");
        let (status, _) = s
            .ask(
                "GET",
                &format!("/{MANAGED}/ticket/{bad}"),
                Some(&s.jules),
                None,
            )
            .await;
        assert_eq!(status, 400, "page {bad}");
    }
    // The refusal names the bound in these words, byte for byte.
    let (status, body) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/1000000000"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 400);
    let why: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        why["title"], "the issue number is not a number from 1 to 999999999",
        "{body}"
    );
    let (status, _) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/777"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 404);
    let (status, _) = s
        .ask(
            "POST",
            &format!("/api/{MANAGED}/ticket/777/say"),
            Some(&s.jules),
            Some(json!({"text": "hello"})),
        )
        .await;
    assert_eq!(status, 404);
    let (status, _) = s
        .ask("GET", "/api/elsewhere/ticket/398", Some(&s.jules), None)
        .await;
    assert_eq!(status, 404);
    let (status, page) = s
        .ask(
            "GET",
            &format!("/{MANAGED}/ticket/398"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert!(page.contains("data-issue=\"398\""), "{page}");
    assert!(page.contains("<span class=\"who\">jules</span>"));
}

#[tokio::test]
async fn a_labels_factory_shows_the_page_without_actions() {
    let s = server().await;
    let hold = hold_comment("jules", "not now", &[]);
    s.fake.put(issue(398, &[], vec![comment("jules", &hold)]));
    let v = s.view(&s.jules, LABELS, 398).await;
    assert_eq!(v["managed"], false);
    assert_eq!(v["actions"], json!([]));
    // No holds under labels: the labels alone say where it stands.
    assert_eq!(v["state"]["says"], "Not assigned");
    let (status, why) = s.act(&s.jules, LABELS, 398, json!({"kind": "start"})).await;
    assert_eq!(status, 409);
    assert_eq!(why["title"], ticket_chat::LABELS_ONLY);
    assert!(s.fake.writes().is_empty());
    let running = s.view(&s.jules, LABELS, 400).await;
    assert!(running["lock"].is_string());
}

#[tokio::test]
async fn a_kept_issue_is_served_at_once_and_its_stream_gets_the_newer_read() {
    let s = server().await;
    let first = s.view(&s.jules, MANAGED, 398).await;
    let ready = first["state"]["says"].clone();
    let mut stream = s.stream(&s.jules, 398).await;
    let says = |head: &str| {
        let s = head
            .split("class=\"tk-state\" data-tone=\"")
            .nth(1)
            .unwrap();
        let (tone, rest) = s.split_once("\">").unwrap();
        (
            tone.to_owned(),
            rest.split("</span>").next().unwrap().to_owned(),
        )
    };
    // The first view, from the page's read just kept, then the full one.
    let mut head = stream.part("head").await;
    if head.contains("data-partial") {
        head = stream.part("head").await;
    }
    assert_eq!(says(&head).1, ready.as_str().unwrap());
    // GitHub moves on and answers slowly; the kept read is now old.
    const SLOW: Duration = Duration::from_secs(2);
    s.fake.set_labels(398, &["tehas:ready", "tehas:planning"]);
    s.fake.site.set_slow(SLOW);
    s.app.issues_fresh_for(0);
    let start = tokio::time::Instant::now();
    let kept = s.view(&s.jules, MANAGED, 398).await;
    let took = start.elapsed();
    assert!(took < SLOW / 2, "the kept issue took {took:?}");
    assert_eq!(kept["state"]["says"], ready, "{kept}");
    // The read behind the page lands, and the stream sends what it says.
    let (tone, newer) = says(&stream.part("head").await);
    assert_ne!(newer, ready.as_str().unwrap());
    assert_eq!(tone, "run");
}

#[tokio::test]
async fn a_ticket_without_a_sign_in_is_401() {
    let s = server().await;
    for path in [
        format!("/api/{MANAGED}/ticket/398"),
        format!("/api/{MANAGED}/ticket/398/events"),
    ] {
        let (status, _) = s.ask("GET", &path, None, None).await;
        assert_eq!(status, 401, "{path}");
    }
    let (status, _) = s
        .ask(
            "POST",
            &format!("/api/{MANAGED}/ticket/398/act"),
            None,
            Some(json!({"kind": "start"})),
        )
        .await;
    assert_eq!(status, 401);
    assert!(s.fake.writes().is_empty());
}

#[tokio::test]
async fn a_press_from_another_site_is_403_and_writes_nothing() {
    let s = server().await;
    let before = s.store.chat(MANAGED, 398, who("jules")).unwrap().len();
    let order = s.store.order(MANAGED).unwrap().priority;
    for origin in [
        None,
        Some("http://industry.example.org"),
        Some("http://other.example.org"),
        Some("null"),
    ] {
        for (what, body) in [
            ("act", json!({"kind": "start"})),
            ("act", json!({"kind": "top"})),
            ("say", json!({"text": "hello"})),
        ] {
            let resp = s
                .send_from(
                    "POST",
                    &format!("/api/{MANAGED}/ticket/398/{what}"),
                    Some(&s.jules),
                    Some(body),
                    origin,
                )
                .await;
            assert_eq!(resp.status(), 403, "{what} from {origin:?}");
        }
    }
    assert!(s.fake.writes().is_empty());
    assert_eq!(
        s.store.chat(MANAGED, 398, who("jules")).unwrap().len(),
        before
    );
    assert_eq!(s.store.order(MANAGED).unwrap().priority, order);
    // The same press from the chat site itself goes through.
    let (status, _) = s.act(&s.jules, MANAGED, 398, json!({"kind": "top"})).await;
    assert_eq!(status, 200);
    assert_eq!(s.fake.writes().len(), 1);
}

// The pure parts.

#[test]
fn an_issue_number_is_digits_from_1_to_999999999() {
    assert_eq!(ticket_chat::issue_number("398"), Some(398));
    assert_eq!(ticket_chat::issue_number("999999999"), Some(999_999_999));
    for bad in ["", "0", "007", "1e3", "+5", " 5", "1000000000"] {
        assert_eq!(ticket_chat::issue_number(bad), None, "{bad:?}");
    }
}

#[test]
fn a_part_waits_only_on_its_blockers_not_on_the_parts_before_it() {
    let mut v = view();
    v.epics.get_mut(&405).unwrap().parts[2].state = State::Waits(vec![398]);
    assert_eq!(ticket_chat::waits_of(&v, 425), [398]);
    assert_eq!(ticket_chat::waits_of(&v, 424), Vec::<u64>::new());
    assert_eq!(ticket_chat::waits_of(&v, 423), Vec::<u64>::new());
    assert_eq!(ticket_chat::epic_of(&v, 424), Some((405, 2)));
    assert_eq!(ticket_chat::epic_of(&v, 398), None);
    assert_eq!(
        ticket_chat::waits_line(&[9], None),
        "It waits on #9, and can be assigned to be worked on once it closes."
    );
    assert_eq!(
        ticket_chat::waits_line(&[1, 2, 3], Some((7, 4))),
        "Part 4 of epic #7. It waits on #1, #2 and #3, and can be assigned to be worked on once they close."
    );
}

/// Whose rows of a chat, each with the number the fixtures sign them in
/// with; `JuleS` is how rows from before the number name `jules`.
fn who(login: &str) -> Whose<'_> {
    let account = match login {
        "teammate" => "3",
        "reader" => "4",
        "JuleS" => "",
        _ => "1",
    };
    Whose { login, account }
}

fn row(id: i64, login: &str, at: i64, kind: ChatKind, text: &str) -> ChatRow {
    ChatRow {
        id,
        login: login.into(),
        at,
        kind,
        text: text.into(),
        logged: (kind == ChatKind::Press).then(|| "https://github.com/a/b/issues/1".into()),
        shaped: false,
    }
}

fn history(at: i64, what: &str) -> HistoryRow {
    HistoryRow {
        at,
        before: String::new(),
        after: String::new(),
        source: Source::Factory,
        what: what.into(),
    }
}

#[test]
fn the_thread_shows_a_press_once_and_others_as_lines() {
    let own = [
        row(1, "jules", 100, ChatKind::Say, "Should it wait?"),
        row(3, "jules", 300, ChatKind::Press, "jules held this: waits"),
    ];
    let presses = [
        row(
            2,
            "teammate",
            200,
            ChatKind::Press,
            "teammate asked for a blueprint",
        ),
        own[1].clone(),
    ];
    let rows = [
        history(50, "the factory started the blueprint"),
        history(250, "teammate asked for a blueprint"),
        history(320, "jules held this"),
        history(5000, "jules held this"),
    ];
    let t = ticket_chat::thread(&own, &presses, &rows);
    let shown: Vec<(&str, &str)> = t
        .iter()
        .map(|r| (r["kind"].as_str().unwrap(), r["text"].as_str().unwrap()))
        .collect();
    assert_eq!(
        shown,
        [
            ("line", "the factory started the blueprint"),
            ("say", "Should it wait?"),
            ("line", "teammate asked for a blueprint"),
            ("press", "jules held this: waits"),
            ("line", "jules held this"),
        ]
    );
}

#[test]
fn a_store_keeps_each_person_s_chat_apart() {
    let d = dir();
    let store = Store::open(&d.path().join("chat.db")).unwrap();
    let a = store
        .chat_add("f", 398, who("jules"), 1, ChatKind::Say, "mine")
        .unwrap();
    store
        .chat_add("f", 398, who("teammate"), 2, ChatKind::Say, "theirs")
        .unwrap();
    store
        .chat_add("f", 399, who("jules"), 3, ChatKind::Say, "elsewhere")
        .unwrap();
    store
        .chat_add("f", 398, who("teammate"), 4, ChatKind::Press, "pressed")
        .unwrap();
    let mine = store.chat("f", 398, who("jules")).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].text, "mine");
    assert!(
        store
            .chat_row("f", 398, who("teammate"), a)
            .unwrap()
            .is_none()
    );
    assert!(store.chat_row("f", 399, who("jules"), a).unwrap().is_none());
    let presses = store.presses("f", 398).unwrap();
    assert_eq!(presses.len(), 1);
    assert_eq!(presses[0].login, "teammate");
    store
        .chat_logged(a, "https://github.com/a/b/issues/398#c")
        .unwrap();
    assert_eq!(
        store
            .chat_row("f", 398, who("jules"), a)
            .unwrap()
            .unwrap()
            .logged
            .as_deref(),
        Some("https://github.com/a/b/issues/398#c")
    );
    // An older store opens again and keeps them.
    drop(store);
    let again = Store::open(&d.path().join("chat.db")).unwrap();
    assert_eq!(again.chat("f", 398, who("jules")).unwrap().len(), 1);
}

#[tokio::test]
async fn the_page_and_its_files_are_served_and_cannot_be_framed() {
    let s = server().await;
    for (path, kind) in [
        (TICKET_JS, "text/javascript; charset=utf-8"),
        (KIT_JS, "text/javascript; charset=utf-8"),
        (SWAP_JS, "text/javascript; charset=utf-8"),
        (STREAM_JS, "text/javascript; charset=utf-8"),
        (TICKET_CSS, "text/css; charset=utf-8"),
    ] {
        let resp = s.send("GET", path, None, None).await;
        assert_eq!(resp.status(), 200, "{path}");
        assert_eq!(resp.headers()["content-type"], kind);
    }
    let resp = s
        .send(
            "GET",
            &format!("/{MANAGED}/ticket/398"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    let csp = resp.headers()["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    // Without a sign-in the chat's site sends the browser to sign in.
    let resp = s
        .send("GET", &format!("/{MANAGED}/ticket/398"), None, None)
        .await;
    assert_eq!(resp.status(), 303);
}

// --- the assistant -----------------------------------------------------------

/// The model, as a script: the answers it gives in turn, and every request
/// it was sent, with the tools it was offered.
#[derive(Default)]
struct Script {
    answers: Mutex<VecDeque<Answer>>,
    seen: Mutex<Vec<(Vec<Message>, Vec<Tool>)>>,
    /// When set, each answer waits for a permit of it.
    gate: Option<tokio::sync::Semaphore>,
}

impl Script {
    fn new(answers: Vec<Answer>) -> Arc<Script> {
        Arc::new(Script {
            answers: Mutex::new(answers.into()),
            ..Script::default()
        })
    }

    /// The results of the tool calls it was sent back, in order.
    fn results(&self) -> Vec<Value> {
        let seen = self.seen.lock().unwrap();
        let Some((last, _)) = seen.last() else {
            return Vec::new();
        };
        last.iter()
            .filter_map(|m| match m {
                Message::ToolResult { content, .. } => Some(content.clone()),
                _ => None,
            })
            .map(|c| serde_json::from_str(&c).unwrap())
            .collect()
    }
}

impl Ask for Script {
    fn ask<'a>(&'a self, messages: &'a [Message], tools: &'a [Tool]) -> Fut<'a, Answer> {
        self.seen
            .lock()
            .unwrap()
            .push((messages.to_vec(), tools.to_vec()));
        let next = self.answers.lock().unwrap().pop_front();
        Box::pin(async move {
            if let Some(gate) = &self.gate {
                gate.acquire().await.unwrap().forget();
            }
            next.ok_or_else(|| "the script has no more answers".to_owned())
        })
    }
}

/// A model that fails its first `fails` questions, then says "ok".
struct Flaky {
    fails: usize,
    asked: Mutex<usize>,
}

impl Ask for Flaky {
    fn ask<'a>(&'a self, _: &'a [Message], _: &'a [Tool]) -> Fut<'a, Answer> {
        let mut asked = self.asked.lock().unwrap();
        *asked += 1;
        let fail = *asked <= self.fails;
        Box::pin(async move {
            if fail {
                Err("the models are busy".to_owned())
            } else {
                Ok(says("ok"))
            }
        })
    }
}

fn patient(fails: usize) -> assistant::Patient<Flaky> {
    assistant::Patient {
        ask: Flaky {
            fails,
            asked: Mutex::new(0),
        },
        tries: 10,
        wait: Duration::from_millis(1),
    }
}

#[tokio::test]
async fn a_failed_question_is_asked_again_until_it_is_answered() {
    let p = patient(9);
    let answer = p.ask(&[], &[]).await.unwrap();
    assert_eq!(answer.text.as_deref(), Some("ok"));
    assert_eq!(*p.ask.asked.lock().unwrap(), 10);
}

#[tokio::test]
async fn the_chat_gives_up_after_ten_tries() {
    let p = patient(usize::MAX);
    assert!(p.ask(&[], &[]).await.is_err());
    assert_eq!(*p.ask.asked.lock().unwrap(), 10);
}

#[test]
fn the_chat_tries_ten_times_five_seconds_apart() {
    assert_eq!(assistant::TRIES, 10);
    assert_eq!(assistant::TRY_WAIT, Duration::from_secs(5));
}

fn calls(calls: &[(&str, Value)]) -> Answer {
    Answer {
        text: None,
        calls: calls
            .iter()
            .enumerate()
            .map(|(i, (name, args))| Call {
                id: format!("call-{i}"),
                name: (*name).to_owned(),
                args: args.clone(),
            })
            .collect(),
        tokens: 10,
        cut: false,
    }
}

fn says(text: &str) -> Answer {
    Answer {
        text: Some(text.to_owned()),
        calls: Vec::new(),
        tokens: 10,
        cut: false,
    }
}

/// The factory's status, with one cycle on #400.
struct Status(Value);

impl Runs for Status {
    fn status(&self) -> Fut<'_, factory_api::mcp::StatusAnswer> {
        let v = self.0.clone();
        Box::pin(async move { serde_json::from_value(v).map_err(|e| e.to_string()) })
    }
}

fn status() -> Arc<dyn Runs> {
    Arc::new(Status(json!({
        "status": "pass",
        "cycles": [{"issue": 400, "running": true, "status": "running", "step": "develop",
                    "startedAt": stamp(), "time": stamp()}],
    })))
}

/// The rows of `login`'s chat about `n` once the assistant has written
/// `count` of them and let the chat go: waited for, never a fixed time.
async fn answered(s: &Server, n: u64, login: &str, count: usize) -> Vec<ChatRow> {
    let session = if login == "jules" { &s.jules } else { &s.mate };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let rows = s.store.chat(MANAGED, n, who(login)).unwrap();
        let theirs = rows
            .iter()
            .filter(|r| matches!(r.kind, ChatKind::Assistant | ChatKind::Propose))
            .count();
        if theirs >= count && s.view(session, MANAGED, n).await["assistant"]["thinking"] == false {
            return rows;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the assistant wrote {theirs} rows, not {count}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn names(tools: &[Tool]) -> Vec<String> {
    tools.iter().map(|t| t.name.clone()).collect()
}

/// Which turn of the chat a message is, in words, for the asserts.
fn role(m: &Message) -> &'static str {
    match m {
        Message::System(_) => "system",
        Message::User(_) | Message::UserContent(_) => "user",
        Message::Assistant { .. } => "assistant",
        Message::ToolResult { .. } => "tool",
    }
}

/// The speaker's own words of a message, for the asserts.
fn words(m: &Message) -> &str {
    match m {
        Message::System(text) | Message::User(text) => text,
        Message::Assistant { text, .. } => text.as_deref().unwrap_or_default(),
        Message::UserContent(_) | Message::ToolResult { .. } => "",
    }
}

#[tokio::test]
async fn the_assistant_has_no_tool_that_writes() {
    assert_eq!(
        names(&assistant::schemas()),
        [
            assistant::READ_TICKET,
            assistant::READ_ENTRY,
            assistant::RUN_PROGRESS,
            assistant::PROPOSE,
            assistant::PROPOSE_CHANGE
        ]
    );
    let model = Script::new(vec![
        calls(&[
            (assistant::READ_TICKET, json!({"number": 398})),
            (assistant::READ_TICKET, json!({"number": 399})),
            (assistant::RUN_PROGRESS, json!({})),
        ]),
        calls(&[(assistant::PROPOSE, json!({"kind": "plan"}))]),
        says("It is assigned. A plan could come first."),
    ]);
    let s = server_with(Some((model.clone(), status()))).await;
    s.say(&s.jules, 398, "What should happen next?").await;
    let rows = answered(&s, 398, "jules", 2).await;
    // Every tool ran, and none of them wrote: not to GitHub, not to the
    // queue, not to anyone's chat but this one's answer and proposal.
    assert!(s.fake.writes().is_empty(), "{:?}", s.fake.writes());
    for result in model.results() {
        assert!(result.get("error").is_none(), "{result}");
    }
    let kinds: Vec<ChatKind> = rows.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [ChatKind::Say, ChatKind::Assistant, ChatKind::Propose]
    );
    assert!(s.store.presses(MANAGED, 398).unwrap().is_empty());
    assert!(
        s.store
            .chat(MANAGED, 398, who("teammate"))
            .unwrap()
            .is_empty()
    );
    assert!(s.store.chat(MANAGED, 399, who("jules")).unwrap().is_empty());
    // The model was offered the five tools until the last round, which is
    // its answer.
    let seen = model.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    for (_, tools) in &seen {
        assert_eq!(names(tools), names(&assistant::schemas()));
    }
    // The page shows the answer and the proposal, and only to its person.
    let view = s.view(&s.jules, MANAGED, 398).await;
    let chat = view["chat"].as_array().unwrap();
    assert_eq!(chat[1]["kind"], "assistant");
    assert_eq!(chat[1]["text"], "It is assigned. A plan could come first.");
    assert_eq!(chat[2]["kind"], "propose");
    assert_eq!(chat[2]["press"], json!({"kind": "plan"}));
    assert_eq!(view["assistant"]["thinking"], false);
    let theirs = s.view(&s.mate, MANAGED, 398).await;
    assert!(
        !theirs.to_string().contains("A plan could come first"),
        "{theirs}"
    );
}

/// The assistant is told the issue bound 999999999 and held to it: a number
/// past it is refused in these words, byte for byte, and the last number
/// in it is looked for.
#[tokio::test]
async fn the_assistant_refuses_an_issue_number_past_the_bound_in_the_same_words() {
    let model = Script::new(vec![
        calls(&[
            (assistant::READ_TICKET, json!({"number": 0})),
            (assistant::READ_TICKET, json!({"number": 1_000_000_000_u64})),
            (
                assistant::READ_ENTRY,
                json!({"number": 1_000_000_000_u64, "entry": "77"}),
            ),
        ]),
        calls(&[(assistant::READ_TICKET, json!({"number": 999_999_999_u64}))]),
        says("Those are not tickets here."),
    ]);
    let s = server_with(Some((model.clone(), status()))).await;
    s.fake.put(issue(398, &[], Vec::new()));
    s.say(&s.jules, 398, "Read a few.").await;
    answered(&s, 398, "jules", 1).await;
    let results = model.results();
    for r in &results[..3] {
        assert_eq!(
            r["error"], "number must be a whole number from 1 to 999999999",
            "{r}"
        );
    }
    assert_eq!(
        results[3]["error"], "there is no such ticket in this project",
        "{}",
        results[3]
    );
    let told = format!("{:?}", assistant::schemas());
    assert_eq!(
        told.matches("\"maximum\": Number(999999999)").count(),
        2,
        "{told}"
    );
    assert!(!told.contains("Number(1000000000)"), "{told}");
}

fn long_comment(who: &str, id: u64, body: &str) -> Value {
    let mut c = comment(who, body);
    c["url"] = json!(format!(
        "https://github.com/acme/acme-web/issues/398#issuecomment-{id}"
    ));
    c
}

#[tokio::test]
async fn a_clipped_logbook_entry_says_so_and_reads_whole() {
    let long = "abcd".repeat(1250);
    let model = Script::new(vec![
        calls(&[
            (assistant::READ_TICKET, json!({"number": 398})),
            (assistant::READ_ENTRY, json!({"number": 398, "entry": "77"})),
            (assistant::READ_ENTRY, json!({"number": 398, "entry": "78"})),
        ]),
        says("The comment names four defects."),
    ]);
    let s = server_with(Some((model.clone(), status()))).await;
    s.fake.put(issue(
        398,
        &[],
        vec![
            long_comment("teammate", 77, &long),
            long_comment("jules", 79, "Short and whole."),
        ],
    ));
    s.say(&s.jules, 398, "What does the long comment say?")
        .await;
    answered(&s, 398, "jules", 1).await;

    // The page shows the cut entry and how much it left out.
    let view = s.view(&s.jules, MANAGED, 398).await;
    let book = view["logbook"].as_array().unwrap();
    assert_eq!(book[1]["id"], "77");
    assert_eq!(book[1]["more"], 3000);
    assert_eq!(book[2]["more"], 0);
    let html = workshop::logbook(&view);
    assert_eq!(html.matches("class=\"tk-more\"").count(), 1, "{html}");
    assert!(
        html.contains(
            "<a href=\"https://github.com/acme/acme-web/issues/398#issuecomment-77\" target=\"_blank\" rel=\"noopener noreferrer\">3000 more characters on GitHub ↗</a>"
        ),
        "{html}"
    );

    // The model is told the entry is clipped, by how much, and how to read
    // the rest, in the ticket it is given first.
    let seen = model.seen.lock().unwrap().clone();
    let Message::System(first) = &seen[0].0[0] else {
        panic!("the first message is not the system one: {:?}", seen[0].0);
    };
    assert!(
        first.contains(
            "[clipped: 2000 of 5000 characters shown; read_entry with entry \\\"77\\\" gives it whole]"
        ),
        "{first}"
    );

    let results = model.results();
    let entries = results[0]["logbook"].as_array().unwrap();
    assert_eq!(entries[1]["clipped"], json!({"shown": 2000, "of": 5000}));
    assert!(entries[2].get("clipped").is_none(), "{}", entries[2]);
    assert_eq!(entries[2]["text"], "Short and whole.");
    assert_eq!(results[1]["entry"], "77");
    assert_eq!(results[1]["text"], long.as_str());
    assert!(results[1].get("clipped").is_none(), "{}", results[1]);
    assert!(
        results[2]["error"].as_str().unwrap().contains("no entry"),
        "{}",
        results[2]
    );
    assert!(s.fake.writes().is_empty());
}

#[test]
fn a_very_long_entry_is_cut_and_says_where_the_rest_is() {
    let long = "x".repeat(25_000);
    let world = tehas_ports::fake::World::new();
    let site = ports_fake::Counted::new(&world);
    site.name(&ports_fake::put(
        &world,
        &issue(398, &[], vec![long_comment("teammate", 5, &long)]),
    ));
    let issue = ports_fake::item(&site, 398);
    let c = &issue.ticket_comments().items[0];
    let id = c.id.as_str().to_owned();
    let e = assistant::entry_whole(&issue, &id).unwrap();
    assert_eq!(e["clipped"], json!({"shown": 20_000, "of": 25_000}));
    let text = e["text"].as_str().unwrap();
    assert!(
        text.ends_with(&format!(
            "[clipped: 20000 of 25000 characters shown; the rest is at {}]",
            c.link.as_str()
        )),
        "{}",
        &text[text.len() - 200..]
    );
    let opened = assistant::entry_whole(&issue, "opened").unwrap();
    assert_eq!(opened["text"], "What issue 398 asks for.");
    assert!(assistant::entry_whole(&issue, "no-such-entry").is_none());
}

#[tokio::test]
async fn the_assistant_reads_another_ticket_but_acts_only_on_this_one() {
    let model = Script::new(vec![
        calls(&[
            (assistant::READ_TICKET, json!({"number": 399})),
            (assistant::PROPOSE, json!({"kind": "start", "number": 399})),
        ]),
        calls(&[(assistant::PROPOSE, json!({"kind": "start"}))]),
        says("#399 is a reference. This one can be started."),
    ]);
    let s = server_with(Some((model.clone(), status()))).await;
    s.fake.put(issue(398, &[], Vec::new()));
    s.say(&s.jules, 398, "Is #399 like this one?").await;
    answered(&s, 398, "jules", 2).await;
    let results = model.results();
    assert_eq!(results[0]["number"], 399);
    assert_eq!(results[0]["title"], "Issue 399");
    assert!(
        results[0]["note"]
            .as_str()
            .unwrap()
            .contains("another ticket"),
        "{}",
        results[0]
    );
    assert!(
        results[1]["error"]
            .as_str()
            .unwrap()
            .contains("this ticket only"),
        "{}",
        results[1]
    );
    assert_eq!(results[2]["on"], 398);
    // The one proposal is on this ticket's page, as a press it may take.
    let view = s.view(&s.jules, MANAGED, 398).await;
    let proposed: Vec<&Value> = view["chat"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["kind"] == "propose")
        .collect();
    assert_eq!(proposed.len(), 1, "{view}");
    assert_eq!(proposed[0]["press"], json!({"kind": "start"}));
    assert_eq!(proposed[0]["enabled"], true, "{view}");
    assert!(s.store.chat(MANAGED, 399, who("jules")).unwrap().is_empty());
    assert!(s.fake.writes().is_empty());
    // Pressing it is the page's own press, on this ticket, as the person.
    let (status, _) = s
        .act(&s.jules, MANAGED, 398, proposed[0]["press"].clone())
        .await;
    assert_eq!(status, 200);
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, 398);
    assert_eq!(writes[0].2, "tok-jules");
}

/// A hold's reason posts with one press, so a turn plugin skills shaped
/// proposes none: the model is told why and the page has no button. The same
/// proposal in a turn the skills did not shape stands.
#[tokio::test]
async fn a_shaped_turn_proposes_no_hold() {
    let hold = || {
        calls(&[(
            assistant::PROPOSE,
            json!({"kind": "hold", "reason": "wait"}),
        )])
    };
    for shaped in [true, false] {
        let model = Script::new(vec![hold(), says("Noted.")]);
        let s = server_with(Some((model.clone(), status()))).await;
        if shaped {
            *s.fake.skills.lock().unwrap() = Some(
                serde_json::from_str(include_str!(
                    "../../../factory-api/tests/fixtures/plugin-skills.json"
                ))
                .unwrap(),
            );
        }
        s.fake.put(issue(398, &[], Vec::new()));
        s.say(&s.jules, 398, "Should we wait?").await;
        // The answer, and the proposal when there is one.
        answered(&s, 398, "jules", if shaped { 1 } else { 2 }).await;
        let result = &model.results()[0];
        let view = s.view(&s.jules, MANAGED, 398).await;
        let holds = view["chat"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == "propose")
            .count();
        if shaped {
            assert_eq!(result["error"], assistant::SHAPED_HOLD, "{result}");
            assert_eq!(holds, 0, "{view}");
        } else {
            assert!(result.get("error").is_none(), "{result}");
            assert_eq!(holds, 1, "{view}");
        }
        assert!(s.fake.writes().is_empty());
    }
}

/// Shaping is sticky in a chat: a turn whose skills could not be read still
/// has the shaped turn before it in the model's history, so it proposes no
/// hold, its answer has no live link and no logbook press, and its change
/// keeps "Shaped with". A chat never shaped keeps all of those.
#[tokio::test]
async fn a_turn_after_a_shaped_one_is_shaped_without_its_skills() {
    let change = || {
        (
            assistant::PROPOSE_CHANGE,
            json!({"title": "A title", "body": "A text."}),
        )
    };
    for earlier in [true, false] {
        // The first turn, shaped when `earlier`. The skills read is kept a
        // minute, so the next turn, whose read fails, runs on a server of
        // its own with the same chat.
        let first = Script::new(vec![calls(&[change()]), says("Shaped words.")]);
        let s1 = server_with(Some((first, status()))).await;
        if earlier {
            *s1.fake.skills.lock().unwrap() = Some(
                serde_json::from_str(include_str!(
                    "../../../factory-api/tests/fixtures/plugin-skills.json"
                ))
                .unwrap(),
            );
        }
        s1.fake.put(issue(398, &[], Vec::new()));
        s1.say(&s1.jules, 398, "Write it up.").await;
        let rows = answered(&s1, 398, "jules", 2).await;
        *s1.fake.skills.lock().unwrap() = None;
        let model = Script::new(vec![
            calls(&[
                (
                    assistant::PROPOSE,
                    json!({"kind": "hold", "reason": "wait"}),
                ),
                change(),
            ]),
            says("See [the docs](https://docs.example.org/a)."),
        ]);
        let s = server_with(Some((model.clone(), status()))).await;
        for r in &rows {
            s.store
                .chat_turn(MANAGED, 398, who("jules"), r.at, r.kind, &r.text, r.shaped)
                .unwrap();
        }
        s.fake.put(issue(398, &[], Vec::new()));
        s.say(&s.jules, 398, "Should we wait?").await;
        let rows = answered(&s, 398, "jules", if earlier { 4 } else { 5 }).await;
        let result = &model.results()[0];
        let answer = rows
            .iter()
            .rfind(|r| r.kind == ChatKind::Assistant)
            .unwrap();
        assert_eq!(answer.shaped, earlier, "{rows:?}");
        let view = s.view(&s.jules, MANAGED, 398).await;
        let chat = view["chat"].as_array().unwrap();
        let holds = chat.iter().filter(|r| r["kind"] == "propose").count();
        let edit = chat.iter().rfind(|r| r["kind"] == "edit").unwrap();
        let html = chat.iter().find(|r| r["id"] == answer.id).unwrap()["html"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, said) = s
            .act(
                &s.jules,
                MANAGED,
                398,
                json!({"kind": "log", "row": answer.id}),
            )
            .await;
        if earlier {
            assert_eq!(result["error"], assistant::SHAPED_HOLD, "{result}");
            assert_eq!(holds, 0, "{view}");
            assert_eq!(edit["shaped_with"], json!(["Spec interview"]), "{edit}");
            assert!(!html.contains("<a href"), "{html}");
            assert_eq!(status, 409, "{said}");
            assert!(s.fake.writes().is_empty());
        } else {
            assert!(result.get("error").is_none(), "{result}");
            assert_eq!(holds, 1, "{view}");
            assert_eq!(edit["shaped_with"], json!([]), "{edit}");
            assert!(html.contains("<a href"), "{html}");
            assert_eq!(status, 200, "{said}");
        }
    }
}

/// Of a chat whose rows say nothing of plugins, a turn is shaped only by its
/// own skills; one with rows shaped, or a change kept with labels, is shaped,
/// and its change carries those labels, or "a plugin" when none is known.
#[test]
fn shaping_is_sticky_in_a_chat() {
    let row = |kind, text: &str, shaped| ChatRow {
        id: 1,
        login: "jules".into(),
        at: 1,
        kind,
        text: text.into(),
        logged: None,
        shaped,
    };
    let none = factory_api::Shaping::default();
    let plain = [
        row(ChatKind::Say, "hi", false),
        row(ChatKind::Assistant, "hello", false),
    ];
    assert_eq!(assistant::shaped(&none, &plain), (false, Vec::new()));
    let labelled = r#"{"edit":{"title":"T","body":"B"},"shaped_with":["Specs"]}"#;
    assert_eq!(
        assistant::shaped(&none, &[row(ChatKind::Propose, labelled, false)]),
        (true, vec!["Specs".to_owned()])
    );
    assert_eq!(
        assistant::shaped(&none, &[row(ChatKind::Assistant, "shaped", true)]),
        (true, vec![assistant::SOME_PLUGIN.to_owned()])
    );
}

#[tokio::test]
async fn a_proposal_is_greyed_out_as_its_quick_action_is() {
    let model = Script::new(vec![
        calls(&[(assistant::PROPOSE, json!({"kind": "start"}))]),
        says("A cycle runs on it already."),
    ]);
    let s = server_with(Some((model, status()))).await;
    // #400 is worked on: the person can still talk, nothing can be pressed.
    s.say(&s.jules, 400, "How is it going?").await;
    answered(&s, 400, "jules", 2).await;
    let view = s.view(&s.jules, MANAGED, 400).await;
    let proposed = view["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "propose")
        .unwrap();
    assert_eq!(proposed["enabled"], false, "{view}");
    assert_eq!(proposed["why"], action(&view, "start")["why"]);
    let (status, _) = s
        .act(&s.jules, MANAGED, 400, json!({"kind": "start"}))
        .await;
    assert_eq!(status, 409);
    assert!(s.fake.writes().is_empty());
}

#[tokio::test]
async fn the_chat_shows_the_assistant_answering_and_a_message_meanwhile_is_answered_next() {
    let model = Arc::new(Script {
        answers: Mutex::new(vec![says("First answer."), says("Second answer.")].into()),
        gate: Some(tokio::sync::Semaphore::new(0)),
        ..Script::default()
    });
    let s = server_with(Some((model.clone(), status()))).await;
    let first = s.say(&s.jules, 398, "One").await;
    assert_eq!(first["assistant"], json!({"on": true, "thinking": true}));
    // Sent while the model is on the first: the same run answers it next.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while model.seen.lock().unwrap().is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the model was not asked"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let second = s.say(&s.jules, 398, "Two").await;
    assert_eq!(second["assistant"]["thinking"], true);
    assert!(s.view(&s.mate, MANAGED, 398).await["assistant"]["thinking"] == false);
    model.gate.as_ref().unwrap().add_permits(2);
    let rows = answered(&s, 398, "jules", 2).await;
    let texts: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, ["One", "Two", "First answer.", "Second answer."]);
    // The second turn was told both messages.
    let seen = model.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].0.iter().any(|m| words(m) == "Two"));
}

#[tokio::test]
async fn a_model_that_does_not_answer_leaves_a_note_and_writes_nothing() {
    let s = server_with(Some((Script::new(Vec::new()), status()))).await;
    s.say(&s.jules, 398, "Hello?").await;
    let rows = answered(&s, 398, "jules", 1).await;
    assert_eq!(rows.last().unwrap().text, assistant::NO_ANSWER);
    assert!(s.fake.writes().is_empty());
}

#[tokio::test]
async fn without_the_assistant_a_chat_answers_nothing() {
    let s = server().await;
    let view = s.say(&s.jules, 398, "Anyone?").await;
    assert_eq!(view["assistant"], json!({"on": false, "thinking": false}));
    assert_eq!(s.store.chat(MANAGED, 398, who("jules")).unwrap().len(), 1);
}

#[test]
fn progress_says_what_runs_and_when_it_cannot_tell() {
    let now = 1_800_000_000;
    let at = |s: i64| {
        chrono::DateTime::from_timestamp(s, 0)
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    };
    let status = json!({"cycles": [
        {"issue": 7, "running": true, "status": "running", "step": "review",
         "startedAt": at(now - 3600), "time": at(now - 60)},
        {"issue": 8, "running": true, "startedAt": at(now - 7200), "time": at(now - 3000)},
        {"issue": 9, "running": true},
    ]});
    let status: factory_api::mcp::StatusAnswer = serde_json::from_value(status).unwrap();
    let p = assistant::progress(7, Ok(&status), Some((1200, 300)), now);
    assert_eq!(p["step"], "review");
    assert_eq!(p["minutes_running"], 60);
    assert_eq!(p["minutes_since_last_report"], 1);
    assert!(p["looks_stuck"].as_str().unwrap().starts_with("no"), "{p}");
    assert_eq!(p["tokens"], json!({"input": 1200, "output": 300}));
    let quiet = assistant::progress(8, Ok(&status), None, now);
    assert!(
        quiet["looks_stuck"]
            .as_str()
            .unwrap()
            .starts_with("it may be"),
        "{quiet}"
    );
    assert!(quiet["tokens"].as_str().unwrap().starts_with("not known"));
    let bare = assistant::progress(9, Ok(&status), None, now);
    assert_eq!(bare["minutes_running"], "not known");
    assert!(
        bare["looks_stuck"]
            .as_str()
            .unwrap()
            .starts_with("cannot tell")
    );
    let none = assistant::progress(10, Ok(&status), None, now);
    assert_eq!(none["cycle"], false);
    let unread = assistant::progress(7, Err("down"), None, now);
    assert_eq!(unread["known"], false);
    assert!(unread.get("step").is_none());
}

#[test]
fn a_proposal_takes_no_number_and_never_logs() {
    use queue::ticket::Action;
    assert_eq!(
        assistant::proposal_of(&json!({"kind": "hold", "reason": "waits for the spec"})),
        Ok(Action::Hold {
            reason: "waits for the spec".into()
        })
    );
    for bad in [
        json!({"kind": "start", "number": 399}),
        json!({"kind": "start", "repo": "acme/other"}),
        json!({"kind": "log", "text": "posted by the model"}),
        json!({"kind": "hold"}),
        json!({"kind": "answer", "choice": ""}),
        json!({"kind": "merge"}),
        json!("start"),
    ] {
        assert!(assistant::proposal_of(&bad).is_err(), "{bad}");
    }
}

#[test]
fn a_proposed_change_is_a_whole_title_and_text_of_this_ticket() {
    assert_eq!(
        assistant::edit_of(&json!({"title": " Clearer title ", "body": "All of it"})),
        Ok(assistant::Edit {
            title: "Clearer title".into(),
            body: "All of it".into()
        })
    );
    for bad in [
        json!({"title": "T"}),
        json!({"body": "B"}),
        json!({"title": "", "body": "B"}),
        json!({"title": "two\nlines", "body": "B"}),
        json!({"title": "x".repeat(257), "body": "B"}),
        json!({"title": "T", "body": "x".repeat(60_001)}),
        json!({"title": "T", "body": "B", "number": 399}),
        json!("T"),
    ] {
        assert!(assistant::edit_of(&bad).is_err(), "{bad}");
    }
    // Kept in the chat, it reads as no press.
    let kept = serde_json::to_string(&assistant::KeptEdit {
        edit: assistant::Edit {
            title: "T".into(),
            body: "B".into(),
        },
        shaped_with: Vec::new(),
    })
    .unwrap();
    assert!(serde_json::from_str::<queue::ticket::Action>(&kept).is_err());
}

#[test]
fn the_plugin_skills_come_after_the_rules_and_before_the_ticket() {
    let view = json!({"issue": 398, "title": "T", "you": "jules", "chat": [], "logbook": []});
    let skills: factory_api::PluginSkills = serde_json::from_str(include_str!(
        "../../../factory-api/tests/fixtures/plugin-skills.json"
    ))
    .unwrap();
    let section = skills.shaping(assistant::SKILL_BYTES).section;
    let m = assistant::messages(&view, &section);
    let Message::System(system) = &m[0] else {
        panic!("the first message is not the system one: {m:?}");
    };
    let skill = system
        .find("## From the plugin Spec interview (specs at 0123456789ab)")
        .unwrap();
    let ticket = system.find("The ticket, as the page shows it").unwrap();
    assert!(system.starts_with(assistant::SYSTEM), "{system}");
    assert!(
        assistant::SYSTEM.len() <= skill && skill < ticket,
        "{system}"
    );
    assert!(system.contains("Ask one question at a time"), "{system}");
    // With none, the message is as it was.
    let none = assistant::messages(&view, "");
    let Message::System(words) = &none[0] else {
        panic!("the first message is not the system one: {none:?}");
    };
    assert!(
        words.starts_with(&format!("{}\n\nThe ticket,", assistant::SYSTEM)),
        "{words}"
    );
}

#[test]
fn the_model_is_told_the_page_as_its_person_sees_it() {
    let view = json!({
        "issue": 398, "title": "The ticket page", "you": "jules",
        "state": {"says": "Being worked on"}, "lock": "A cycle runs on it.",
        "waits": null, "question": null, "actions": [],
        "chat": [
            {"kind": "line", "text": "teammate held this: waits"},
            {"kind": "say", "text": "How is it going?"},
            {"kind": "assistant", "text": "It is in review."},
            {"kind": "propose", "text": "Ask for a blueprint"},
            {"kind": "say", "text": "And now?"},
        ],
        "logbook": [{"who": "jules", "at": 1, "kind": "opened", "text": "What it asks for."}],
    });
    let m = assistant::messages(&view, "");
    // One system message, and only first: a chat template may refuse any
    // other (Qwen answers 400, "System message must be at the beginning.").
    let Message::System(context) = &m[0] else {
        panic!("the first message is not the system one: {m:?}");
    };
    assert!(
        m[1..].iter().all(|x| !matches!(x, Message::System(_))),
        "{m:?}"
    );
    assert!(context.starts_with(assistant::SYSTEM), "{context}");
    for part in [
        "Being worked on",
        "A cycle runs on it.",
        "teammate held this: waits",
        "What it asks for.",
    ] {
        assert!(context.contains(part), "{part} not in {context}");
    }
    let roles: Vec<&str> = m[1..].iter().map(role).collect();
    assert_eq!(roles, ["user", "assistant", "assistant", "user"]);
    assert_eq!(words(m.last().unwrap()), "And now?");
}

#[test]
fn a_failed_turn_is_not_sent_back_as_the_assistants_words() {
    let view = json!({
        "issue": 683, "title": "An epic", "you": "jules",
        "state": {"says": "Open"}, "lock": null,
        "waits": null, "question": null, "actions": [],
        "chat": [
            {"kind": "say", "text": "What is this?"},
            {"kind": "assistant", "text": assistant::NO_ANSWER},
            {"kind": "say", "text": "What is this?"},
            {"kind": "assistant", "text": assistant::NO_ANSWER},
            {"kind": "say", "text": "Hello?"},
        ],
        "logbook": [],
    });
    let m = assistant::messages(&view, "");
    assert!(m.iter().all(|x| words(x) != assistant::NO_ANSWER), "{m:?}");
    let roles: Vec<&str> = m[1..].iter().map(role).collect();
    assert_eq!(roles, ["user", "user", "user"]);
}

// --- on the factory's own site (spec 2026-11-08-host-bridge.md) --------------

impl Server {
    /// A request to `host` with `headers`: the status, the headers and the
    /// body.
    async fn on(
        &self,
        host: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (u16, hyper::HeaderMap, String) {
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
            req = req.header(*k, *v);
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let resp = tx
            .send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8_lossy(&body).into_owned())
    }
}

fn cookies(h: &hyper::HeaderMap) -> Vec<String> {
    h.get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn the_page_names_its_home_on_each_site() {
    let s = server().await;
    // The chat site's page names its own home.
    let (status, page) = s
        .ask(
            "GET",
            &format!("/{MANAGED}/ticket/398"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 200);
    for want in [
        "data-api=\"/api/acme-web/ticket/398\"",
        &format!("src=\"{TICKET_JS}\""),
        "href=\"/vendor/tehas/host/fun/kit/stream.js\"",
        &format!("href=\"{THEME_BEESKNEES26_CSS}\""),
        "action=\"/auth/signout\"",
    ] {
        assert!(page.contains(want), "{want}: {page}");
    }
    assert!(!routes(&page).contains("/host/"), "{page}");

    // The host site's page has its files and sign-out at the root, and its
    // API without the factory in the path.
    let page = pages::ticket_at(pages::TicketHome::Host, MANAGED, 398, Some("jules"), None);
    for want in [
        "data-api=\"/api/ticket/398\"",
        &format!("src=\"{TICKET_JS}\""),
        "href=\"/vendor/tehas/host/fun/kit/stream.js\"",
        "action=\"/auth/signout\"",
    ] {
        assert!(page.contains(want), "{want}: {page}");
    }
    assert!(!routes(&page).contains("/host"), "{page}");

    // One script for both: it takes its API from the page. Links to other
    // tickets are relative, so they need no base.
    let js = include_str!("../../assets/industry-ticket.render.js");
    assert!(js.contains("root.dataset.api") && !js.contains("dataset.tickets"));
}

#[tokio::test]
async fn the_page_reads_its_ticket_from_one_stream_alone() {
    // No `GET` of the view and no EventSource: the first parts of one
    // stream draw the page, followed with the kit's stream over `fetch`,
    // and its presses are the kit's.
    // The page's behaviour is in its render module; how it asks is in its
    // wire module.
    let js = concat!(
        include_str!("../../assets/industry-ticket.render.js"),
        include_str!("../../assets/industry-ticket.wire.js"),
        include_str!("../../assets/ticket.js"),
    );
    assert!(!js.contains(".EventSource"), "a second way to follow");
    assert!(!js.contains("\"GET\""), "a GET of the view");
    assert!(!js.contains("getReader("), "a stream reader of its own");
    assert!(!js.contains("fetch("), "a request of its own");
    assert_eq!(js.matches("base + \"/events\"").count(), 1);
    assert!(js.contains("stream(base + \"/events\", { ...events(), on: onEvent })"));
    // It imports the kit's stream and press and the shared helpers, and its
    // page preloads them; the page keeps no copy.
    assert!(
        js.contains("import { stream } from \"../../../vendor/tehas/host/fun/kit/stream.js\";")
    );
    assert!(js.contains(
        "import { PressError, press } from \"../../../vendor/tehas/host/fun/kit/press.js\";"
    ));
    assert!(js.contains("import { Kit } from \"./kit.js\";"));
    let page = pages::ticket(MANAGED, 398, None, None);
    for preload in [
        "/kit.js",
        "/vendor/tehas/host/fun/kit/stream.js",
        "/vendor/tehas/host/fun/kit/press.js",
        "/vendor/tehas/host/fun/kit/request.js",
    ] {
        let at = page
            .find(&format!("<link rel=\"modulepreload\" href=\"{preload}\">"))
            .unwrap_or_else(|| panic!("{preload}: {page}"));
        assert!(
            at < page.find(&format!("src=\"{TICKET_JS}\"")).unwrap(),
            "{page}"
        );
    }
    assert!(js.contains("Kit.ago(") && !js.contains("function el("));
    // Its page preloads its render module and Solid with it.
    for preload in [
        "/industry-ticket.render.js",
        "/vendor/tehas/host/fun/kit/vendor/solid.js",
    ] {
        assert!(
            page.contains(&format!("<link rel=\"modulepreload\" href=\"{preload}\">")),
            "{preload}: {page}"
        );
    }
}

#[tokio::test]
async fn a_factory_without_ticket_pages_has_no_site() {
    let s = server().await;
    let cookie = format!("{COOKIE}={}", s.jules);
    for host in ["acme-other.example.org", "example.org"] {
        let (status, _, body) = s
            .on(
                host,
                "GET",
                "/host/ticket/398",
                &[("cookie", &cookie)],
                None,
            )
            .await;
        assert_eq!(status, 404, "{host}: {body}");
    }
}

// --- on the factory's host site (spec 2026-11-08-host-bridge.md, "The host site")

/// The managed factory's host site over https, with its site and a preview
/// under it.
const HOST: &str = "acme-web-host.example.org";
const HOST_ORIGIN: &str = "https://acme-web-host.example.org";
const HTTPS_SITE: &str = "acme-web.example.org";
const HTTPS_SITE_ORIGIN: &str = "https://acme-web.example.org";
const PREVIEW_ORIGIN: &str = "https://uat-7.acme-web.example.org";

async fn host_server() -> Server {
    server_on(None, "https://industry.example.org", true).await
}

/// `cookies` as one `Cookie` header, each `name=value` in the header's form.
fn jar(cookies: &[String]) -> String {
    cookies
        .iter()
        .map(|c| c.split(';').next().unwrap().to_owned())
        .collect::<Vec<_>>()
        .join("; ")
}

/// A session on the host site through the hand-off, as a browser signed in
/// on the landing site as `landing` gets it: the `Set-Cookie` it was given.
async fn host_session(s: &Server, landing: &str) -> String {
    let (status, h, _) = s.on(HOST, "GET", "/ticket/398", &[], None).await;
    assert_eq!(status, 303);
    let pass = h["location"].to_str().unwrap().to_owned();
    let path = pass
        .strip_prefix("https://industry.example.org")
        .unwrap_or_else(|| panic!("{pass}"));
    assert!(path.starts_with("/auth/pass?state="), "{path}");
    let nonce = cookies(&h);
    assert_eq!(nonce.len(), 1, "{nonce:?}");
    assert!(
        nonce[0].starts_with(&format!("{HOST_NONCE}="))
            && nonce[0].contains("Path=/;")
            && nonce[0].contains("Secure")
            && !nonce[0].contains("Domain"),
        "{nonce:?}"
    );
    let landing = format!("{HOST_COOKIE}={landing}");
    let (status, h, body) = s
        .on(
            "industry.example.org",
            "GET",
            path,
            &[("cookie", &landing)],
            None,
        )
        .await;
    assert_eq!(status, 303, "{body}");
    let take = h["location"].to_str().unwrap().to_owned();
    let take = take
        .strip_prefix(HOST_ORIGIN)
        .unwrap_or_else(|| panic!("{take}"));
    assert!(take.starts_with("/auth/take?code="), "{take}");
    let (status, h, _) = s
        .on(HOST, "GET", take, &[("cookie", &jar(&nonce))], None)
        .await;
    assert_eq!(status, 303);
    assert_eq!(
        h["location"].to_str().unwrap(),
        format!("{HOST_ORIGIN}/ticket/398")
    );
    let set = cookies(&h);
    assert!(
        set.iter()
            .any(|c| c.starts_with(&format!("{HOST_NONCE}=;"))),
        "{set:?}"
    );
    set.into_iter()
        .find(|c| c.starts_with(&format!("{HOST_COOKIE}=")))
        .unwrap_or_else(|| panic!("no session cookie"))
}

#[tokio::test]
async fn a_host_site_holds_its_session_in_a_host_prefixed_cookie_at_its_root() {
    let s = host_server().await;
    let session = host_session(&s, &s.jules).await;
    // What a browser takes only from this origin: Secure, Path=/, no Domain.
    for want in ["Path=/;", "HttpOnly", "SameSite=Lax", "Secure"] {
        assert!(session.contains(want), "{want}: {session}");
    }
    assert!(!session.contains("Domain"), "{session}");
    let mine = jar(&[session]);
    let (status, _, page) = s
        .on(HOST, "GET", "/ticket/398", &[("cookie", &mine)], None)
        .await;
    assert_eq!(status, 200, "{page}");
    for want in [
        "data-api=\"/api/ticket/398\"",
        &format!("src=\"{TICKET_JS}\""),
        &format!("href=\"{THEME_BEESKNEES26_CSS}\""),
        "action=\"/auth/signout\"",
        "<span class=\"who\">jules</span>",
    ] {
        assert!(page.contains(want), "{want}: {page}");
    }
    assert!(!routes(&page).contains("/host/"), "{page}");
    let (status, _, body) = s
        .on(HOST, "GET", "/api/ticket/398", &[("cookie", &mine)], None)
        .await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v, s.view(&s.jules, MANAGED, 398).await);
    // The page's files need no session, the theme names its fonts at the
    // root, and nothing else of the workshop's is here.
    for path in [
        TICKET_JS,
        "/kit.js",
        "/swap.js",
        "/vendor/tehas/host/fun/kit/stream.js",
        "/vendor/tehas/host/fun/kit/press.js",
        "/industry-ticket.render.js",
        "/vendor/tehas/host/fun/kit/vendor/solid.js",
        THEME_BEESKNEES26_CSS,
        THEME_INDUSTRY_CSS,
        "/fonts/IBMPlexSans-400.woff2",
    ] {
        let (status, _, _) = s.on(HOST, "GET", path, &[], None).await;
        assert_eq!(status, 200, "{path}");
    }
    for path in [
        "/",
        LANDING_JS,
        KIT_JS,
        "/api/factories",
        "/host/bridge.json",
        "/host/ticket/398",
        "/acme-web/ticket/398",
        "/auth/pass?state=x",
    ] {
        let (status, _, body) = s.on(HOST, "GET", path, &[("cookie", &mine)], None).await;
        assert_eq!(status, 404, "{path}: {body}");
    }
    // The terminal chat's approve page went with it, even for a signed-in
    // person on the site itself.
    for method in ["GET", "POST"] {
        let (status, h, body) = s
            .on(
                HOST,
                method,
                "/cli/approve",
                &[("cookie", &mine), ("origin", HOST_ORIGIN)],
                None,
            )
            .await;
        assert_eq!(status, 404, "{method}: {body}");
        assert!(cookies(&h).is_empty(), "{method}: {h:?}");
    }

    // Sign out from anywhere else is refused; from the site itself it ends
    // the session and goes to the factory's own front page.
    for origin in [
        HTTPS_SITE_ORIGIN,
        PREVIEW_ORIGIN,
        "https://chat.example.org",
    ] {
        let (status, _, _) = s
            .on(
                HOST,
                "POST",
                "/auth/signout",
                &[("cookie", &mine), ("origin", origin)],
                None,
            )
            .await;
        assert_eq!(status, 403, "{origin}");
    }
    let (status, h, _) = s
        .on(
            HOST,
            "POST",
            "/auth/signout",
            &[("cookie", &mine), ("origin", HOST_ORIGIN)],
            None,
        )
        .await;
    assert_eq!(status, 303);
    assert_eq!(
        h["location"].to_str().unwrap(),
        format!("{HTTPS_SITE_ORIGIN}/")
    );
    assert!(
        cookies(&h)
            .iter()
            .any(|c| c.starts_with(&format!("{HOST_COOKIE}=;")) && c.contains("Max-Age=0")),
        "{h:?}"
    );
    let (status, _, _) = s
        .on(HOST, "GET", "/api/ticket/398", &[("cookie", &mine)], None)
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_cookie_another_name_could_set_is_not_a_host_site_s_session() {
    // A preview under the factory's name, or a factory under a suffix of
    // more than one label, can set a cookie without the prefix for the whole
    // suffix. Even one that holds a live session id is nothing here.
    let s = host_server().await;
    let tossed = format!("{COOKIE}={}", s.jules);
    let (status, _, _) = s
        .on(HOST, "GET", "/api/ticket/398", &[("cookie", &tossed)], None)
        .await;
    assert_eq!(status, 401);
    let (status, h, _) = s
        .on(HOST, "GET", "/ticket/398", &[("cookie", &tossed)], None)
        .await;
    assert_eq!(status, 303, "a hand-off, not the page");
    assert!(
        h["location"]
            .to_str()
            .unwrap()
            .contains("/auth/pass?state=")
    );
    let (status, _, _) = s
        .on(
            HOST,
            "POST",
            "/api/ticket/399/act",
            &[("cookie", &tossed), ("origin", HOST_ORIGIN)],
            Some(json!({"kind": "top"})),
        )
        .await;
    assert_eq!(status, 401);
    assert!(s.fake.writes().is_empty());
}

#[tokio::test]
async fn a_host_site_takes_a_press_and_lends_a_read_to_no_other_origin() {
    let s = host_server().await;
    let mine = jar(&[host_session(&s, &s.jules).await]);
    let top = json!({"kind": "top"});
    for origin in [
        Some(HTTPS_SITE_ORIGIN),
        Some(PREVIEW_ORIGIN),
        Some("https://chat.example.org"),
        Some("http://acme-web-host.example.org"),
        None,
    ] {
        let mut headers = vec![("cookie", mine.as_str())];
        if let Some(o) = origin {
            headers.push(("origin", o));
        }
        let (status, _, body) = s
            .on(
                HOST,
                "POST",
                "/api/ticket/399/act",
                &headers,
                Some(top.clone()),
            )
            .await;
        assert_eq!(status, 403, "{origin:?}: {body}");
    }
    assert!(s.fake.writes().is_empty());
    // A script elsewhere reads nothing: no answer names another origin as
    // one that may read it, and no page may be framed.
    for (path, origin) in [
        ("/api/ticket/398", HTTPS_SITE_ORIGIN),
        ("/ticket/398", PREVIEW_ORIGIN),
    ] {
        let (status, h, _) = s
            .on(
                HOST,
                "GET",
                path,
                &[("cookie", &mine), ("origin", origin)],
                None,
            )
            .await;
        assert_eq!(status, 200, "{path}");
        assert!(
            h.keys().all(|k| !k.as_str().starts_with("access-control-")),
            "{path}: {h:?}"
        );
    }
    let (_, h, _) = s
        .on(HOST, "GET", "/ticket/398", &[("cookie", &mine)], None)
        .await;
    let csp = h["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    let (status, body) = {
        let (status, _, body) = s
            .on(
                HOST,
                "POST",
                "/api/ticket/399/act",
                &[("cookie", &mine), ("origin", HOST_ORIGIN)],
                Some(top),
            )
            .await;
        (status, body)
    };
    assert_eq!(status, 200, "{body}");
    assert_eq!(s.store.order(MANAGED).unwrap().priority, [Pin::Issue(399)]);
}

#[tokio::test]
async fn with_host_sites_a_factory_site_holds_no_session_and_links_on() {
    let s = host_server().await;
    // The landing session, as if another site were handed it.
    let cookie = format!("{HOST_COOKIE}={}", s.jules);
    let (status, h, body) = s
        .on(
            HTTPS_SITE,
            "GET",
            "/host/ticket/398",
            &[("cookie", &cookie)],
            None,
        )
        .await;
    assert_eq!(status, 303, "{body}");
    assert_eq!(
        h["location"].to_str().unwrap(),
        "https://industry.example.org/f/acme-web/t/398"
    );
    assert!(cookies(&h).is_empty() && !body.contains("acme"), "{body}");
    // The bridge still answers, without a session and without tokens, and
    // names the link the dashboard follows here.
    let (status, _, body) = s
        .on(
            HTTPS_SITE,
            "GET",
            "/host/bridge.json",
            &[("cookie", &cookie)],
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ticketLink"], web::TICKET_LINK);
    assert!(v.get("tokens").is_none(), "{body}");
    for (method, path) in [
        ("GET", "/host/ticket/abc"),
        ("GET", "/host/ticket/"),
        ("GET", "/host/api/ticket/398"),
        ("GET", "/host/api/ticket/398/events"),
        ("GET", "/host/ticket.js"),
        ("GET", "/host/theme.css"),
        ("GET", "/host/auth/take?code=x"),
        ("POST", "/host/auth/signout"),
        ("POST", "/host/api/ticket/399/act"),
        ("POST", "/host/ticket/398"),
    ] {
        let (status, h, body) = s
            .on(
                HTTPS_SITE,
                method,
                path,
                &[("cookie", &cookie), ("origin", HTTPS_SITE_ORIGIN)],
                Some(json!({"kind": "top"})),
            )
            .await;
        assert_eq!(status, 404, "{method} {path}: {body}");
        assert!(cookies(&h).is_empty(), "{path}");
    }
    assert!(s.fake.writes().is_empty());
    // No route on a factory site sets a cookie, and what #816 retired and
    // the terminal chat's routes are not found, with a session cookie or
    // without.
    let s = server_on(None, "https://industry.example.org", true).await;
    let cookie = format!("{COOKIE}={}", s.jules);
    for (method, path, want) in [
        ("GET", "/host/bridge.json", 200),
        ("GET", "/host/ticket/1", 303),
        ("POST", "/host/cli/sign-in", 404),
        ("GET", "/host/cli/ticket/1", 404),
        ("GET", "/host/cli/approve", 404),
        ("POST", "/host/cli/approve", 404),
        ("GET", "/host/auth/take?code=x", 404),
        ("POST", "/host/auth/signout", 404),
        ("GET", "/host/api/ticket/1", 404),
        ("GET", "/auth/pass?state=x", 404),
    ] {
        for jar in [None, Some(cookie.as_str())] {
            let mut headers = vec![("origin", HTTPS_SITE_ORIGIN)];
            if let Some(c) = jar {
                headers.push(("cookie", c));
            }
            let (status, h, body) = s.on(HTTPS_SITE, method, path, &headers, None).await;
            assert_eq!(status, want, "{method} {path} {jar:?}: {body}");
            assert!(cookies(&h).is_empty(), "{method} {path} {jar:?}");
        }
    }
    // The chat site is as it was.
    let (status, _) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/398"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn over_http_a_host_site_s_cookie_has_no_prefix() {
    // A browser refuses the prefix over http; the settings allow http only
    // under a suffix of one label, where no other name sets this cookie.
    let s = server_on(None, "http://industry.tehas", true).await;
    let (status, h, _) = s
        .on("acme-web-host.tehas", "GET", "/ticket/398", &[], None)
        .await;
    assert_eq!(status, 303);
    let nonce = cookies(&h);
    assert!(
        nonce[0].starts_with("industry_signin=")
            && nonce[0].contains("Path=/;")
            && !nonce[0].contains("Secure"),
        "{nonce:?}"
    );
    let path = h["location"]
        .to_str()
        .unwrap()
        .strip_prefix("http://industry.tehas")
        .unwrap()
        .to_owned();
    let landing = format!("{COOKIE}={}", s.jules);
    let (_, h, _) = s
        .on(
            "industry.tehas",
            "GET",
            &path,
            &[("cookie", &landing)],
            None,
        )
        .await;
    let take = h["location"].to_str().unwrap().to_owned();
    let take = take.strip_prefix("http://acme-web-host.tehas").unwrap();
    let (status, h, _) = s
        .on(
            "acme-web-host.tehas",
            "GET",
            take,
            &[("cookie", &jar(&nonce))],
            None,
        )
        .await;
    assert_eq!(status, 303);
    let set = cookies(&h);
    let session = set
        .iter()
        .find(|c| c.starts_with("industry_session="))
        .unwrap_or_else(|| panic!("{set:?}"));
    assert!(
        session.contains("Path=/;") && !session.contains("Secure"),
        "{session}"
    );
    let (status, _, _) = s
        .on(
            "acme-web-host.tehas",
            "GET",
            "/api/ticket/398",
            &[("cookie", &jar(std::slice::from_ref(session)))],
            None,
        )
        .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_host_site_is_only_for_a_factory_with_ticket_pages_here() {
    let s = host_server().await;
    let (status, _, _) = s
        .on(
            "acme-other-host.example.org",
            "GET",
            "/ticket.js",
            &[],
            None,
        )
        .await;
    assert_eq!(status, 404);
}

// --- files attached to a message (#970) ---------------------------------------

fn file(name: &str, bytes: &[u8]) -> Value {
    use base64::Engine as _;
    json!({"name": name, "data": base64::engine::general_purpose::STANDARD.encode(bytes)})
}

/// An image reader that answers with fixed words, or not at all.
struct Sees(Result<&'static str, &'static str>);

impl workshop::See for Sees {
    fn see<'a>(&'a self, _: &'a str, _: &'a [u8]) -> Fut<'a, String> {
        let r = self.0.map(str::to_owned).map_err(str::to_owned);
        Box::pin(async move { r })
    }
}

async fn say_files(s: &Server, text: &str, files: Vec<Value>) -> (u16, Value) {
    let (status, body) = s
        .ask(
            "POST",
            &format!("/api/{MANAGED}/ticket/398/say"),
            Some(&s.jules),
            Some(json!({"text": text, "files": files})),
        )
        .await;
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn files_are_read_into_the_chat_and_the_assistant_reads_them_with_the_message() {
    let model = Script::new(vec![says("The CSV has one row.")]);
    let s = server_with(Some((model.clone(), status()))).await;
    s.app.keep_images(workshop::Images {
        vision: Some(Box::new(Sees(Err("the vision model did not answer")))),
        ocr: Box::new(Sees(Ok("Sign in failed"))),
    });
    let png = b"\x89PNG\r\n\x1a\nrest";
    let (status, body) = say_files(
        &s,
        "What do these say?",
        vec![
            file("../data.csv", b"item,cost\nrunner,42\n"),
            file("shot.png", png),
        ],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let rows = answered(&s, 398, "jules", 1).await;
    let kinds: Vec<ChatKind> = rows.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            ChatKind::File,
            ChatKind::File,
            ChatKind::Say,
            ChatKind::Assistant
        ]
    );
    let csv: Value = serde_json::from_str(&rows[0].text).unwrap();
    assert_eq!(csv["name"], "data.csv");
    assert_eq!(csv["text"], "item,cost\nrunner,42");
    let shot: Value = serde_json::from_str(&rows[1].text).unwrap();
    assert_eq!(
        (shot["how"].as_str(), shot["text"].as_str()),
        (Some("ocr"), Some("Sign in failed"))
    );
    // One user turn: both files, then the message.
    let seen = model.seen.lock().unwrap().clone();
    let mut user = seen[0].0.iter().filter_map(|m| match m {
        Message::User(words) => Some(words.as_str()),
        _ => None,
    });
    let content = user.next().expect("one user turn");
    assert!(user.next().is_none(), "the files join the person's turn");
    assert!(
        content.starts_with("(The person attached \"data.csv\", text file. Its text:)\nitem,cost"),
        "{content}"
    );
    assert!(
        content
            .contains("\"shot.png\", image file, its text read by OCR. Its text:)\nSign in failed"),
        "{content}"
    );
    assert!(content.ends_with("\n\nWhat do these say?"), "{content}");
    // The page shows chips, not the text.
    let chat = workshop::chat(&s.view(&s.jules, MANAGED, 398).await);
    assert!(
        chat.contains("<b>data.csv</b>") && !chat.contains("runner,42"),
        "{chat}"
    );
}

#[tokio::test]
async fn a_file_that_cannot_be_read_keeps_nothing_of_the_message() {
    let s = server_with(Some((Script::new(vec![says("ok")]), status()))).await;
    for (files, says) in [
        (
            vec![file("a.txt", b"fine"), file("setup.exe", b"MZ")],
            "setup.exe: this kind of file is not taken",
        ),
        (
            vec![file("bad.pdf", b"%PDF-1.4 nothing")],
            "bad.pdf: could not be read as a PDF",
        ),
        (
            vec![file("fake.png", b"GIF89a")],
            "fake.png: is not the image its name says",
        ),
        (
            vec![file("shot.png", b"\x89PNG\r\n\x1a\n")],
            "shot.png: images cannot be read here",
        ),
        (
            (0..6).map(|i| file(&format!("{i}.txt"), b"x")).collect(),
            "at most 5 files on one message",
        ),
        (
            vec![json!({"name": "a.txt", "data": "not base64!"})],
            "a.txt: the file did not arrive whole",
        ),
    ] {
        let (status, body) = say_files(&s, "Look", files).await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["title"], says);
    }
    assert!(s.store.chat(MANAGED, 398, who("jules")).unwrap().is_empty());
}

#[tokio::test]
async fn files_without_the_assistant_are_refused() {
    let s = server_with(None).await;
    let (status, body) = say_files(&s, "", vec![file("a.txt", b"x")]).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body["title"],
        "files are read for the assistant, and it does not answer here"
    );
}

#[tokio::test]
async fn files_alone_are_a_message() {
    let s = server_with(Some((Script::new(vec![says("Read it.")]), status()))).await;
    let (status, body) = say_files(&s, "  ", vec![file("notes.md", b"# Notes")]).await;
    assert_eq!(status, 200, "{body}");
    let rows = answered(&s, 398, "jules", 1).await;
    let kinds: Vec<ChatKind> = rows.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [ChatKind::File, ChatKind::Assistant]);
}

/// Where the workshop serves tehas's kit: at its path in the repository,
/// where the scripts' relative imports point. The path holds `/host/` and
/// names no route of a host site.
const KIT_PATH: &str = "/vendor/tehas/host/fun/kit/";

/// `page` with the kit's path, and only that, taken out of every link, so
/// a check for a `/host` route sees every other one. The page has no import
/// map to hide one in.
fn routes(page: &str) -> String {
    assert!(!page.contains("importmap"), "{page}");
    page.replace(KIT_PATH, "/kit/")
}

/// A label is offered as `tehas question` gives it, its spaces whole.
#[tokio::test]
async fn a_label_with_odd_spacing_is_offered_as_tehas_gives_it() {
    let s = server().await;
    *s.fake.asks.lock().unwrap() = Some(ODD);
    s.fake.put(issue(398, &["tehas:question"], vec![]));
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(
        v["question"]["answers"][0],
        json!({"label": " Draw  it by hand ", "choice": "option:1"})
    );
}

/// tehas's planning sample with its first option's label spaced oddly.
const ODD: &str = r#"{"api": 1, "issue": 12, "question": {"id": 1, "kind": "plan",
    "comment": 4002, "askedAt": "2026-10-17T14:00:20Z", "choices": [
    {"label": " Draw  it by hand ", "choice": "option:1"},
    {"label": "End this planning session", "choice": "end"}]}}"#;

// --- the answer route and pending presses, pure -------------------------

/// The one decision of an answer press: by `tehas answer` on a factory
/// whose features list every one industry needs, and refused otherwise,
/// before anything runs.
#[test]
fn an_answer_goes_by_tehas_answer_or_nowhere() {
    use ticket_chat::{AnswerRefused, answer_route};
    use workshop_sync::Features;
    assert_eq!(answer_route(Some(Features::Manageable)), Ok(()));
    assert_eq!(answer_route(None), Err(AnswerRefused::Unread));
    assert_eq!(
        answer_route(Some(Features::Lacks("question"))),
        Err(AnswerRefused::Lacks("question"))
    );
    assert_eq!(AnswerRefused::Unread.says(), ticket_chat::ANSWERS_UNREAD);
    assert_eq!(
        AnswerRefused::Lacks("question").says(),
        "This factory's tehas lacks \"question\", so industry does not manage it."
    );
}

#[test]
fn a_pending_press_holds_back_its_repeat_until_it_is_stale() {
    use queue::ticket::Action;
    let end = Action::Answer {
        choice: "end".into(),
    };
    let p = ticket_chat::pending_of(&end, "jules", 1000).unwrap();
    assert_eq!(p.kind, "answer");
    assert_eq!(p.choice.as_deref(), Some("end"));
    assert!(ticket_chat::repeats(&p, &end, 1000 + 60));
    let other = Action::Answer {
        choice: "update".into(),
    };
    assert!(!ticket_chat::repeats(&p, &other, 1060));
    assert!(!ticket_chat::repeats(&p, &Action::Start, 1060));
    let stale = 1000 + ticket_chat::PENDING_STALE;
    assert!(!ticket_chat::repeats(&p, &end, stale));
    assert_eq!(
        ticket_chat::pending_json(Some(&p), stale)["stale"],
        json!(true)
    );
    assert_eq!(ticket_chat::pending_json(None, stale), Value::Null);
    for a in [
        Action::Top,
        Action::Log { text: "x".into() },
        Action::Close {
            reason: queue::ticket::Reason::Completed,
            of: None,
            note: None,
        },
    ] {
        assert_eq!(ticket_chat::pending_of(&a, "jules", 1), None, "{a:?}");
    }
}

#[test]
fn a_pending_press_clears_when_someone_else_moves_the_ticket() {
    let p = ticket_chat::pending_of(&queue::ticket::Action::Start, "jules", 1000).unwrap();
    let row = |at: i64, source: Source| HistoryRow {
        at,
        before: String::new(),
        after: String::new(),
        source,
        what: String::new(),
    };
    assert!(!ticket_chat::moved(
        &p,
        &[row(1001, Source::Person("jules".into()))]
    ));
    assert!(!ticket_chat::moved(&p, &[row(999, Source::Factory)]));
    assert!(ticket_chat::moved(&p, &[row(1001, Source::Factory)]));
    assert!(ticket_chat::moved(
        &p,
        &[row(1000, Source::Person("mate".into()))]
    ));
}

/// A hold comment as the workshop posts it: queue's hold, written in by
/// the adapter's words, as a 1.0.x install wrote it too.
fn hold_comment(by: &str, reason: &str, waited_on: &[u64]) -> String {
    let (text, marker) = queue::ticket::hold(by, reason, waited_on);
    // The rig's own write, the mate of the reader in ports_fake: the
    // comment opens with the marker on its first line, fields `k=v` apart.
    let tehas_ports::Marker::Project { name, fields, .. } = marker else {
        unreachable!("queue's hold carries the hold marker");
    };
    let mut line = format!("<!-- {}", name.as_str());
    for (k, v) in &fields {
        line.push_str(&format!(" {k}={v}"));
    }
    format!("{line} -->\n{text}")
}

/// The marks ticket `n` carries now, as the board reads them.
fn marks_of(s: &Server, n: u64) -> Vec<tehas_ports::Mark> {
    ports_fake::item(&s.fake.site, n).ticket.digest.marks
}

/// The reader may set marks from now on, as a sign-in with more standing.
fn reader_may_write(s: &Server) {
    s.fake.world().clone().with_account(
        "reader",
        tehas_ports::AccountKind::Person,
        tehas_ports::Standing::Write,
    );
}

/// A hold cut after its note is finished by the next hold press, settled
/// by a read: the note is there, so only the label left is taken off. No
/// second note is posted, and the cut is gone.
#[tokio::test]
async fn a_hold_cut_after_its_note_is_finished_by_the_next_press() {
    let s = server().await;
    let hold = json!({"kind": "hold", "reason": "not yet"});
    let (status, why) = s.act(&s.reader, MANAGED, 398, hold.clone()).await;
    assert_eq!(status, 502, "{why}");
    assert!(s.store.cut(MANAGED, 398, "reader").unwrap().is_some());
    reader_may_write(&s);
    let (status, why) = s.act(&s.reader, MANAGED, 398, hold).await;
    assert_eq!(status, 200, "{why}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1, "one note: {writes:?}");
    assert_eq!(writes[0].1.remove, vec!["tehas:ready".to_owned()]);
    let ready = queue::ticket::mark_of("tehas:ready");
    assert!(!marks_of(&s, 398).contains(&ready));
    assert_eq!(s.store.cut(MANAGED, 398, "reader").unwrap(), None);
}

impl Server {
    /// A message of jules on ticket `n` of `f`, and the press that adds it
    /// to the logbook.
    fn message(&self, f: &str, n: u64) -> Value {
        let row = self
            .store
            .chat_add(f, n, who("jules"), 1, ChatKind::Say, "One word.")
            .unwrap();
        json!({"kind": "log", "row": row})
    }

    /// Presses on ticket 398 and holds that press while it reads the
    /// ticket; `meanwhile` runs, then it goes on. What it was answered.
    async fn held_press(&self, press: Value, meanwhile: impl Future<Output = ()>) -> (u16, Value) {
        let go = self.fake.site.hold_next(398);
        let then = async {
            self.fake.read_times(398, 1).await;
            meanwhile.await;
            go.send(()).unwrap();
        };
        let both = async { tokio::join!(self.act(&self.jules, MANAGED, 398, press), then).0 };
        tokio::time::timeout(Duration::from_secs(20), both)
            .await
            .expect("both presses end")
    }
}

type Told = (u16, Value);

impl Server {
    /// Presses `first` as jules on ticket 398 and, while that one reads the
    /// ticket, `second` as `who`. The read ends `well`, or has no answer in
    /// time. What each of the two was answered.
    async fn press_behind(&self, first: Value, behind: (&str, Value), well: bool) -> (Told, Told) {
        self.press_behind_while(first, behind, async {}, well).await
    }

    /// [`Server::press_behind`], and `meanwhile` runs while the second waits.
    async fn press_behind_while(
        &self,
        first: Value,
        (who, second): (&str, Value),
        meanwhile: impl Future<Output = ()>,
        well: bool,
    ) -> (Told, Told) {
        let go = self.fake.site.hold_next(398);
        let behind = async {
            self.fake.read_times(398, 1).await;
            let end = async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                meanwhile.await;
                if well {
                    go.send(()).unwrap();
                }
                drop(go);
            };
            tokio::join!(self.act(who, MANAGED, 398, second), end).0
        };
        let both = async { tokio::join!(self.act(&self.jules, MANAGED, 398, first), behind) };
        tokio::time::timeout(Duration::from_secs(20), both)
            .await
            .expect("both presses end")
    }
}

/// A browser sends a press again by itself when its connection breaks. The
/// second waits for the first, is not made and has the first one's answer:
/// one comment in all, also for "To the top", which nothing else refuses.
#[tokio::test(flavor = "multi_thread")]
async fn two_equal_presses_at_once_post_one_comment() {
    for kind in ["log", "top"] {
        let s = server().await;
        let press = match kind {
            "log" => s.message(MANAGED, 398),
            _ => json!({"kind": kind}),
        };
        let (first, second) = s.press_behind(press.clone(), (&s.jules, press), true).await;
        assert_eq!(first.0, 200, "{kind}: {}", first.1);
        assert_eq!(first, second, "{kind}");
        assert_eq!(s.fake.writes().len(), 1, "{kind}: one comment");
    }
}

/// A press behind an equal one that did not end well is made: it is never
/// told that it is done.
#[tokio::test(flavor = "multi_thread")]
async fn a_press_behind_an_equal_one_that_failed_is_made() {
    let s = server().await;
    let top = json!({"kind": "top"});
    let (first, second) = s.press_behind(top.clone(), (&s.jules, top), false).await;
    assert_eq!((first.0, second.0), (502, 200), "{first:?} {second:?}");
    assert_eq!(s.fake.writes().len(), 1);
}

/// A press behind one of another content, or of another person, is judged
/// for itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_press_behind_another_one_is_judged_for_itself() {
    let s = server().await;
    let (one, two) = (s.message(MANAGED, 398), s.message(MANAGED, 398));
    let (first, second) = s.press_behind(one, (&s.jules, two), true).await;
    assert_eq!((first.0, second.0), (200, 200), "{first:?} {second:?}");
    assert_eq!(s.fake.writes().len(), 2, "two messages");

    let s = server().await;
    let top = json!({"kind": "top"});
    let (first, second) = s.press_behind(top.clone(), (&s.mate, top), true).await;
    assert_eq!((first.0, second.0), (200, 409), "{first:?} {second:?}");
    assert_eq!(s.fake.writes().len(), 1, "a move is not everybody's");

    let s = server().await;
    let close = json!({"kind": "close", "reason": "completed"});
    let (first, second) = s
        .press_behind(json!({"kind": "top"}), (&s.mate, close), true)
        .await;
    assert_eq!((first.0, second.0), (200, 200), "{first:?} {second:?}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 2, "two people");
    assert_ne!(writes[0].2, writes[1].2, "each as themselves");
}

impl Server {
    /// A session of its own for `login`, whose account has the number
    /// `account`, with a token that is good until `ends`. It was last used so
    /// long ago that `within` seconds after `at` it has been idle for too long.
    fn session_of(
        &self,
        login: &str,
        account: &str,
        (at, within): (i64, i64),
        ends: i64,
    ) -> String {
        let token = format!("tok-{login}");
        let person = Person::signed_in(login.into(), account.into(), token, ends);
        self.fake.sign_in(&person);
        self.auth.open_session(person, at + within - IDLE).unwrap()
    }

    /// Ends once a press has used `own`, a [`Server::session_of`] with the same times: its
    /// sign-in stood, so with a press under way it waits. Fails when none has
    /// before the session is over.
    async fn waits(&self, own: &str, (at, within): (i64, i64)) {
        let over = at + within + 1;
        let cookie = format!("{COOKIE}={own}");
        let site = self.auth.sites.site(false);
        while !self.auth.alive(&site, &cookie, over) {
            assert!(seconds() <= over, "the press came too late to wait");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// An equal press has the answer of the one before it for the same account
/// alone, in the same browser or in another.
#[tokio::test(flavor = "multi_thread")]
async fn an_equal_press_has_the_answer_of_the_same_account_alone() {
    let top = json!({"kind": "top"});
    for (login, account, made) in [("jules", "1", 1), ("jules", "99", 2), ("renamed", "1", 1)] {
        let s = server().await;
        let other = s.session_of(login, account, (seconds(), 10), i64::MAX);
        let (first, second) = s
            .press_behind(top.clone(), (&other, top.clone()), true)
            .await;
        assert_eq!((first.0, second.0), (200, 200), "{first:?} {second:?}");
        assert_eq!(s.fake.writes().len(), made, "{login} {account}");
    }
}

/// A press that waited is one of nobody when its sign-in ended or ran out
/// meanwhile: it is not made, and is told nothing of the ticket, whether it
/// would have had the first one's answer, been made, or been refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_press_whose_sign_in_ends_while_it_waits_is_told_to_sign_in() {
    let top = json!({"kind": "top"});
    let presses = [
        (top.clone(), 200, 1),
        (json!({"kind": "hold", "reason": "not yet"}), 200, 2),
        (json!({"kind": "release"}), 409, 1),
    ];
    for (press, signed_in, made) in presses {
        for runs_out in [None, Some(false), Some(true)] {
            let s = server().await;
            let at = seconds();
            // Where nothing runs out, a slow machine has more time.
            let (within, ends) = match runs_out {
                Some(true) => (2, at + 4),
                _ => (10, i64::MAX),
            };
            let own = s.session_of("jules", "1", (at, within), ends);
            let meanwhile = async {
                s.waits(&own, (at, within)).await;
                match runs_out {
                    None => {}
                    Some(false) => {
                        let (status, _) = s.ask("POST", "/auth/signout", Some(&own), None).await;
                        assert!(status < 400, "{status}");
                    }
                    Some(true) => tokio::time::sleep(Duration::from_millis(4100)).await,
                }
            };
            let behind = (own.as_str(), press.clone());
            let (first, second) = s
                .press_behind_while(top.clone(), behind, meanwhile, true)
                .await;
            assert_eq!(first.0, 200, "{first:?}");
            let writes = s.fake.writes().len();
            match runs_out {
                None => assert_eq!((second.0, writes), (signed_in, made), "{press}: {second:?}"),
                Some(_) => {
                    let none = s.act("", MANAGED, 398, press.clone()).await;
                    assert_eq!((second, writes), (none, 1), "{press} {runs_out:?}");
                }
            }
        }
    }
}

/// A press whose sign-in ends while its body still comes, after the first
/// part was read as the person's: it is not made, and has the answer of one
/// who is not signed in.
#[tokio::test(flavor = "multi_thread")]
async fn a_press_whose_sign_in_ends_between_its_parts_is_not_made() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for ends in ["stays", "signs out", "runs out"] {
        let s = server().await;
        let at = seconds();
        let (within, until) = match ends {
            "runs out" => (2, at + 4),
            _ => (10, i64::MAX),
        };
        let own = s.session_of("jules", "1", (at, within), until);
        let press = json!({"kind": "top"}).to_string();
        let (one, two) = press.split_at(5);
        let mut stream = TcpStream::connect(s.addr).await.unwrap();
        let head = format!(
            "POST /api/{MANAGED}/ticket/398/act HTTP/1.1\r\nhost: {CHAT}\r\n\
             origin: http://{CHAT}\r\ncookie: {COOKIE}={own}; {HOST_COOKIE}={own}\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{one}",
            press.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        s.waits(&own, (at, within)).await;
        match ends {
            "signs out" => {
                let (status, _) = s.ask("POST", "/auth/signout", Some(&own), None).await;
                assert!(status < 400, "{status}");
            }
            "runs out" => tokio::time::sleep(Duration::from_millis(4100)).await,
            _ => {}
        }
        assert!(s.fake.writes().is_empty(), "{ends}: half a press");
        stream.write_all(two.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        let (status, made) = match ends {
            "stays" => ("200", 1),
            _ => ("401", 0),
        };
        let line = answer.lines().next().unwrap_or_default();
        assert!(line.contains(status), "{ends}: {answer}");
        assert_eq!(s.fake.writes().len(), made, "{ends}");
    }
}

/// An equal press is made when the first has ended before it, and when it
/// is on another ticket.
#[tokio::test(flavor = "multi_thread")]
async fn an_equal_press_later_or_on_another_ticket_is_made() {
    let s = server().await;
    let top = json!({"kind": "top"});
    let (status, body) = s
        .held_press(top.clone(), async {
            let (status, body) = s.act(&s.jules, MANAGED, 399, top.clone()).await;
            assert_eq!(status, 200, "{body}");
        })
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = s.act(&s.jules, MANAGED, 398, top).await;
    assert_eq!(status, 200, "{body}");
    let on: Vec<u64> = s.fake.writes().iter().map(|w| w.0).collect();
    assert_eq!(on, [399, 398, 398]);
}

/// A press waits for the one before it for a while only, and is told that
/// one is still under way. That one goes on to its end, and the next press
/// has its turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_press_behind_one_that_hangs_waits_for_a_while_only() {
    let s = server().await;
    s.app.presses_wait_for(200);
    let first = s.message(MANAGED, 398);
    let (status, body) = s
        .held_press(first.clone(), async {
            let (status, body) = s.act(&s.jules, MANAGED, 398, first.clone()).await;
            assert_eq!(
                (status, &body["title"]),
                (504, &json!(web::TURN_TAKEN)),
                "{body}"
            );
            assert!(s.fake.writes().is_empty());
            // One whose sign-in runs out meanwhile is not told of it.
            s.app.presses_wait_for(4100);
            let at = seconds();
            let own = s.session_of("jules", "1", (at, 2), at + 4);
            let press = s.act(&own, MANAGED, 398, first.clone());
            let (told, ()) = tokio::join!(press, s.waits(&own, (at, 2)));
            assert_eq!(told.0, 401);
        })
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(s.fake.writes().len(), 1);
    let next = s.message(MANAGED, 398);
    let (status, body) = s.act(&s.jules, MANAGED, 398, next).await;
    assert_eq!(status, 200, "{body}");
}

/// A press waits for no press on another ticket, nor for one on the same
/// number in another factory.
#[tokio::test(flavor = "multi_thread")]
async fn presses_on_two_tickets_do_not_wait_for_each_other() {
    let s = server().await;
    s.app.presses_wait_for(200);
    let (status, body) = s
        .held_press(s.message(MANAGED, 398), async {
            for (f, n) in [(MANAGED, 399), (LABELS, 398)] {
                let (status, body) = s.act(&s.jules, f, n, s.message(f, n)).await;
                assert_eq!(status, 200, "{f} #{n}: {body}");
            }
        })
        .await;
    assert_eq!(status, 200, "{body}");
}

/// A press whose connection goes away while it waits for its turn is not
/// made later, when nobody looks.
#[tokio::test(flavor = "multi_thread")]
async fn a_press_whose_person_leaves_while_it_waits_is_not_made() {
    let s = server().await;
    let (status, body) = s
        .held_press(s.message(MANAGED, 398), async {
            let other = s.act(&s.mate, MANAGED, 398, json!({"kind": "top"}));
            let left = tokio::time::timeout(Duration::from_millis(200), other).await;
            assert!(left.is_err(), "it waits: {left:?}");
            // The server has the time to see that the connection is gone.
            tokio::time::sleep(Duration::from_millis(200)).await;
        })
        .await;
    assert_eq!(status, 200, "{body}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(s.fake.writes().len(), 1);
}

/// A cut press whose end is refused again stays cut: the press after it
/// still knows the note, and posts no second one (#3246).
#[tokio::test]
async fn a_cut_press_refused_again_is_still_finished_with_one_note() {
    let s = server().await;
    let hold = json!({"kind": "hold", "reason": "not yet"});
    for press in ["the first press", "the press that would finish it"] {
        let (status, why) = s.act(&s.reader, MANAGED, 398, hold.clone()).await;
        assert_eq!(status, 502, "{press}: {why}");
        assert!(
            s.store.cut(MANAGED, 398, "reader").unwrap().is_some(),
            "{press} leaves what is left to finish"
        );
    }
    reader_may_write(&s);
    let (status, why) = s.act(&s.reader, MANAGED, 398, hold).await;
    assert_eq!(status, 200, "{why}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1, "one note: {writes:?}");
    assert_eq!(s.store.cut(MANAGED, 398, "reader").unwrap(), None);
}

/// A close cut after its note is finished the same way: no second note,
/// and the ticket closes.
#[tokio::test]
async fn a_close_cut_after_its_note_is_finished_by_the_next_close() {
    let s = server().await;
    let close = json!({"kind": "close", "reason": "completed"});
    let (status, why) = s.act(&s.reader, MANAGED, 398, close.clone()).await;
    assert_eq!(status, 502, "{why}");
    reader_may_write(&s);
    let (status, why) = s.act(&s.reader, MANAGED, 398, close).await;
    assert_eq!(status, 200, "{why}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1, "one note: {writes:?}");
    assert!(writes[0].1.close.is_some(), "{writes:?}");
    assert!(!ticket_chat::is_open(&ports_fake::item(&s.fake.site, 398)));
}

/// A press GitHub did not say had posted its note is settled by a read: a
/// note of the person's with the same text and markers since the press is
/// the press's, and is not posted again; none found, the press is posted
/// again whole, once.
#[tokio::test]
async fn a_press_whose_note_may_have_posted_is_settled_by_a_read() {
    for landed in [true, false] {
        let s = server().await;
        let hold = json!({"kind": "hold", "reason": "not yet"});
        let (status, _) = s.act(&s.reader, MANAGED, 398, hold.clone()).await;
        assert_eq!(status, 502);
        // As GitHub's answer to the note had been lost: no id is known.
        let mut cut = s.store.cut(MANAGED, 398, "reader").unwrap().unwrap();
        cut.posted.take().unwrap();
        s.store.set_cut(MANAGED, 398, "reader", &cut).unwrap();
        if !landed {
            s.fake.world().clear_comments(398);
        }
        reader_may_write(&s);
        let (status, why) = s.act(&s.reader, MANAGED, 398, hold).await;
        assert_eq!(status, 200, "{landed}: {why}");
        let notes = s.fake.writes().len();
        assert_eq!(notes, if landed { 1 } else { 2 }, "{landed}");
        let ready = queue::ticket::mark_of("tehas:ready");
        assert!(!marks_of(&s, 398).contains(&ready), "{landed}");
    }
}

/// A ticket closed by more open pull requests than the page reads (a
/// fork's can add them) is still drawn and pressed: no pull request is
/// shown, and the view says so.
#[tokio::test]
async fn too_many_open_pull_requests_leave_the_ticket_drawn_and_pressable() {
    let s = server().await;
    let mut many = issue(398, &["tehas:ready"], Vec::new());
    many["closedByPullRequestsReferences"] = json!({"nodes": (500..506)
        .map(|n| json!({"number": n, "state": "OPEN", "mergedAt": null}))
        .collect::<Vec<_>>()});
    s.fake.put(many);
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(v["changes_unread"], true, "{v}");
    let (status, why) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"kind": "hold", "reason": "wait"}),
        )
        .await;
    assert_eq!(status, 200, "{why}");
}

/// A person's reply is a note on the ticket, never an answer: while a
/// question of a kind industry does not know waits, a reply posts one note
/// and sends nothing to the factory's `tehas answer`.
#[tokio::test]
async fn a_reply_to_a_question_of_an_unknown_kind_is_one_note_and_no_answer() {
    let s = server().await;
    *s.fake.asks.lock().unwrap() = Some(question_made_up());
    s.fake.put(issue(
        398,
        &["tehas:question"],
        vec![comment("tehas-app[bot]", "How was this cycle?")],
    ));
    let (status, why) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"kind": "reply", "text": "Draw it round."}),
        )
        .await;
    assert_eq!(status, 200, "{why}");
    assert!(s.fake.answers.lock().unwrap().is_empty());
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert!(writes[0].1.comment.contains("Draw it round."), "{writes:?}");
}

/// The in-process sync's setup on `s`: a factory status the fake MCP
/// answers, a gate that is a script logging each call to the answer's path,
/// and the managed factory watched through `queue`.
fn in_process(
    s: &Server,
    queue: workshop_sync::open_work::QueueSite,
) -> (
    workshop_sync::Watched,
    std::path::PathBuf,
    testing::fake_mcp::Fake,
) {
    use mcp::FactoryTool;
    use testing::fake_mcp;
    let mcp_fake = fake_mcp::start(fake_mcp::Script::default().tool(
        FactoryTool::Status.name(),
        json!({"status": "pass", "stale": false, "repo": "acme/acme-web", "paused": false,
               "queue": {"inLine": 5, "building": 0}, "cycles": []}),
    ));
    let log = s._dir.path().join("gate.log");
    let script = format!(
        "echo \"$*\" >>'{log}'\ncase \"$*\" in\n*'factory api '*) echo '{{\"api\":1,\"repo\":\"acme/acme-web\",\"features\":[\"status\",\"limit\",\"start-order\",\"host-message\",\"refresh-pr\",\"host-start\",\"history\",\"mcp-dashboard-keys\",\"state-move\",\"clean\",\"disk\",\"cycle-writes\",\"settings-rules\",\"status-previews\",\"answer\",\"question\"]}}' ;;\n*'factory order '*) i=$(printf '%s' \"$*\" | sed -n 's/.*--issues \\([0-9,]*\\).*/\\1/p'); echo \"{{\\\"api\\\":1,\\\"state\\\":\\\"ok\\\",\\\"issues\\\":[$i],\\\"only\\\":true,\\\"reason\\\":\\\"industry queue\\\"}}\" ;;\n*) echo '{{\"pools\":[]}}' ;;\nesac\n",
        log = log.display(),
    );
    let gate = workshop_sync::Gate {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script, "sh".into()],
    };
    let watched = workshop_sync::Watched {
        name: MANAGED.into(),
        repo: "acme/acme-web".into(),
        project: MANAGED.into(),
        lanes: 2,
        reserved: Default::default(),
        markers: ["jules".to_owned()].into(),
        tickets: settings::Tickets::Managed,
        milestones: settings::Milestones::Industry,
        login: "tehas-app[bot]".into(),
        mcp: Arc::new(mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap()),
        queue,
        ordering: workshop_sync::Ordering::new(Arc::new(workshop_sync::GateOrders {
            gate,
            project: MANAGED.into(),
        })),
        index: 0,
        of: 1,
    };
    (watched, log, mcp_fake)
}

/// The sync, in process, on the real App (the lead's ruling (b) on #1736):
/// a queue site over tehas's World holding the page's tickets, one
/// `watch::queue_pass` with the start order going to a gate that is a
/// script, then the App's own routes. Three things are read back: a synced
/// view on `GET /api/<f>/queue`, the order reaching the gate, and a
/// ticket's first view drawn from the sync's `WorkItem` while the page's
/// own read of GitHub is held. The subprocess's end-to-end test
/// (`serve::serves_a_factory_end_to_end`) keeps what only a process shows.
#[tokio::test]
async fn a_sync_through_the_queue_site_reaches_the_view_the_gate_and_the_first_view() {
    let s = server().await;
    let queue = workshop_sync::open_work::QueueSite::new(Arc::new(
        tehas_ports::fake::FakeSite::new(s.fake.world()),
    ));
    let (watched, log, _mcp) = in_process(&s, queue);
    tokio::time::timeout(
        Duration::from_secs(30),
        workshop_sync::queue_pass(&*s.app, &s.store, &watched),
    )
    .await
    .expect("the queue pass ends")
    .unwrap();

    // A synced view.
    let (status, body) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/queue"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let q: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(q["view"]["loose"]["398"]["title"], "Issue 398", "{q}");
    assert!(q["paused"].is_null(), "{q}");
    assert!(q["next"].as_array().is_some_and(|n| !n.is_empty()), "{q}");

    // The order reached the gate.
    let asked = std::fs::read_to_string(&log).unwrap();
    assert!(
        asked.contains(&format!("factory order {MANAGED} --issues ")) && asked.contains("--only"),
        "{asked}"
    );

    // A ticket's first view, from the sync's WorkItem: no page has read
    // #398, and the page's read of GitHub is held.
    s.fake.hold(true);
    let mut stream = s.stream(&s.jules, 398).await;
    let parts = tokio::time::timeout(Duration::from_secs(20), stream.view()).await;
    s.fake.hold(false);
    let parts = parts.expect("a first view, from the sync's WorkItem");
    let head = &parts["head"];
    assert!(
        head.contains("data-partial") && head.contains("Issue 398</h1>"),
        "{head}"
    );
}

/// The lead's ruling on #1736: the App's bot account not read at the start
/// is asked again at the start of each sync until it reads (the first
/// failure was said at the start, a further one is quiet; on GitHub the
/// site tells no account as the App's until then). The App is told by its account,
/// never its login: a label another App put on under the App's own login is
/// that program's (`Source::Bot`), one the factory's account put on is the
/// App's.
#[tokio::test]
async fn a_sync_asks_for_the_apps_account_until_it_reads_and_tells_the_app_by_its_account() {
    use tehas_ports::fake::{Fault, Faulty, IdentityOp, Op};
    use tehas_ports::{AccountKind, Standing};
    let s = server().await;
    let world = s.fake.world().clone();
    world
        .clone()
        .with_account("tehas-app[bot]", AccountKind::Bot, Standing::Write);
    ports_fake::put(
        &world,
        &json!({
            "number": 398, "title": "Issue 398", "body": "",
            "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "bug"}]},
            "timelineItems": {"nodes": [
                {"__typename": "LabeledEvent", "label": {"name": "tehas:ready"},
                 "actor": {"login": tehas_ports::fake::FACTORY},
                 "createdAt": "2026-11-20T10:00:00Z"},
                {"__typename": "LabeledEvent", "label": {"name": "bug"},
                 "actor": {"login": "tehas-app[bot]"},
                 "createdAt": "2026-11-20T10:01:00Z"},
            ]},
        }),
    );
    let faulty = Faulty::new(tehas_ports::fake::FakeSite::new(&world))
        .on(Op::Identity(IdentityOp::Me), Fault::Unreachable)
        .times(1);
    let queue = workshop_sync::open_work::QueueSite {
        site: Arc::new(faulty),
        me: workshop_sync::open_work::Me::unread(|_, _| ()),
        holders: Default::default(),
    };
    let me = queue.me.clone();
    let (watched, _log, _mcp) = in_process(&s, queue);
    let pass = || async {
        tokio::time::timeout(
            Duration::from_secs(30),
            workshop_sync::queue_pass(&*s.app, &s.store, &watched),
        )
        .await
        .expect("the queue pass ends")
        .unwrap()
    };
    pass().await;
    assert!(
        !me.is_known(),
        "the first ask failed, quietly, and the sync went on"
    );
    pass().await;
    assert!(me.is_known(), "a later sync read it");

    let (_, rows) = s.store.ticket(MANAGED, 398).unwrap().unwrap();
    let source = |when: &str| {
        let at = chrono::DateTime::parse_from_rfc3339(when)
            .unwrap()
            .timestamp();
        rows.iter()
            .find(|r| r.at == at)
            .map(|r| r.source.clone())
            .unwrap_or_else(|| panic!("no row at {when}: {rows:?}"))
    };
    assert_eq!(source("2026-11-20T10:00:00Z"), Source::App, "{rows:?}");
    assert_eq!(
        source("2026-11-20T10:01:00Z"),
        Source::Bot("tehas-app[bot]".into()),
        "{rows:?}"
    );
}

/// A hold of somebody the factory takes no work from, who may not write
/// either, counts until a sync has asked about them. After it no page shows
/// the ticket held, though the page's own read has the comment, and Start
/// works beside it.
#[tokio::test]
async fn a_hold_counts_on_the_page_as_the_sync_read_its_author() {
    let s = server().await;
    let hold = hold_comment("reader", "not now", &[]);
    s.fake.put(issue(398, &[], vec![comment("reader", &hold)]));
    let before = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(before["state"]["says"], "Held: not now");
    let site = Arc::new(tehas_ports::fake::FakeSite::new(s.fake.world()));
    let queue = workshop_sync::open_work::QueueSite::new(site);
    let (watched, _log, _mcp) = in_process(&s, queue);
    workshop_sync::queue_pass(&*s.app, &s.store, &watched)
        .await
        .unwrap();
    assert_eq!(s.store.hold(MANAGED, 398).unwrap(), None);
    let after = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(after["state"]["says"], "Not assigned");
    assert_eq!(action(&after, "start")["enabled"], true);
    let start = json!({"kind": "start"});
    let (status, why) = s.act(&s.jules, MANAGED, 398, start).await;
    assert_eq!(status, 200, "{why}");
    assert_eq!(s.fake.writes()[0].1.add, vec!["tehas:ready".to_owned()]);
}

/// What a sync read of whose hold counts lasts for a while. When no sync
/// succeeds any more, every hold counts again.
#[tokio::test]
async fn while_no_sync_reads_whose_hold_counts_every_hold_does() {
    let s = server().await;
    let hold = hold_comment("reader", "not now", &[]);
    s.fake.put(issue(398, &[], vec![comment("reader", &hold)]));
    for (age, says) in [(400, "Not assigned"), (430, "Held: not now")] {
        let judged = workshop_sync::Judged {
            at: net::now() - age,
            strangers: ["reader".to_owned()].into(),
            ..Default::default()
        };
        s.app.board().judged_read(MANAGED, judged);
        let v = s.view(&s.jules, MANAGED, 398).await;
        assert_eq!(v["state"]["says"], says, "{age}");
    }
}

/// The first view comes from the last sync, but not once it says that a hold
/// does not count and no sync has read that for a while.
#[tokio::test]
async fn an_old_sync_paints_no_ticket_without_its_hold() {
    for (age, paints) in [(400, true), (430, false)] {
        let s = server().await;
        let hold = hold_comment("reader", "not now", &[]);
        s.fake.put(issue(398, &[], vec![comment("reader", &hold)]));
        let open = [(398, s.fake.issues.lock().unwrap()[&398].clone())].into();
        let mut open = crate::ports_fake::open_items(open);
        let strangers = std::collections::BTreeSet::from(["reader".to_owned()]);
        queue::ticket::settle(open.get_mut(&398).unwrap(), &strangers);
        let board = s.app.board();
        board.open_read(MANAGED, open, BTreeMap::new());
        let judged = workshop_sync::Judged {
            at: net::now() - age,
            strangers,
            ..Default::default()
        };
        board.judged_read(MANAGED, judged);
        let parts = s.stream(&s.jules, 398).await.view().await;
        let head = &parts["head"];
        assert_eq!(head.contains("data-partial"), paints, "{age}: {head}");
    }
}

/// A hold not known to count never stands in the way of a person's own: it
/// is written, beside the other. Over one that counts there is nothing to
/// write.
#[tokio::test]
async fn a_hold_is_taken_over_one_not_known_to_count() {
    for counted in [false, true] {
        let s = server().await;
        let hold = hold_comment("reader", "not now", &[]);
        s.fake.put(issue(398, &[], vec![comment("reader", &hold)]));
        if counted {
            let judged = workshop_sync::Judged {
                at: net::now(),
                counted: ["reader".to_owned()].into(),
                ..Default::default()
            };
            s.app.board().judged_read(MANAGED, judged);
        }
        let press = json!({"kind": "hold", "reason": "the schema first"});
        let (status, why) = s.act(&s.jules, MANAGED, 398, press).await;
        assert_eq!(status, if counted { 409 } else { 200 }, "{why}");
        assert_eq!(s.fake.writes().len(), usize::from(!counted));
        let v = s.view(&s.jules, MANAGED, 398).await;
        let says = if counted {
            "Held: not now"
        } else {
            "Held: the schema first"
        };
        assert_eq!(v["state"]["says"], says);
    }
}

/// A hold the last sync kept stands on the page and against a start, when
/// the ticket has more comments than are read; `tehas:ready` ends it.
#[tokio::test]
async fn a_hold_stands_behind_a_hundred_comments() {
    let s = server().await;
    let hold = hold_comment("jules", "not now", &[]);
    let queue = || {
        let site = Arc::new(tehas_ports::fake::FakeSite::new(s.fake.world()));
        workshop_sync::open_work::QueueSite::new(site)
    };
    let mut comments = vec![comment("jules", &hold)];
    s.fake.put(issue(398, &[], comments.clone()));
    let sync = async || {
        let (watched, _log, _mcp) = in_process(&s, queue());
        workshop_sync::queue_pass(&*s.app, &s.store, &watched)
            .await
            .unwrap();
        s.store.hold(MANAGED, 398).unwrap().map(|h| h.by)
    };
    assert_eq!(sync().await.as_deref(), Some("jules"));
    comments.extend((0..100).map(|i| comment("reader", &format!("word {i}"))));
    s.fake.put(issue(398, &[], comments));
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(v["state"]["says"], "Held: not now");
    let (status, why) = s
        .act(&s.jules, MANAGED, 398, json!({"kind": "start"}))
        .await;
    assert_eq!(status, 409, "{why}");
    assert_eq!(sync().await.as_deref(), Some("jules"));
    assert_eq!(sync().await.as_deref(), Some("jules"));
    let (status, why) = s
        .act(&s.jules, MANAGED, 398, json!({"kind": "release"}))
        .await;
    assert_eq!(status, 200, "{why}");
    assert_eq!(sync().await, None);
}

/// Ticket 398 with jules's hold among its comments, `after` later ones,
/// `labels`, and `tehas:ready` put on after the hold by `ready`.
fn held_398(labels: &[&str], after: usize, ready: Option<Value>) -> Value {
    let mut comments = vec![comment("jules", &hold_comment("jules", "not now", &[]))];
    comments.extend((0..after).map(|i| comment("reader", &format!("word {i}"))));
    let mut v = issue(398, labels, comments);
    if let Some(actor) = ready {
        v["timelineItems"]["nodes"] = json!([{
            "__typename": "LabeledEvent",
            "createdAt": "2026-11-04T10:00:00Z",
            "label": {"name": "tehas:ready"},
            "actor": actor,
        }]);
    }
    v
}

/// A site that holds `tickets`, and one more that can start.
fn site_of(tickets: &[Value]) -> tehas_ports::fake::FakeSite {
    use tehas_ports::{AccountKind, Standing};
    let world = tehas_ports::fake::World::new()
        .with_account("jules", AccountKind::Person, Standing::Write)
        .with_account("reader", AccountKind::Person, Standing::Read)
        .with_account("helper", AccountKind::Bot, Standing::None);
    let other = issue(399, &["tehas:ready"], Vec::new());
    for v in tickets.iter().chain([&other]) {
        ports_fake::put(&world, v);
    }
    tehas_ports::fake::FakeSite::new(&world)
}

/// The state a sync of `site` keeps of ticket `n`.
async fn synced(s: &Server, site: Arc<dyn tehas_ports::Site>, n: u64) -> queue::ticket::Ticket {
    let queue = workshop_sync::open_work::QueueSite::new(site);
    synced_by(s, &queue, n).await
}

/// The state the next sync of `queue`'s factory keeps of ticket `n`.
async fn synced_by(
    s: &Server,
    queue: &workshop_sync::open_work::QueueSite,
    n: u64,
) -> queue::ticket::Ticket {
    let (watched, _log, _mcp) = in_process(s, queue.clone());
    workshop_sync::queue_pass(&*s.app, &s.store, &watched)
        .await
        .unwrap();
    s.store.ticket(MANAGED, n).unwrap().unwrap().0
}

fn is_held(t: &queue::ticket::Ticket) -> bool {
    matches!(t, queue::ticket::Ticket::Held(h) if h.by == "jules" && h.reason == "not now")
}

/// A hold ends by a person's release and by nothing else: no state of the
/// ticket, no close and no reopening ends it, whenever the syncs read it.
#[tokio::test]
async fn a_hold_ends_by_a_release_alone() {
    use queue::ticket::Ticket;
    let jules = || Some(json!({"login": "jules"}));
    for (label, state) in [
        ("tehas:running", Ticket::Running),
        ("tehas:planning", Ticket::Planning),
        ("tehas:refreshing", Ticket::Refreshing),
        ("closed", Ticket::Done),
    ] {
        let s = server().await;
        let step = async |labels: &[&str], after, ready| {
            let mut v = held_398(labels, after, ready);
            if labels == ["closed"] {
                v["state"] = json!("CLOSED");
            }
            synced(&s, Arc::new(site_of(&[v])), 398).await
        };
        if label == "closed" {
            assert!(is_held(&step(&[], 0, None).await));
        }
        // The hold is read in this state, or was before it.
        assert_eq!(step(&[label], 0, None).await, state);
        assert_eq!(step(&[label], 100, None).await, state);
        assert!(is_held(&step(&[], 100, None).await), "{label}");
        assert!(is_held(&step(&[], 200, None).await), "{label}");
        // Released in this state, it does not come back.
        assert_eq!(step(&[label], 200, jules()).await, state);
        assert_eq!(step(&[], 200, jules()).await, Ticket::NotReady, "{label}");
        assert_eq!(step(&[], 300, None).await, Ticket::NotReady, "{label}");
    }
}

/// `tehas:ready` ends a hold when a person put it on. While one of an App is
/// on, the factory may start the ticket; once it is off, the hold stands.
#[tokio::test]
async fn a_hold_ends_by_a_persons_ready_alone() {
    for (actor, ends) in [
        (json!({"login": "jules"}), true),
        (json!({"login": "helper"}), false),
        (Value::Null, false),
    ] {
        for after in [0, 100] {
            let s = server().await;
            let step = async |labels: &[&str], after, ready| {
                let v = held_398(labels, after, ready);
                synced(&s, Arc::new(site_of(&[v])), 398).await
            };
            assert!(is_held(&step(&[], 0, None).await));
            let ready = Some(actor.clone());
            let on = step(&["tehas:ready"], after, ready.clone()).await;
            assert_eq!(on, queue::ticket::Ticket::Queued);
            let off = step(&[], after, ready).await;
            assert_eq!(is_held(&off), !ends, "{actor} {after}: {off:?}");
        }
    }
}

/// A hold behind a hundred comments that no sync read is looked for with all
/// of the ticket's comments, once, and again after a time without a sync. A
/// read that fails is made again by the next sync.
#[tokio::test]
async fn a_hold_no_sync_read_is_looked_for_once() {
    use tehas_ports::fake::{BoardOp, Fault, Faulty, Op};
    let s = server().await;
    let read = Op::Board(BoardOp::WorkItem);
    let site = |after| Faulty::new(site_of(&[held_398(&[], after, None)]));
    let down = Arc::new(site(100).on(read, Fault::Unreachable));
    assert!(!is_held(&synced(&s, down, 398).await));
    let up = Arc::new(site(100));
    assert!(is_held(&synced(&s, up.clone(), 398).await));
    assert_eq!(up.calls(read), 1);
    assert!(is_held(&synced(&s, up.clone(), 398).await));
    assert_eq!(up.calls(read), 1);
    // The last sync that read it is from before the oldest comment read.
    s.store.keep_hold(MANAGED, 398, None, 0).unwrap();
    assert!(is_held(&synced(&s, up.clone(), 398).await));
    assert_eq!(up.calls(read), 2);
}

/// One sync looks for the holds of five such tickets, and the next goes on.
/// One with more comments than any read takes is asked about once.
#[tokio::test]
async fn a_few_tickets_a_sync_are_read_with_all_comments() {
    use tehas_ports::fake::{BoardOp, Faulty, Op};
    let s = server().await;
    let of = |n: u64, after| {
        let mut v = held_398(&[], after, None);
        v["number"] = json!(n);
        v
    };
    let tickets: Vec<Value> = (391..398)
        .map(|n| of(n, 100))
        .chain([of(390, 1000)])
        .collect();
    let site = Arc::new(Faulty::new(site_of(&tickets)));
    let read = Op::Board(BoardOp::WorkItem);
    let held = || {
        let kept = s.store.tickets(MANAGED).unwrap();
        (391..398).filter(|n| is_held(&kept[n].0)).count()
    };
    synced(&s, site.clone(), 391).await;
    assert_eq!((site.calls(read), held()), (5, 4));
    synced(&s, site.clone(), 391).await;
    assert_eq!((site.calls(read), held()), (8, 7));
    synced(&s, site.clone(), 391).await;
    assert_eq!(site.calls(read), 8);
}

/// A read of all comments that ends in an answer which may be whole the next
/// time is made again. One that is past what a read takes is not.
#[tokio::test]
async fn an_answer_that_did_not_read_is_asked_for_again() {
    use tehas_ports::fake::{BoardOp, Fault, Faulty, Op};
    let read = Op::Board(BoardOp::WorkItem);
    for (fault, again) in [
        (Fault::Inconsistent, true),
        (Fault::Malformed, true),
        (Fault::Cut, false),
        (Fault::TooLarge, false),
    ] {
        let s = server().await;
        let said = format!("{fault:?}");
        let site = Faulty::new(site_of(&[held_398(&[], 100, None)]));
        let site = Arc::new(site.on(read, fault).times(1));
        assert!(!is_held(&synced(&s, site.clone(), 398).await), "{said}");
        let next = synced(&s, site.clone(), 398).await;
        assert_eq!(is_held(&next), again, "{said}");
        assert_eq!(site.calls(read), 1 + u32::from(again), "{said}");
    }
}

/// The tickets asked for the longest ago go first, and a read that failed
/// is one asked for: neither five that fail nor five with new comments all
/// the time keep a sixth from its turn.
#[tokio::test]
async fn the_ticket_longest_untried_is_looked_at_first() {
    use tehas_ports::fake::{BoardOp, Fault, Faulty, Op};
    let read = Op::Board(BoardOp::WorkItem);
    let of = |busy: bool| {
        let tickets: Vec<Value> = (391..397)
            .map(|n| {
                let mut v = held_398(&[], 100, None);
                v["number"] = json!(n);
                if busy && n < 396 {
                    let now = chrono::Utc::now().to_rfc3339();
                    for c in v["comments"]["nodes"].as_array_mut().unwrap() {
                        c["createdAt"] = json!(now);
                    }
                }
                v
            })
            .collect();
        Faulty::new(site_of(&tickets))
    };
    for site in [of(false).on(read, Fault::Timeout).times(5), of(true)] {
        let s = server().await;
        let site = Arc::new(site);
        let queue = workshop_sync::open_work::QueueSite::new(site.clone());
        assert!(!is_held(&synced_by(&s, &queue, 396).await));
        assert_eq!(site.calls(read), 5);
        assert!(is_held(&synced_by(&s, &queue, 396).await));
        assert_eq!(site.calls(read), 10);
    }
}

/// An epic whose text does not count is said once in the log and on its
/// page, gets no label, and is left where it is. What it names is placed as
/// any ticket. One that is not known holds the milestones.
#[tokio::test]
async fn an_epic_that_does_not_count_is_said() {
    use tehas_ports::fake::{Fault, Faulty, IdentityOp, Op};
    let s = server().await;
    let epic = |n: u64, who: &str, labels: &[&str], body: &str| {
        let mut v = issue(n, labels, Vec::new());
        v["title"] = json!("Epic: export");
        v["author"]["login"] = json!(who);
        v["body"] = json!(body);
        v
    };
    let tickets = [
        epic(380, "reader", &["epic"], "- #381\n- #382"),
        epic(383, "reader", &[], "- #381"),
        epic(384, "jules", &["epic"], "- #382"),
        issue(381, &[], Vec::new()),
        issue(382, &[], Vec::new()),
    ];
    let site = Arc::new(site_of(&tickets));
    synced(&s, site.clone(), 380).await;
    let l = s.app.lineup(MANAGED).unwrap();
    assert!(!l.unknown);
    assert!(l.skip.contains(&380), "{:?}", l.skip);
    let named = [381, 382].iter().any(|n| l.skip.contains(n));
    assert!(!named, "what it names goes its own way: {:?}", l.skip);
    let epics: Vec<u64> = l.view.epics.keys().copied().collect();
    assert_eq!(epics, [384]);
    let got = ports_fake::item(&ports_fake::Counted::new(site.world()), 383);
    assert!(got.ticket.digest.marks.is_empty(), "no label is put on");

    // Said by the first sync, and by no later one.
    let said = |n: u64, why: &str| workshop_sync::Epics {
        said: [(n, why.to_owned())].into(),
        ..Default::default()
    };
    let board = s.app.board();
    assert_eq!(board.epics_settled(MANAGED, said(1, "why")), ["#1: why"]);
    assert!(board.epics_settled(MANAGED, said(1, "why")).is_empty());

    synced(&s, site, 380).await;
    s.fake.put(tickets[0].clone());
    let v = s.view(&s.jules, MANAGED, 380).await;
    let text = v["logbook"][0]["text"].as_str().unwrap();
    let why = "(What the text of this ticket says of an epic does not count: reader may not write to the repository. A person who may can put the label `epic` on it, and takes it off first when it is on.)";
    assert_eq!(text, format!("{why}\n\n- #381\n- #382"));

    let s = server().await;
    let down = Faulty::new(site_of(&tickets));
    let down = down.on(Op::Identity(IdentityOp::Standing), Fault::Unreachable);
    synced(&s, Arc::new(down), 380).await;
    let l = s.app.lineup(MANAGED).unwrap();
    assert!(l.unknown);
    assert!(l.view.epics.contains_key(&380) && !l.view.epics.contains_key(&383));
}

/// A read that left out comments and saw no hold says nothing of one: no
/// row is kept, so it never stands for a ticket read whole. One that saw a
/// release of the hold kept before empties its row, as read at no time.
#[tokio::test]
async fn a_read_with_comments_left_out_is_not_one_without_a_hold() {
    use queue::ticket::Ticket;
    use tehas_ports::fake::{BoardOp, Fault, Faulty, Op};
    let said = |n: usize| {
        let words = (0..n).map(|i| comment("reader", &format!("word {i}")));
        words.collect::<Vec<_>>()
    };
    let kept = |s: &Server| s.store.holds(MANAGED).unwrap().remove(&398);
    let site = |v: Value| Arc::new(site_of(&[v]));
    // Its older comments cannot be read either.
    let down = |v: Value| {
        let read = Op::Board(BoardOp::WorkItem);
        Arc::new(Faulty::new(site_of(&[v])).on(read, Fault::Unreachable))
    };

    let s = server().await;
    let cut = held_398(&[], 100, None);
    assert_eq!(synced(&s, down(cut), 398).await, Ticket::NotReady);
    assert_eq!(kept(&s), None);

    let s = server().await;
    let whole = issue(398, &[], said(99));
    assert_eq!(synced(&s, site(whole), 398).await, Ticket::NotReady);
    assert!(matches!(kept(&s), Some((None, Some(at))) if at > 0));

    let s = server().await;
    let mut seen = said(100);
    seen.push(comment("jules", &hold_comment("jules", "not now", &[])));
    let seen = issue(398, &[], seen);
    assert!(is_held(&synced(&s, site(seen), 398).await));
    assert!(matches!(kept(&s), Some((Some((h, _)), Some(at))) if h.by == "jules" && at > 0));

    // The last sync that read it is from before the oldest comment read, so
    // not every comment since is seen.
    let (hold, _) = kept(&s).unwrap();
    s.store.keep_hold(MANAGED, 398, hold.as_ref(), 0).unwrap();
    let released = held_398(&[], 100, Some(json!({"login": "jules"})));
    assert_eq!(synced(&s, down(released), 398).await, Ticket::NotReady);
    assert_eq!(kept(&s), Some((None, Some(0))));
}

// --- inside the shell, on the landing site (#2098, spec 2026-12-01-ui-layer.md, section 5)

/// The landing site of [`server`], where the shell's pages are.
const LANDING: &str = "industry.example.org";
const LANDING_ORIGIN: &str = "http://industry.example.org";
const CHAT_ORIGIN: &str = "http://chat.example.org";

impl Server {
    /// A request to the landing site, with jules's session when `signed`,
    /// from the page at `origin` when given.
    async fn shell(
        &self,
        method: &str,
        path: &str,
        signed: bool,
        origin: Option<&str>,
        body: Option<Value>,
    ) -> (u16, hyper::HeaderMap, String) {
        let cookie = format!("{COOKIE}={}", self.jules);
        let mut headers = Vec::new();
        if signed {
            headers.push(("cookie", cookie.as_str()));
        }
        if let Some(o) = origin {
            headers.push(("origin", o));
        }
        self.on(LANDING, method, path, &headers, body).await
    }
}

/// Signed in, `/f/<factory>/t/<n>` is the ticket page inside the shell:
/// the shell's bar, the page as the chat site draws it, and its API on the
/// same site, which reads the view, follows the stream and takes a line
/// from the site itself.
#[tokio::test]
async fn signed_in_the_shell_serves_a_ticket_page() {
    let s = server().await;
    let (status, h, page) = s
        .shell("GET", &format!("/f/{MANAGED}/t/398"), true, None, None)
        .await;
    assert_eq!(status, 200, "{page}");
    assert!(cookies(&h).is_empty(), "{h:?}");
    for want in [
        "<title>#398 · acme-web</title>",
        "<header class=\"shell-bar\">",
        "data-factory=\"acme-web\"",
        "data-issue=\"398\"",
        "data-login=\"jules\"",
        "data-api=\"/api/acme-web/ticket/398\"",
        &format!("src=\"{TICKET_JS}\""),
        "action=\"/auth/signout\"",
    ] {
        assert!(page.contains(want), "{want}: {page}");
    }
    // The bar's entries are the landing site's own: no origin before them.
    assert!(page.contains("href=\"/factory/acme-web\""), "{page}");
    assert!(!page.contains("data-frame"), "{page}");

    let (status, _, body) = s
        .shell(
            "GET",
            &format!("/api/{MANAGED}/ticket/398"),
            true,
            None,
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        v,
        s.view(&s.jules, MANAGED, 398).await,
        "the chat site's view"
    );

    let (status, _, body) = s
        .shell(
            "POST",
            &format!("/api/{MANAGED}/ticket/398/say"),
            true,
            Some(LANDING_ORIGIN),
            Some(json!({"text": "From the shell."})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let rows = s.store.chat(MANAGED, 398, who("jules")).unwrap();
    assert!(rows.iter().any(|r| r.text == "From the shell."), "{rows:?}");

    // The labels factory's tickets open there too.
    let (status, _, page) = s
        .shell("GET", &format!("/f/{LABELS}/t/398"), true, None, None)
        .await;
    assert_eq!(status, 200, "{page}");
    assert!(
        page.contains("data-api=\"/api/acme-api/ticket/398\""),
        "{page}"
    );
}

/// Signed out, the shell's ticket page is the sign-in, which comes back to
/// it, and its API is 401: nothing of the ticket is drawn or read, and
/// nothing is written.
#[tokio::test]
async fn signed_out_the_shell_ticket_page_is_the_sign_in() {
    let s = server().await;
    let path = format!("/f/{MANAGED}/t/398");
    let (status, _, page) = s.shell("GET", &path, false, None, None).await;
    assert_eq!(status, 200, "{page}");
    assert!(
        page.contains("href=\"/auth/signin?back=%2Ff%2Facme-web%2Ft%2F398\""),
        "{page}"
    );
    assert!(
        !page.contains("data-api") && !page.contains("#398"),
        "{page}"
    );
    // A session that is not one is no session.
    let (status, _, page) = s
        .on(
            LANDING,
            "GET",
            &path,
            &[("cookie", &format!("{COOKIE}=not-a-session"))],
            None,
        )
        .await;
    assert_eq!(status, 200, "{page}");
    assert!(!page.contains("data-api"), "{page}");
    for (method, api) in [
        ("GET", "/api/acme-web/ticket/398"),
        ("GET", "/api/acme-web/ticket/398/events"),
        ("POST", "/api/acme-web/ticket/398/say"),
        ("POST", "/api/acme-web/ticket/398/act"),
    ] {
        let (status, _, body) = s
            .shell(
                method,
                api,
                false,
                Some(LANDING_ORIGIN),
                Some(json!({"text": "x", "kind": "top"})),
            )
            .await;
        assert_eq!(status, 401, "{method} {api}: {body}");
    }
    assert!(s.store.chat(MANAGED, 398, who("jules")).unwrap().is_empty());
    assert!(s.fake.writes().is_empty());
}

/// The shell's ticket page keeps every check the host site's page has
/// past the sign-in: a person's standing on the repository decides a
/// press as it does on the chat site, a session GitHub no longer takes
/// ends there too, and a press from another site, the chat's among them,
/// or from none, is refused before it is read.
#[tokio::test]
async fn without_standing_the_shell_refuses_as_the_chat_site_does() {
    let s = server().await;
    let api = format!("/api/{MANAGED}/ticket/398");
    // Only a comment: the hold is cut after its note, as on the chat site.
    let (status, _, body) = s
        .on(
            LANDING,
            "POST",
            &format!("{api}/act"),
            &[
                ("cookie", &format!("{COOKIE}={}", s.reader)),
                ("origin", LANDING_ORIGIN),
            ],
            Some(json!({"kind": "hold", "reason": "not yet"})),
        )
        .await;
    assert_eq!(status, 502, "{body}");
    let says = workshop::web::says(&tehas_ports::Outcome::Forbidden);
    assert!(body.contains(&says), "{body}");
    let writes = s.fake.writes();
    assert!(writes.iter().all(|w| w.1.remove.is_empty()), "{writes:?}");
    // A token GitHub no longer takes: 401, and the session is gone.
    let s = server().await;
    let ghost = format!("{COOKIE}={}", s.ghost);
    let row = s.say(&s.ghost, 398, "Noted.").await["chat"][0]["id"].clone();
    s.ghost_out();
    let (status, _, body) = s
        .on(
            LANDING,
            "POST",
            &format!("{api}/act"),
            &[("cookie", &ghost), ("origin", LANDING_ORIGIN)],
            Some(json!({"kind": "log", "row": row})),
        )
        .await;
    assert_eq!(status, 401, "{body}");
    let (status, _, page) = s
        .on(
            LANDING,
            "GET",
            &format!("/f/{MANAGED}/t/398"),
            &[("cookie", &ghost)],
            None,
        )
        .await;
    assert_eq!(status, 200, "{page}");
    assert!(!page.contains("data-api"), "the sign-in again: {page}");
    // A press from another site, or with no Origin at all.
    for origin in [
        Some(CHAT_ORIGIN),
        Some(HOST_ORIGIN),
        Some("http://industry.example.org.evil.example"),
        None,
    ] {
        let (status, _, body) = s
            .shell(
                "POST",
                &format!("{api}/say"),
                true,
                origin,
                Some(json!({"text": "From elsewhere."})),
            )
            .await;
        assert_eq!(status, 403, "{origin:?}: {body}");
    }
    let rows = s.store.chat(MANAGED, 398, who("jules")).unwrap();
    assert!(rows.iter().all(|r| r.text != "From elsewhere."), "{rows:?}");
}

/// The factory's name in the address is a factory of `[workshop]` with
/// ticket pages, as the raw path spells it: anything else is not found,
/// and a path that climbs or hides a slash is refused before it routes.
#[tokio::test]
async fn the_shell_ticket_page_takes_only_a_factory_with_ticket_pages() {
    let s = server().await;
    for (path, want) in [
        ("/f/acme-other/t/398", 404),
        ("/f/ACME-WEB/t/398", 404),
        ("/f/acme%2Dweb/t/398", 404),
        ("/f/api/t/398", 404),
        ("/f/chat/t/398", 404),
        ("/f//t/398", 404),
        ("/f/acme-web/x/398", 404),
        ("/f/acme-web/ticket/398", 404),
        ("/f/acme-web", 404),
        ("/f/acme-web/t/398/x", 404),
        ("/f/acme-web/../t/398", 400),
        ("/f/acme-web%2Ft/398", 400),
        ("/f/%2e%2e/t/398", 400),
        ("/api/acme-other/ticket/398", 404),
    ] {
        let (status, _, body) = s.shell("GET", path, true, None, None).await;
        assert_eq!(status, want, "{path}: {body}");
        assert!(!body.contains("data-api"), "{path}: {body}");
    }
    // Another method than GET is no page.
    for method in ["POST", "PUT", "DELETE"] {
        let (status, _, body) = s
            .shell(
                method,
                "/f/acme-web/t/398",
                true,
                Some(LANDING_ORIGIN),
                None,
            )
            .await;
        assert_eq!(status, 404, "{method}: {body}");
    }
}

/// The number in the address is an issue's, digits from 1 to the most an
/// issue may have: anything else is a 400 that names no ticket, and the
/// trailing slash is no number at all.
#[tokio::test]
async fn the_shell_ticket_page_takes_only_an_issue_number() {
    let s = server().await;
    for n in [
        "0",
        "abc",
        "-1",
        "+1",
        "1e3",
        "1000000000",
        "%34%32",
        "398x",
    ] {
        let path = format!("/f/{MANAGED}/t/{n}");
        let (status, _, body) = s.shell("GET", &path, true, None, None).await;
        assert_eq!(status, 400, "{path}: {body}");
        assert!(body.contains("the issue number is not a number"), "{body}");
    }
    let (status, _, _) = s
        .shell("GET", &format!("/f/{MANAGED}/t/"), true, None, None)
        .await;
    assert_eq!(status, 404);
    // A number with no ticket draws the page, whose read says not found.
    let (status, _, body) = s
        .shell(
            "GET",
            &format!("/api/{MANAGED}/ticket/97"),
            true,
            None,
            None,
        )
        .await;
    assert_eq!(status, 404, "{body}");
}

/// The factory site's old address keeps answering: a 303 to the ticket's
/// page in the shell, its whole target from the settings (the landing
/// origin), the factory the site is and the checked number, whatever the
/// request carried, and never a cookie. A number that is no issue's, or a
/// factory with no ticket pages, leads nowhere.
#[tokio::test]
async fn the_old_ticket_address_leads_into_the_shell_and_nowhere_else() {
    let s = server().await;
    for (host, path) in [
        ("acme-web.example.org", "/host/ticket/398"),
        ("acme-web.example.org:8443", "/host/ticket/398"),
        ("ACME-WEB.example.org", "/host/ticket/398"),
        ("acme-web.evil.example", "/host/ticket/398"),
        (
            "acme-web.example.org",
            "/host/ticket/398?back=//evil.example",
        ),
    ] {
        let (status, h, body) = s
            .on(
                host,
                "GET",
                path,
                &[("origin", "https://evil.example")],
                None,
            )
            .await;
        assert_eq!(status, 303, "{host} {path}: {body}");
        assert_eq!(
            h["location"].to_str().unwrap(),
            format!("{LANDING_ORIGIN}/f/acme-web/t/398"),
            "{host} {path}"
        );
        assert!(cookies(&h).is_empty(), "{host} {path}");
    }
    for path in [
        "/host/ticket/0",
        "/host/ticket/0398",
        "/host/ticket/abc",
        "/host/ticket/1000000000",
        "/host/ticket/%2F%2Fevil.example",
        "/host/ticket/%34%32",
        "/host/ticket/",
    ] {
        let (status, h, body) = s.on("acme-web.example.org", "GET", path, &[], None).await;
        assert!(status == 404 || status == 400, "{path}: {status} {body}");
        assert!(h.get("location").is_none(), "{path}");
    }
    // The labels factory leads into the shell as well; a host that names
    // no factory has no site at all.
    let (status, h, _) = s
        .on("acme-api.example.org", "GET", "/host/ticket/7", &[], None)
        .await;
    assert_eq!(status, 303);
    assert_eq!(
        h["location"].to_str().unwrap(),
        format!("{LANDING_ORIGIN}/f/acme-api/t/7")
    );
    let (status, _, _) = s
        .on("acme-other.example.org", "GET", "/host/ticket/7", &[], None)
        .await;
    assert_eq!(status, 404);
    // The chat's queue links there too, through /api/factories.
    let (status, body) = s.ask("GET", "/api/factories", Some(&s.jules), None).await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    let web = v
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == MANAGED)
        .unwrap();
    assert_eq!(web["tickets"], format!("{LANDING_ORIGIN}/f/acme-web/t/"));
}

/// The milestones and the Releases view the dashboard frames link an issue
/// straight to its page in the shell, `/f/<factory>/t/<n>` on the landing
/// site, and not to the factory site's old address, which only redirects
/// there (#2098).
#[tokio::test]
async fn the_milestones_and_the_releases_link_a_ticket_into_the_shell() {
    let s = server().await;
    s.app.keep_milestones(
        vec![workshop_sync::milestones::Setup {
            factory: MANAGED.to_owned(),
            repo: "acme/acme-web".to_owned(),
            release: None,
            mode: settings::Milestones::Industry,
            control: None,
            allowed: Default::default(),
        }],
        Default::default(),
    );
    let tickets = format!("data-tickets=\"{LANDING_ORIGIN}/f/acme-web/t/\"");
    let (status, _, page) = s
        .shell("GET", "/factory/acme-web/milestones", true, None, None)
        .await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains(&tickets), "{page}");
    assert!(!page.contains("/host/ticket"), "{page}");
    // The Releases view follows its repository now (#2943, the owner's
    // ruling): a reader of the private one sees it, with the same links.
    let (status, _, page) = s
        .shell("GET", "/factory/acme-web/releases", true, None, None)
        .await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains(&tickets), "{page}");
    assert!(!page.contains("/host/ticket"), "{page}");
    // The script puts the number after that address, and has no other.
    let js = include_str!("../../assets/milestones.js");
    assert!(js.contains("? tickets + n"), "{js}");
    assert!(!js.contains("/host/"), "{js}");
}

// --- a message on a ticket asks for the person's standing --------------------

/// An image reader that counts what it was given.
struct Looks(Arc<std::sync::atomic::AtomicU32>);

impl workshop::See for Looks {
    fn see<'a>(&'a self, _: &'a str, _: &'a [u8]) -> Fut<'a, String> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async { Ok("words".to_owned()) })
    }
}

/// Both factories, each with its repository.
fn both_known() -> workshop_sync::Known {
    workshop_sync::Known {
        factories: [MANAGED.to_owned(), LABELS.to_owned()].into(),
        repos: BTreeMap::from([
            (MANAGED.to_owned(), "acme/acme-web".to_owned()),
            (LABELS.to_owned(), "acme/acme-api".to_owned()),
        ]),
        endpoints: Vec::new(),
    }
}

/// A server with host sites, and what a message there may leave behind.
struct Standing {
    s: Server,
    model: Arc<Script>,
    looks: Arc<std::sync::atomic::AtomicU32>,
}

/// GitHub hides a repository from one who may not read it.
const SHUT: tehas_ports::Outcome = tehas_ports::Outcome::NotFound;
const SILENT: tehas_ports::Outcome = tehas_ports::Outcome::Unavailable {
    why: tehas_ports::Passing::Timeout,
    sent: tehas_ports::Sent::Maybe,
};

/// The repository private or public. Of a private one the code host tells
/// the teammate nothing, and gives jules no answer; the reader may read it.
async fn standing_server(private: bool) -> Standing {
    let model = Script::new((0..8).map(|_| says("Read.")).collect());
    let s = server_read(
        Some((model.clone(), status())),
        "https://industry.example.org",
        true,
        Some(true),
        "jules",
        private,
    )
    .await;
    let looks = Arc::default();
    s.app.keep_images(workshop::Images {
        vision: None,
        ocr: Box::new(Looks(Arc::clone(&looks))),
    });
    if private {
        s.fake.site.tell("teammate", Some(SHUT));
        s.fake.site.tell("jules", Some(SILENT));
    }
    Standing { s, model, looks }
}

impl Standing {
    /// What a message on ticket `n` left: the reads of the ticket, the rows
    /// of the person's chat, the turns of the assistant and the images read.
    fn left(&self, n: u64, login: &str) -> (u32, usize, usize, u32) {
        (
            self.s.fake.reads(n),
            self.s.store.chat(MANAGED, n, who(login)).unwrap().len(),
            self.model.seen.lock().unwrap().len(),
            self.looks.load(std::sync::atomic::Ordering::SeqCst),
        )
    }
}

/// The three sites a ticket is served on: the site's host, its origin and
/// the path of the ticket's API there.
fn homes(n: u64) -> [(&'static str, &'static str, String); 3] {
    [
        (
            CHAT,
            "https://chat.example.org",
            format!("/api/{MANAGED}/ticket/{n}"),
        ),
        (
            LANDING,
            "https://industry.example.org",
            format!("/api/{MANAGED}/ticket/{n}"),
        ),
        (HOST, HOST_ORIGIN, format!("/api/ticket/{n}")),
    ]
}

/// The cookie `session` has on `host`: the host site's by its hand-off.
async fn cookie_on(s: &Server, host: &str, session: &str) -> String {
    match host {
        HOST => jar(&[host_session(s, session).await]),
        _ => format!("{HOST_COOKIE}={session}"),
    }
}

/// The status line and the body `s` answers a POST whose head names a body
/// of which nothing is sent; None when it waits for that body.
async fn head_alone(
    s: &Server,
    host: &str,
    path: &str,
    cookie: &str,
    origin: &str,
) -> Option<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: {host}\r\ncookie: {cookie}\r\norigin: {origin}\r\n\
         content-length: 64\r\n\r\n"
    );
    c.write_all(head.as_bytes()).await.unwrap();
    let mut buf = vec![0; 4096];
    let n = tokio::time::timeout(Duration::from_secs(2), c.read(&mut buf))
        .await
        .ok()?
        .unwrap();
    Some(String::from_utf8_lossy(&buf[..n]).into_owned())
}

/// A message on a ticket of a private repository is answered as the ticket
/// itself is for the same person, on each site: one who may not read it, and
/// one whose standing the code host does not say, get the answer of the GET,
/// before the body is read; the ticket is not read, nothing is kept, the
/// assistant is not woken and no file is read. One who may read it is
/// answered with the ticket's page.
#[tokio::test]
async fn a_message_on_a_ticket_asks_for_the_persons_standing() {
    let p = standing_server(true).await;
    let s = &p.s;
    let message = json!({
        "text": "Noted.",
        "files": [file("shot.png", b"\x89PNG\r\n\x1a\nrest")],
    });
    let mut wrong: Vec<String> = Vec::new();
    for (login, session, want) in [
        ("teammate", &s.mate, 403),
        ("jules", &s.jules, 502),
        ("reader", &s.reader, 200),
    ] {
        for (i, (host, origin, _)) in homes(0).into_iter().enumerate() {
            // A ticket of its own on each site, so no read stands for another.
            let n = [398, 399, 423][i];
            let api = &homes(n)[i].2;
            let cookie = cookie_on(s, host, session).await;
            let headers = [("cookie", cookie.as_str()), ("origin", origin)];
            let who = format!("{login} on {host}");
            let before = p.left(n, login);
            let got = s.on(host, "GET", api, &headers, None).await;
            assert_eq!(got.0, want, "GET, {who}: {}", got.2);
            let say = format!("{api}/say");
            if want != 200 {
                assert_eq!(p.left(n, login), before, "GET, {who}");
                match head_alone(s, host, &say, &cookie, origin).await {
                    Some(a) if a.starts_with(&format!("HTTP/1.1 {want} ")) => {}
                    a => wrong.push(format!("{who}: the head alone is answered {a:?}")),
                }
            }
            let said = s
                .on(host, "POST", &say, &headers, Some(message.clone()))
                .await;
            // Time for a turn of the assistant that was woken to show.
            tokio::time::sleep(Duration::from_millis(200)).await;
            let after = p.left(n, login);
            if want == 200 {
                assert_eq!(said.0, 200, "{who}: {}", said.2);
                assert!(after.1 >= 2, "{who}: the file and the message are kept");
                continue;
            }
            if (said.0, &said.2) != (got.0, &got.2) {
                wrong.push(format!(
                    "{who}: the message is answered {} {}, the ticket {} {}",
                    said.0, said.2, got.0, got.2
                ));
            }
            if after != before {
                wrong.push(format!(
                    "{who}: reads, rows, turns, images {before:?} became {after:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A public repository's ticket takes a message of any account, as before.
#[tokio::test]
async fn a_message_on_a_public_ticket_is_anyones_who_signed_in() {
    let p = standing_server(false).await;
    // The host's ticket page is open to all once its repository is known,
    // so the hand-off that signs in there comes before.
    p.s.app.set_known(Default::default());
    let host = cookie_on(&p.s, HOST, &p.s.mate).await;
    p.s.app.set_known(both_known());
    for (i, (at, origin, _)) in homes(0).into_iter().enumerate() {
        let n = [398, 399, 423][i];
        let say = format!("{}/say", homes(n)[i].2);
        let cookie = match at {
            HOST => host.clone(),
            _ => cookie_on(&p.s, at, &p.s.mate).await,
        };
        let headers = [("cookie", cookie.as_str()), ("origin", origin)];
        let body = json!({"text": "Noted."});
        let said = p.s.on(at, "POST", &say, &headers, Some(body)).await;
        assert_eq!(said.0, 200, "{at}: {}", said.2);
    }
}

/// While the code host does not tell of a person, their presses on a public
/// factory are answered as its page is for them, signed in.
#[tokio::test]
async fn a_press_on_a_public_factory_is_refused_while_its_page_is() {
    let p = standing_server(false).await;
    let s = &p.s;
    with_milestones(s);
    s.fake.site.tell("jules", Some(SILENT));
    let cookie = format!("{HOST_COOKIE}={}", s.jules);
    let headers = [
        ("cookie", cookie.as_str()),
        ("origin", "https://industry.example.org"),
    ];
    let ticket = format!("/api/{MANAGED}/ticket/398");
    let page = s.on(LANDING, "GET", &ticket, &headers, None).await;
    assert_eq!(page.0, 502, "{}", page.2);
    for (press, body) in [
        (format!("{ticket}/say"), json!({"text": "Noted."})),
        (format!("{ticket}/act"), json!({"kind": "top"})),
        (
            format!("/factory/{MANAGED}/milestones"),
            json!({"action": "patch"}),
        ),
    ] {
        let got = s.on(LANDING, "POST", &press, &headers, Some(body)).await;
        assert_eq!((got.0, &got.2), (page.0, &page.2), "{press}");
    }
    assert!(s.store.chat(MANAGED, 398, who("jules")).unwrap().is_empty());
}

// --- the door of a press (`App::press_gate`) ----------------------------------

/// The presses the door stands before beside a message, by the site they
/// are made on: the host, its origin, the page's own GET and the press.
fn doors(n: u64) -> Vec<(&'static str, &'static str, String, String)> {
    let mut all: Vec<_> = homes(n)
        .into_iter()
        .map(|(h, o, api)| (h, o, api.clone(), format!("{api}/act")))
        .collect();
    all.push((
        LANDING,
        "https://industry.example.org",
        format!("/factory/{MANAGED}/milestones.json"),
        format!("/factory/{MANAGED}/milestones"),
    ));
    all
}

/// The milestones of the managed factory, industry's to keep, on the site
/// the tickets are read from.
fn with_milestones(s: &Server) {
    s.app.keep_milestones(
        vec![workshop_sync::milestones::Setup {
            factory: MANAGED.to_owned(),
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
            MANAGED.to_owned(),
            workshop_sync::milestones::Sites {
                queue: workshop_sync::open_work::QueueSite::new(s.fake.site.site()),
                person: Some(s.fake.site.site()),
            },
        )]),
    );
}

/// Presses of these pages, each kind of them, and a body that is none.
fn presses() -> Vec<Value> {
    vec![
        json!({"kind": "top"}),
        json!({"kind": "hold", "reason": "not yet"}),
        json!({"kind": "close", "reason": "completed"}),
        json!({"kind": "log", "row": 1}),
        json!({"issue": 398, "choice": "retry", "by": "jules"}),
        json!({"action": "patch"}),
        json!({"action": "pull", "epic": 405, "into": "next"}),
        json!({"action": "drop", "milestone": 1}),
        json!("no press"),
    ]
}

/// A press by one who may not read the repository, and by one the code host
/// does not tell of, is answered as the page is for them, whatever is
/// pressed and whether the ticket is there or not, before the body is read.
/// Nothing is asked of GitHub as the App, no pass is woken, and the work
/// order stays. One who may read presses as before.
#[tokio::test]
async fn a_press_is_refused_as_its_page_is() {
    let p = standing_server(true).await;
    let s = &p.s;
    with_milestones(s);
    let wanted = s.app.milestones_wanted(MANAGED).unwrap();
    let order = s.store.order(MANAGED).unwrap();
    let ours = |s: &Server| {
        [
            tehas_ports::Actor::Ours(tehas_ports::Scope::Read),
            workshop_sync::open_work::QUEUE_ACTOR,
        ]
        .map(|a| s.fake.world().sent_by(&a))
    };
    let mut wrong: Vec<String> = Vec::new();
    for (login, session, want) in [("teammate", &s.mate, 403), ("jules", &s.jules, 502)] {
        // #777 is no ticket.
        for n in [398, 777] {
            for (host, origin, page, press) in doors(n) {
                let cookie = cookie_on(s, host, session).await;
                let headers = [("cookie", cookie.as_str()), ("origin", origin)];
                let who = format!("{login}, {host}{press}");
                let (status, _, says) = s.on(host, "GET", &page, &headers, None).await;
                assert_eq!(status, want, "{who}: {says}");
                let before = (s.fake.reads(n), ours(s));
                match head_alone(s, host, &press, &cookie, origin).await {
                    Some(a) if a.starts_with(&format!("HTTP/1.1 {want} ")) => {}
                    a => wrong.push(format!("{who}: the head alone is answered {a:?}")),
                }
                for body in presses() {
                    let sent = Some(body.clone());
                    let got = s.on(host, "POST", &press, &headers, sent).await;
                    if (got.0, &got.2) != (status, &says) {
                        wrong.push(format!("{who} {body}: {} {}", got.0, got.2));
                    }
                }
                let after = (s.fake.reads(n), ours(s));
                if after != before {
                    wrong.push(format!("{who}: read {before:?} became {after:?}"));
                }
            }
        }
    }
    let woken = tokio::time::timeout(Duration::from_millis(50), wanted.notified());
    if woken.await.is_ok() {
        wrong.push("the milestones pass was woken".to_owned());
    }
    if s.store.order(MANAGED).unwrap() != order {
        wrong.push("the work order moved".to_owned());
    }
    if !s.fake.answers.lock().unwrap().is_empty() {
        wrong.push("the factory was sent an answer".to_owned());
    }
    for w in s.fake.writes() {
        wrong.push(format!("written: {w:?}"));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let cookie = format!("{HOST_COOKIE}={}", s.reader);
    let headers = [
        ("cookie", cookie.as_str()),
        ("origin", "https://industry.example.org"),
    ];
    for (press, body) in [
        (
            format!("/api/{MANAGED}/ticket/400/act"),
            json!({"kind": "top"}),
        ),
        (
            format!("/factory/{MANAGED}/milestones"),
            json!({"action": "patch"}),
        ),
    ] {
        let got = s.on(LANDING, "POST", &press, &headers, Some(body)).await;
        assert_eq!(got.0, 409, "{press}: {}", got.2);
    }
}

/// The list of the managed factory's people names `names` from now on.
fn labellers(s: &Server, names: &str) {
    let d = dir();
    let instance = d.path().join("instance.env");
    std::fs::write(&instance, format!("TEHAS_ALLOWED_LABELERS=\"{names}\"\n")).unwrap();
    s.app.read_labellers(&[workshop::web::Chatless {
        setup: workshop_sync::ticket_chat::Setup {
            factory: MANAGED.into(),
            repo: String::new(),
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        },
        instance,
    }]);
}

/// A factory whose repository the workshop does not know takes a press of
/// the people on its own list, as its page answers them. To everybody else
/// it is answered as one that is not there.
#[tokio::test]
async fn a_factory_with_no_known_repository_takes_the_presses_of_its_own_list() {
    let p = standing_server(false).await;
    let s = &p.s;
    with_milestones(s);
    s.app.set_known(workshop_sync::Known {
        factories: [MANAGED.to_owned()].into(),
        ..Default::default()
    });
    let presses = [
        ("/api/F/ticket/398/say", json!({"text": "Noted."}), 200),
        ("/api/F/ticket/398/act", json!({"kind": "top"}), 200),
        // The door let it through: this project makes its own releases.
        ("/factory/F/milestones", json!({"action": "patch"}), 409),
    ];
    let press = async |session: &str, f: &str, i: usize| {
        let cookie = format!("{HOST_COOKIE}={session}");
        let headers = [
            ("cookie", cookie.as_str()),
            ("origin", "https://industry.example.org"),
        ];
        let path = presses[i].0.replace("/F/", &format!("/{f}/"));
        let body = Some(presses[i].1.clone());
        let (status, _, says) = s.on(LANDING, "POST", &path, &headers, body).await;
        (status, says)
    };
    let refused = async |session: &str, why: &str| {
        for (i, p) in presses.iter().enumerate() {
            let here = press(session, MANAGED, i).await;
            assert_eq!(here.0, 404, "{why}, {}: {}", p.0, here.1);
            assert_eq!(here, press(session, "acme-none", i).await, "{why}, {}", p.0);
        }
    };
    refused(&s.jules, "no list").await;
    labellers(s, "");
    refused(&s.jules, "a list of nobody").await;
    labellers(s, "mona JuleS");
    refused(&s.mate, "not on the list").await;
    assert_eq!(s.fake.reads(398), 0);
    assert!(s.store.chat(MANAGED, 398, who("jules")).unwrap().is_empty());
    let mut wrong = Vec::new();
    for (i, (path, _, want)) in presses.iter().enumerate() {
        let got = press(&s.jules, MANAGED, i).await;
        if got.0 != *want {
            wrong.push(format!("{path}: {} {}", got.0, got.1));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    labellers(s, "mona");
    refused(&s.jules, "taken off the list").await;
}

/// The status of each answer to `bytes`, sent as they are on one connection
/// whose last request asks to close it.
async fn statuses_of(s: &Server, bytes: &str) -> Vec<u16> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    c.write_all(bytes.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(10), c.read_to_end(&mut out)).await;
    read.expect("the connection closes").unwrap();
    let out = String::from_utf8_lossy(&out).into_owned();
    let heads = out.split("HTTP/1.1 ").skip(1);
    heads.map(|h| h[..3].parse().unwrap()).collect()
}

/// A message as raw bytes, by `session` on the chat's site.
fn raw_say(method: &str, path: &str, more: &str, session: &str) -> String {
    let body = json!({"text": "Noted."}).to_string();
    format!(
        "{method} {path} HTTP/1.1\r\nhost: {CHAT}\r\n{more}cookie: {HOST_COOKIE}={session}\r\n\
         origin: https://chat.example.org\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// Another method, a doubled slash or a second host is no way to a press: a
/// person who may not read has none taken, and nothing is left of it.
#[tokio::test]
async fn an_odd_request_is_no_press() {
    let p = standing_server(true).await;
    let say = format!("/api/{MANAGED}/ticket/398/say");
    let doubled = [say.replace("/say", "//say"), format!("/{say}")];
    let close = "connection: close\r\n";
    let second = format!("{close}host: {LANDING}\r\n");
    for (method, path, more) in [
        ("PUT", &say, close),
        ("PATCH", &say, close),
        ("OPTIONS", &say, close),
        ("POST", &doubled[0], close),
        ("POST", &doubled[1], close),
        ("POST", &say, &second),
    ] {
        let got = statuses_of(&p.s, &raw_say(method, path, more, &p.s.mate)).await;
        assert!(
            matches!(got[..], [400..=499]),
            "{method} {path} {more}: {got:?}"
        );
    }
    assert_eq!(p.left(398, "teammate"), (0, 0, 0, 0));
}

/// Two people on one connection are each asked for: the first may read, and
/// the second is refused.
#[tokio::test]
async fn each_press_on_one_connection_asks_for_its_own_person() {
    let p = standing_server(true).await;
    let say = format!("/api/{MANAGED}/ticket/398/say");
    let both = raw_say("POST", &say, "", &p.s.reader)
        + &raw_say("POST", &say, "connection: close\r\n", &p.s.mate);
    assert_eq!(statuses_of(&p.s, &both).await, [200, 403]);
    assert_eq!(p.left(398, "teammate").1, 0);
}
