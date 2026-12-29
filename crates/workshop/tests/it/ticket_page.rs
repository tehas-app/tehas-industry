//! The ticket page (spec `docs/specs/2026-11-05-ticket-state.md`, "The
//! ticket page"): its view, its stream and its presses, asked as the Interface's
//! program asks them, on the program's socket, with GitHub stood in for. The
//! page itself is the Interface's.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use queue::ticket::Source;
use queue::{Epic, Pin, State, View};
use serde_json::{Value, json};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::pages;
use workshop::web::{self, App};
use workshop::{Moment, TICKET_JS};
use workshop_auth::{Auth, COOKIE, HOST_COOKIE, Person, Sites};
use workshop_sessions::Sink;
use workshop_sync::{By, Floor, GatePlace as Place, Places};

use crate::doors::{Doors, send};
use crate::ports_fake;
use crate::support::{Quiet, item, page_file, person, seconds};
use workshop_sync::ticket_chat::{self, Fut, Setup};
use workshop_sync::{ChatKind, ChatRow, HistoryRow, Store, Whose};

const MANAGED: &str = "acme-web";
const LABELS: &str = "acme-api";
const CHAT: &str = "chat.example.org";

fn dir() -> TestDir {
    TestDir::new("workshop-ticket")
}

pub(crate) fn comment(who: &str, body: &str) -> Value {
    json!({
        "createdAt": "2026-11-04T09:00:00Z",
        "author": {"login": who},
        "editor": null,
        "body": body,
    })
}

pub(crate) fn issue(n: u64, labels: &[&str], comments: Vec<Value>) -> Value {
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
    /// What it prints once an answer was taken, where that is something else.
    then_asks: Mutex<Option<&'static str>>,
    /// The `planning` of the factory's `tehas status --json`: none of its
    /// own turns unless a test sets another shape, null among them for
    /// turns that did not read.
    planning: Mutex<Value>,
    /// How long the factory's status takes, its history, and its next question.
    slow: Mutex<[Duration; 3]>,
    /// How often its status was asked.
    statuses: std::sync::atomic::AtomicU32,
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
pub(crate) const QUESTION_PLAN: &str =
    include_str!("../../../../vendor/tehas/api/question.plan.json");
pub(crate) const QUESTION_PARK: &str =
    include_str!("../../../../vendor/tehas/api/question.sample.json");

impl Default for Fake {
    fn default() -> Self {
        let world = tehas_ports::fake::World::new();
        // GitHub's clock is ours, as a press's time is read against it.
        world.set_now(tehas_ports::At::new(seconds()));
        // The people signed in: jules may set marks, the teammate too, and
        // a reader may only comment. `ghost` is signed in to the workshop,
        // and GitHub no longer takes their token: the World holds no key.
        for (login, standing) in [
            ("jules", tehas_ports::Standing::Write),
            ("teammate", tehas_ports::Standing::Write),
            ("reader", tehas_ports::Standing::Read),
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
            then_asks: Mutex::default(),
            planning: Mutex::new(json!([])),
            slow: Mutex::default(),
            statuses: Default::default(),
        }
    }
}

impl Fake {
    /// `person` is known to the World by the key of their own sign-in.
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
    fn status<'a>(&'a self, factory: &'a str, _: Place) -> Fut<'a, factory_api::Status> {
        let asked = &self.0.statuses;
        asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let slow = self.0.slow.lock().unwrap()[0];
        Box::pin(async move {
            tokio::time::sleep(slow).await;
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

    fn history<'a>(&'a self, _: &'a str, n: u64, _: Place) -> Fut<'a, factory_api::History> {
        let slow = self.0.slow.lock().unwrap()[1];
        Box::pin(async move {
            tokio::time::sleep(slow).await;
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
        _: Place,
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
        _: Place,
    ) -> Fut<'a, factory_api::factory::QuestionOutcome> {
        self.0.questions.lock().unwrap().push(n);
        let printed = self.0.asks.lock().unwrap().unwrap_or(QUESTION_PLAN);
        let slow = std::mem::take(&mut self.0.slow.lock().unwrap()[2]);
        Box::pin(async move {
            tokio::time::sleep(slow).await;
            let out = factory_api::factory::Output {
                // tehas ends with 3, and prints nothing, when none waits.
                status: Some(if printed.is_empty() { 3 } else { 0 }),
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
        _: Place,
    ) -> workshop_sync::Answering<'a> {
        self.0.answers.lock().unwrap().push(ask.clone());
        if let Some(then) = self.0.then_asks.lock().unwrap().take() {
            *self.0.asks.lock().unwrap() = Some(then);
        }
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
    doors: Doors,
    store: Arc<Store>,
    fake: Arc<Fake>,
    /// The places of what is asked of the factories.
    places: Arc<Places>,
    /// The handles of who is signed in.
    jules: String,
    mate: String,
    /// Signed in, and may only comment on GitHub.
    reader: String,
    /// Signed in, with a token GitHub no longer takes.
    ghost: String,
    /// The key the ghost's sign-in holds, for what the World was sent.
    ghost_key: String,
}

/// Tells the workshop the repositories of both factories, which its people
/// may read.
fn know_repos(app: &App) {
    let repos = [(MANAGED, "acme/acme-web"), (LABELS, "acme/acme-api")];
    let repos = repos.map(|(f, r)| (f.to_owned(), r.to_owned()));
    app.set_known(workshop_sync::Known {
        factories: repos.iter().map(|(f, _)| f.clone()).collect(),
        repos: repos.into(),
        endpoints: Vec::new(),
    });
}

async fn server() -> Server {
    server_on("http://industry.example.org", false).await
}

/// The server with the landing site at `landing`, and host sites when
/// `host_sites`.
async fn server_on(landing: &str, host_sites: bool) -> Server {
    server_read(landing, host_sites, Some(true), "jules", true).await
}

/// [`server_on`], with the factory's features read as `answer` says:
/// whether they list `answer`, or None for a sync that has not read them;
/// and jules written in `TEHAS_ALLOWED_LABELERS` as `labeller`. The workshop
/// knows both factories' repositories, `private` or not, and every person
/// here may read them.
async fn server_read(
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
    let jules = person("jules", "tok-jules");
    // Each has an account of their own: a refusal of a token ends each sign-in
    // of its account.
    let ghost = person("ghost", "tok-ghost");
    let mate = person("teammate", "tok-mate");
    let reader = person("reader", "tok-reader");
    app.sign_in_with(auth.clone());
    let fake = Arc::new(Fake::default());
    // The World knows each by the key of their own sign-in. `ghost` is
    // signed in to the workshop, and GitHub no longer takes their token:
    // the World holds no key of theirs.
    for p in [&jules, &mate, &reader] {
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
    let places = Arc::<Places>::default();
    app.keep_floor(Arc::new(Floors(fake.clone())), Arc::clone(&places));
    // A tehas 2.0 factory, as the sync reads its features.
    if let Some(has) = answer {
        app.board().answer_read(MANAGED, has);
    }
    let ghost_key = ghost.key().to_owned();
    let doors = Doors::of(&app, d.path());
    let [jules, mate, reader, ghost] = [jules, mate, reader, ghost].map(|p| doors.handle(p));
    Server {
        _dir: d,
        app,
        auth,
        doors,
        store,
        fake,
        places,
        jules,
        mate,
        reader,
        ghost,
        ghost_key,
    }
}

impl Server {
    /// Every row of the store's `ticket_chat` as it lies there: whose, of
    /// what kind and its text.
    fn kept(&self) -> Vec<[String; 3]> {
        let db = rusqlite::Connection::open(self._dir.path().join("chat.db")).unwrap();
        let mut rows = db
            .prepare("SELECT login, kind, text FROM ticket_chat ORDER BY id")
            .unwrap();
        let rows = rows.query_map([], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]));
        rows.unwrap().map(Result::unwrap).collect()
    }

    /// The answer to a call of the program, for the sign-in of the handle `who`.
    async fn ask(
        &self,
        method: &str,
        path: &str,
        who: Option<&str>,
        body: Option<Value>,
    ) -> (u16, String) {
        // The milestones are at the landing site.
        let host = match path.starts_with("/factory/") {
            true => LANDING,
            false => CHAT,
        };
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let ask = (method, host, path);
        let got = self.doors.ask(ask, who, &[], &body).await;
        let body = String::from_utf8_lossy(&got.body).into_owned();
        (got.status, body)
    }

    async fn view(&self, handle: &str, f: &str, n: u64) -> Value {
        let (status, body) = self
            .ask("GET", &format!("/api/{f}/ticket/{n}"), Some(handle), None)
            .await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    async fn act(
        &self,
        handle: &str,
        f: &str,
        n: impl std::fmt::Display,
        press: Value,
    ) -> (u16, Value) {
        let (status, body) = self
            .ask(
                "POST",
                &format!("/api/{f}/ticket/{n}/act"),
                Some(handle),
                Some(press),
            )
            .await;
        (status, serde_json::from_str(&body).unwrap_or(Value::Null))
    }

    async fn stream(&self, handle: &str, n: u64) -> Stream {
        let path = format!("/api/{MANAGED}/ticket/{n}/events");
        let ask = ("GET", CHAT, path.as_str());
        let none = Full::new(Bytes::new());
        let resp = self.doors.open(ask, Some(handle), &[], none).await;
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
            let frame = tokio::time::timeout(Duration::from_secs(20), self.body.frame())
                .await
                .expect("an event within twenty seconds")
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
    let rows = s.store.presses(MANAGED, 398).unwrap();
    let press = rows.iter().find(|r| r.kind == ChatKind::Press).unwrap();
    assert!(press.text.ends_with("(cut short)"), "{}", press.text);
    assert!(press.logged.as_deref().is_some_and(|l| !l.is_empty()));
    assert_eq!(s.store.pending(MANAGED, 398).unwrap(), None);
}

/// A token GitHub no longer takes ends the person's sign-ins once: the
/// press answers 401, the sign-in is gone, and the next press reaches no
/// site at all.
#[tokio::test]
async fn a_signed_out_press_ends_the_sessions_once() {
    let s = server().await;
    let ghost = tehas_ports::Actor::Person(tehas_ports::PersonKey::new(s.ghost_key.clone()));
    let press = json!({"kind": "log", "text": "Noted."});
    let is_in = || {
        let ghost = s.app.people().person(&s.ghost, Moment::now());
        ghost.is_some()
    };
    assert!(is_in());
    let (status, why) = s.act(&s.ghost, MANAGED, 398, press.clone()).await;
    assert_eq!(status, 401, "{why}");
    assert!(!is_in(), "the sign-in ended");
    let says = why["title"].as_str().unwrap();
    assert!(says.ends_with("Sign in again."), "{says}");
    let sent = s.fake.world().sent_by(&ghost);
    let (status, _) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/398"),
            Some(&s.ghost),
            None,
        )
        .await;
    assert_eq!(status, 401, "the sign-in ended");
    let (status, _) = s.act(&s.ghost, MANAGED, 398, press.clone()).await;
    assert_eq!(status, 401);
    assert_eq!(s.fake.world().sent_by(&ghost), sent, "nothing sent again");
    assert!(s.fake.writes().is_empty());
}

/// "To the top" of a person whose sign-in the tracker no longer takes moves
/// nothing: the note comes first, so the press wrote nothing and says so.
#[tokio::test]
async fn to_the_top_with_a_sign_in_that_ended_leaves_the_order() {
    let s = server_read(
        "http://industry.example.org",
        false,
        Some(true),
        "ghost",
        true,
    )
    .await;
    let order = s.store.order(MANAGED).unwrap();
    let top = json!({"kind": "top"});
    // That they may read the repository is known from before.
    let world = s.fake.world().clone();
    let _ = world
        .with_account(
            "ghost",
            tehas_ports::AccountKind::Person,
            tehas_ports::Standing::Write,
        )
        .person(&s.ghost_key, "ghost");
    s.view(&s.ghost, MANAGED, 398).await;
    let key = tehas_ports::PersonKey::new(s.ghost_key.clone());
    s.fake.world().sign_out(&key);
    let (status, why) = s.act(&s.ghost, MANAGED, 398, top).await;
    assert_eq!(status, 401, "{why}");
    assert_eq!(why["type"], "urn:tehas:industry:signed-out", "{why}");
    assert_eq!(s.store.order(MANAGED).unwrap(), order);
    assert!(s.fake.writes().is_empty());
}

/// "To the top" on the page, where the note is written and the order cannot be
/// kept: a 502 with the sentence that says both, for something was done.
#[tokio::test]
async fn to_the_top_whose_order_is_not_kept_is_no_refusal() {
    let s = server().await;
    let order = s.store.order(MANAGED).unwrap();
    crate::obeya_routes::moves::no_order_is_kept(&s._dir.path().join("chat.db"));
    let top = json!({"kind": "top"});
    let (status, why) = s.act(&s.jules, MANAGED, 398, top).await;
    let said = "Your note is on the ticket, but the order of the work is as it was: it could not \
                be saved. Pressing again adds a second note.";
    assert_eq!((status, &why["title"]), (502, &json!(said)));
    assert_eq!(s.store.order(MANAGED).unwrap(), order);
    assert_eq!(s.fake.writes().len(), 1);
}

/// What is said of a ticket and of a factory that is not there. A call that is not there has
/// words of its own.
const NOTHING: &str = "There is nothing here by that name.";

/// A number the site holds no ticket for is no ticket: the view is 404,
/// and a change's number is no ticket a duplicate may name.
#[tokio::test]
async fn not_found_means_no_ticket() {
    let s = server().await;
    let (status, body) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/9999"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 404);
    assert!(body.contains(NOTHING), "{body}");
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
/// jules, listed as `JuleS`, still presses, and their press from before 2.0,
/// kept under `JuleS`, is still theirs.
#[tokio::test]
async fn a_labeller_listed_in_another_case_presses_and_keeps_their_presses() {
    let s = server_read(
        "http://industry.example.org",
        false,
        Some(true),
        "JuleS",
        true,
    )
    .await;
    s.store
        .chat_add(
            MANAGED,
            398,
            who("JuleS"),
            seconds(),
            ChatKind::Press,
            "Kept before 2.0.",
        )
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(texts(&v), ["Kept before 2.0."], "{v}");
    assert_eq!(v["chat"][0]["kind"], "press", "as their own: {v}");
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

/// Two accounts that had one login after each other: a press of the first is
/// a line to the second, on the page as in its first view, and a bubble to
/// the first alone.
#[tokio::test]
async fn a_press_of_a_login_another_account_had_is_a_line() {
    let s = server().await;
    let mut handles = Vec::new();
    for account in ["11", "22"] {
        let token = format!("tok-{account}");
        let p = Person::signed_in("jules".into(), account.into(), token, i64::MAX);
        s.fake.sign_in(&p);
        handles.push(s.doors.handle(p));
    }
    let (first, second) = (&handles[0], &handles[1]);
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
    let rows = s.store.presses(MANAGED, 398).unwrap();
    assert_eq!(rows[0].account.as_deref(), Some("11"));
}

#[tokio::test]
async fn a_stream_for_398_carries_nothing_of_399() {
    let s = server().await;
    let mut stream = s.stream(&s.jules, 398).await;
    let first = stream.part("chat").await;
    assert!(first.contains("Activity on #398"), "{first}");
    s.act(
        &s.mate,
        MANAGED,
        399,
        json!({"kind": "hold", "reason": "not yet"}),
    )
    .await;
    s.act(
        &s.mate,
        MANAGED,
        398,
        json!({"kind": "hold", "reason": "about this one"}),
    )
    .await;
    loop {
        let (name, data) = stream.event().await;
        let text = data.as_str().unwrap().to_owned();
        assert!(
            name != "chat" || text.contains("Activity on #398"),
            "{text}"
        );
        assert!(!text.contains("not yet"), "{text}");
        if name == "chat" && text.contains("about this one") {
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
    // as the sync read it (the board's WorkItem since slice 18): this
    // view reads it.
    s.store
        .chat_add(
            MANAGED,
            398,
            who("jules"),
            seconds(),
            ChatKind::Press,
            "Kept in the workshop",
        )
        .unwrap();
    s.view(&s.jules, MANAGED, 398).await;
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

/// `chat` with the question's answers and its note left out, and the id of
/// the question that a reply names, which comes with them.
fn without_answers(chat: &str) -> String {
    let id = " data-question=\"";
    let chat = &match chat.split_once(id) {
        Some((before, after)) => {
            let (_, after) = after.split_once('"').expect("the end of the id");
            format!("{before}{id}\"{after}")
        }
        None => chat.to_owned(),
    };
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
        // Which question it is comes with its answers: the first view names none.
        let named = |chat: &str| chat.matches(" data-question=\"").count();
        let none = first_parts["chat"].matches(" data-question=\"\"").count();
        assert_eq!(named(&first_parts["chat"]), none, "#{n}");
        if n == 423 {
            assert_eq!(none, 1, "#{n}");
            assert!(!full_parts["chat"].contains(" data-question=\"\""), "#{n}");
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

/// A change re-sends only the parts it changed: a press that moves the ticket
/// in the queue alone sends the activity, and nothing of the head, the progress line or the
/// logbook, which it did not change.
#[tokio::test]
async fn a_press_re_sends_the_parts_it_changed_alone() {
    let s = server().await;
    let mut stream = s.stream(&s.jules, 398).await;
    let parts = stream.view().await;
    assert_eq!(
        parts.keys().map(String::as_str).collect::<Vec<_>>(),
        ["chat", "head", "logbook", "progress"]
    );
    let (status, v) = s.act(&s.jules, MANAGED, 398, json!({"kind": "top"})).await;
    assert_eq!(status, 200, "{v}");
    loop {
        let (name, data) = stream.event().await;
        assert_eq!(name, "chat", "{data}");
        if data.as_str().unwrap().contains("to the top") {
            break;
        }
    }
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
    let log = json!({"kind": "log", "text": "Is it going well?"});
    let (status, _) = s.act(&s.jules, MANAGED, 400, log).await;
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
    for kind in ["start", "plan", "retry"] {
        let (status, why) = s.act(&s.jules, MANAGED, 425, json!({"kind": kind})).await;
        assert_eq!(status, 409, "{kind}");
        assert!(why["title"].as_str().unwrap().contains("#423"), "{why}");
    }
    assert!(s.fake.writes().is_empty());
    // The logbook stays open.
    let log = json!({"kind": "log", "text": "Noted."});
    let (status, _) = s.act(&s.jules, MANAGED, 425, log).await;
    assert_eq!(status, 200);
    // The first part waits on nothing, and nor does the second: an epic's
    // order only ranks.
    let first = s.view(&s.jules, MANAGED, 423).await;
    assert!(first["waits"].is_null());
    let second = s.view(&s.jules, MANAGED, 424).await;
    assert!(second["waits"].is_null(), "{second}");
}

/// Refine was removed: the press is told so and what to ask for instead, in
/// any state of the ticket, and nothing is written.
#[tokio::test]
async fn a_refine_press_is_refused_with_what_to_ask_instead() {
    let s = server().await;
    let bodies = [
        json!({"kind": "refine"}),
        json!({"kind": "refine", "question": 7}),
        json!({"kind": "refine", "by": "jules"}),
    ];
    for labels in [&[][..], &["tehas:ready"], &["needs-human-attention"]] {
        s.fake.set_labels(398, labels);
        for body in &bodies {
            let (status, why) = s.act(&s.jules, MANAGED, 398, body.clone()).await;
            assert_eq!(status, 400, "{labels:?} {body}: {why}");
            assert_eq!(why["title"], ticket_chat::REFINE_REMOVED, "{body}");
        }
    }
    let says = ticket_chat::REFINE_REMOVED;
    assert!(says.contains("removed") && says.contains("blueprint"));
    assert!(s.fake.writes().is_empty());
    assert_eq!(s.store.pending(MANAGED, 398).unwrap(), None);
    assert_eq!(s.store.cut(MANAGED, 398, who("jules")).unwrap(), None);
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
/// note saying why.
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
    let none = json!({"id": null, "answers": [], "why": ticket_chat::UNKNOWN_KIND});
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
    // The press route asks the factory again and refuses before any
    // answer is sent, whatever page the press came from: a word of
    // either kind, and words.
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
    assert_eq!(
        mine["question"],
        json!({"id": 1, "answers": offered, "why": null})
    );
    assert!(s.fake.questions.lock().unwrap().iter().all(|n| *n == 398));
    // The button's press is the new press of its word.
    let chat = workshop::chat(&mine);
    let press = json!({"issue": 398, "choice": "update", "by": "jules", "question": 1}).to_string();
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
        json!({"id": 2, "answers": [
            {"label": "Retry with the issue and all its comments", "choice": "retry"},
            {"label": "Retry with the issue text only", "choice": "retry-text"},
            {"label": "Leave it parked", "choice": "park"},
        ], "why": null})
    );
    let chat = workshop::chat(&v);
    let press = json!({"issue": 398, "choice": "park", "by": "jules", "question": 2})
        .to_string()
        .replace('"', "&quot;");
    assert!(chat.contains(&press), "{chat}");
    // A planning question's choices are no stop's.
    *s.fake.asks.lock().unwrap() = Some(QUESTION_PLAN);
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(
        v["stop"],
        json!({"id": null, "answers": [], "why": ticket_chat::ANSWERED})
    );
}

/// An answer or a reply that names the question the page showed goes to that
/// one alone: another one, none, or one that does not read sends nothing.
#[tokio::test]
async fn a_press_goes_to_the_question_it_names_alone() {
    let answer = json!({"issue": 398, "choice": "update", "by": "jules"});
    let reply = json!({"kind": "reply", "text": "Draw it round."});
    let with = |press: &Value, question: Value| {
        let mut press = press.clone();
        press["question"] = question;
        press
    };
    let s = server().await;
    s.fake.put(issue(398, &["tehas:question"], vec![]));
    for press in [&answer, &reply] {
        for (printed, shown, status, title) in [
            (QUESTION_PLAN, json!(9), 409, ticket_chat::OTHER_QUESTION),
            ("", json!(1), 409, ticket_chat::ANSWERED),
            ("{", json!(1), 503, ticket_chat::QUESTION_UNREAD),
            (
                QUESTION_PLAN,
                json!("id-jules"),
                400,
                "the question is not a number",
            ),
            (QUESTION_PLAN, json!(0), 400, "the question is not a number"),
        ] {
            *s.fake.asks.lock().unwrap() = Some(printed);
            let press = with(press, shown);
            let (got, v) = s.act(&s.jules, MANAGED, 398, press.clone()).await;
            assert_eq!((got, &v["title"]), (status, &json!(title)), "{press}");
        }
    }
    assert!(s.fake.answers.lock().unwrap().is_empty());
    assert!(s.fake.writes().is_empty());

    // The one that waits takes both, as a press that names none does.
    for question in [json!(1), Value::Null] {
        let s = server().await;
        s.fake.put(issue(398, &["tehas:question"], vec![]));
        for press in [&reply, &answer] {
            let press = with(press, question.clone());
            let (got, v) = s.act(&s.jules, MANAGED, 398, press.clone()).await;
            assert_eq!(got, 200, "{press}: {v}");
        }
        assert_eq!(s.fake.answers.lock().unwrap().len(), 1);
        assert_eq!(s.fake.writes().len(), 1);
    }
}

/// From the sync's read of the features to the press and the page: a pass
/// of a factory that lists `answer` and `question` lets the press through
/// to `tehas answer`, and one of a factory without them refuses it with
/// 409. The page's answers are greyed out with the
/// route's own reason without them, and before any read, and offered with
/// them.
#[tokio::test]
async fn the_sync_s_features_decide_the_answer_press_and_the_page() {
    let s = server_read("http://industry.example.org", false, None, "jules", true).await;
    let body = "The plan has one open point.\n\n1. Update this issue\n2. End this planning session\n\n<!-- tehas:question kind=plan issue=398 turn=1 -->";
    s.fake.put(issue(
        398,
        &["tehas:question"],
        vec![comment("tehas-app[bot]", body)],
    ));
    let press = json!({"issue": 398, "choice": "update", "by": "jules"});
    let v = s.view(&s.jules, MANAGED, 398).await;
    let why = json!(ticket_chat::ANSWERS_UNREAD);
    assert_eq!(v["question"]["why"], why, "{v}");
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
        assert_eq!(v["question"]["why"], why, "{v}");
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
    assert_eq!(v["question"]["why"], Value::Null, "{v}");
    assert_eq!(
        v["question"]["answers"][1]["label"], "Update this issue",
        "{v}"
    );
    let (status, v) = s.act(&s.jules, MANAGED, 398, press).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(s.fake.answers.lock().unwrap().len(), 1);
    assert!(s.fake.writes().is_empty());
}

/// Every place of the people, taken by others.
fn all_places(places: &Arc<Places>) -> Vec<Place> {
    let one = |n: usize| {
        places
            .take(&By::person(format!("other-{n}")), Some(&format!("f-{n}")))
            .ok()
    };
    (0..100).filter_map(one).collect()
}

/// A page whose factory has no place left is drawn without what the factory did
/// not say, and says so. Nobody after it is shown that as the factory's answer.
#[tokio::test]
async fn where_a_factory_has_no_place_the_page_says_so_and_keeps_nothing() {
    let s = server().await;
    let full = full_factory(&s.places);
    let lacks = "There is no place to read the factory just now, so";
    let p = s.view(&s.jules, MANAGED, 400).await["progress"].clone();
    assert!(p.to_string().contains(lacks), "{p}");
    assert_eq!(p["detail"]["ticks"], Value::Null);
    // One in the queue would show nothing of it.
    let p = s.view(&s.jules, MANAGED, 398).await["progress"].clone();
    assert!(!p.to_string().contains(lacks), "{p}");
    let retry = json!({"issue": 398, "choice": "retry", "by": "jules"});
    let (status, v) = s.act(&s.jules, MANAGED, 398, retry).await;
    assert_eq!(status, 503, "{v}");
    let said = v["title"].as_str().unwrap();
    assert!(said.contains("Nothing was sent."), "{said}");
    assert!(s.fake.answers.lock().unwrap().is_empty());
    drop(full);
    let p = s.view(&s.jules, MANAGED, 400).await["progress"].clone();
    assert!(!p.to_string().contains(lacks), "{p}");
    assert_eq!(p["detail"]["ticks"], json!({"at": 9, "total": 11}));
    assert_eq!(p["stages"][2]["fact"]["text"], "1 turn");
}

/// One account has one share of the places, under each login it signs in with,
/// for the page and for each press that asks the factory. Another account that
/// has the same login has its own.
#[tokio::test]
async fn an_account_has_one_share_of_the_places_whatever_its_login() {
    let reply = json!({"kind": "reply", "text": "Draw it round.", "question": 1});
    let answer = json!({"issue": 398, "choice": "update", "by": "jules"});
    for press in [reply, answer] {
        let s = server().await;
        s.fake.put(issue(398, &["tehas:question"], vec![]));
        let of = |login: &str, account: &str| {
            Person::signed_in(login.into(), account.into(), "tok".into(), i64::MAX)
        };
        // The account of jules, under a login it had before.
        let before = By::person(of("person-1", "id-jules").counted_as());
        let one = |n: usize| s.places.take(&before, Some(&format!("f-{n}"))).ok();
        let full: Vec<_> = (0..100).map_while(one).collect();
        let path = format!("/api/{MANAGED}/ticket/398");
        let (status, body) = s.ask("GET", &path, Some(&s.jules), None).await;
        assert_eq!(status, 503, "{body}");
        let (status, v) = s.act(&s.jules, MANAGED, 398, press.clone()).await;
        assert_eq!(status, 503, "{press}: {v}");
        let said = v["title"].as_str().unwrap();
        assert!(said.starts_with("There is no place"), "{press}: {said}");
        assert!(s.fake.answers.lock().unwrap().is_empty());
        assert!(s.fake.writes().is_empty());

        let other = of("jules", "11");
        s.fake.sign_in(&other);
        let other = s.doors.handle(other);
        s.view(&other, MANAGED, 398).await;
        let (status, v) = s.act(&other, MANAGED, 398, press.clone()).await;
        assert_eq!(status, 200, "{press}: {v}");

        drop(full);
        s.view(&s.jules, MANAGED, 398).await;
    }
}

/// Every place of [`MANAGED`] for the people, taken by others.
fn full_factory(places: &Arc<Places>) -> Vec<Place> {
    let at = |n: usize| {
        let by = By::person(format!("other-{n}"));
        places.take(&by, Some(MANAGED)).ok()
    };
    (0..100).map_while(at).collect()
}

/// Where the question alone finds no place, the box and the question say that,
/// and not that it could not be read.
#[tokio::test]
async fn a_question_without_a_place_is_said_as_such() {
    let s = server().await;
    s.fake.put(issue(398, &["tehas:question"], vec![]));
    let lacks = "There is no place to read the factory just now, so";
    // The status and the history of this one are kept.
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(v["question"]["why"], Value::Null, "{v}");
    assert!(!v["progress"].to_string().contains(lacks), "{v}");
    let full = full_factory(&s.places);
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(v["question"]["why"], json!(ticket_chat::NO_PLACE), "{v}");
    assert_eq!(v["question"]["answers"], json!([]), "{v}");
    assert!(v["progress"].to_string().contains(lacks), "{v}");
    drop(full);
    let v = s.view(&s.jules, MANAGED, 398).await;
    assert_eq!(v["question"]["why"], Value::Null, "{v}");
    assert!(!v["progress"].to_string().contains(lacks), "{v}");
}

/// An open page that says there was no place asks again by itself, no more
/// often than that of a running ticket, and no more once it has it all.
#[tokio::test]
async fn an_open_page_without_a_place_asks_again_until_it_is_read() {
    let s = server().await;
    s.fake.put(issue(398, &["tehas:question"], vec![]));
    let lacks = "There is no place to read the factory just now, so";
    let full = full_factory(&s.places);
    tokio::time::pause();
    let mut page = s.stream(&s.jules, 398).await;
    let told = async { while !page.part("progress").await.contains(lacks) {} };
    let told = tokio::time::timeout(Duration::from_secs(60), told).await;
    assert!(told.is_ok(), "the page does not say it");
    let said = tokio::time::Instant::now();
    drop(full);
    let read = async { while page.part("progress").await.contains(lacks) {} };
    let read = tokio::time::timeout(Duration::from_secs(60), read).await;
    assert!(read.is_ok(), "the page does not ask again");
    let took = said.elapsed();
    assert!(took >= Duration::from_secs(14), "after {took:?}");
    assert!(took <= Duration::from_secs(17), "after {took:?}");
    let asked = s.fake.questions.lock().unwrap().len();
    assert_eq!(asked, 1);
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(s.fake.questions.lock().unwrap().len(), asked);
}

/// A read that was not done in time because its page had first waited for a
/// place is not kept as the factory's answer: the page says it, waits no longer
/// than for a late one, and has it at its next look, as has anybody else.
#[tokio::test]
async fn a_read_that_lost_its_time_to_a_wait_is_no_answer() {
    let s = server().await;
    s.fake.put(issue(398, &["tehas:question"], vec![]));
    let lacks = "There is no place to read the factory just now, so";
    let full = full_factory(&s.places);
    tokio::time::pause();
    let slow = Duration::from_millis(3500);
    *s.fake.slow.lock().unwrap() = [slow, slow, Duration::ZERO];
    let begun = tokio::time::Instant::now();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1800)).await;
        drop(full);
    });
    let mut page = s.stream(&s.jules, 398).await;
    let told = async { while !page.part("progress").await.contains(lacks) {} };
    let told = tokio::time::timeout(Duration::from_secs(60), told).await;
    assert!(told.is_ok(), "the page does not say it");
    let took = begun.elapsed();
    assert!(took <= Duration::from_secs(7), "after {took:?}");
    // The reads that were under way have ended, and are not shared.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let p = s.view(&s.mate, MANAGED, 398).await["progress"].clone();
    assert!(!p.to_string().contains(lacks), "{p}");
    assert_eq!(p["stages"][2]["fact"]["text"], "turn 1", "{p}");
    let asked = s.fake.statuses.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(asked, 2, "the status is asked again as well");
    let read = async {
        loop {
            let part = page.part("progress").await;
            if !part.contains(lacks) {
                return part;
            }
        }
    };
    let read = tokio::time::timeout(Duration::from_secs(20), read).await;
    let read = read.expect("the page asks again");
    assert!(read.contains("turn 1"), "{read}");
}

/// The page drawn after an answer does not show the question of a read that
/// began before it.
#[tokio::test]
async fn an_answered_question_is_not_drawn_from_a_read_before_it() {
    let s = server().await;
    s.fake.put(issue(398, &["tehas:question"], vec![]));
    s.view(&s.jules, MANAGED, 398).await;
    s.fake.slow.lock().unwrap()[2] = Duration::from_millis(1500);
    *s.fake.then_asks.lock().unwrap() = Some("");
    let asked = s.fake.questions.lock().unwrap().len();
    let press = json!({"issue": 398, "choice": "option:1", "by": "jules"});
    let (seen, after) = tokio::join!(s.view(&s.mate, MANAGED, 398), async {
        let begun = async {
            while s.fake.questions.lock().unwrap().len() == asked {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let begun = tokio::time::timeout(Duration::from_secs(20), begun).await;
        begun.expect("the other page asks");
        let act = s.act(&s.jules, MANAGED, 398, press);
        act.await
    });
    assert_ne!(seen["question"]["answers"], json!([]), "{seen}");
    let (status, v) = after;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["question"]["answers"], json!([]), "{v}");
}

/// What a page shared is kept as long as it is fresh, counted from when the
/// factory was asked and not from when the page asked.
#[tokio::test]
async fn a_shared_status_is_kept_from_when_it_was_asked() {
    use std::sync::atomic::Ordering::SeqCst;
    let s = server().await;
    s.fake.slow.lock().unwrap()[0] = Duration::from_millis(3000);
    let begun = tokio::time::Instant::now();
    let path = format!("/api/{MANAGED}/ticket/400");
    // The first goes away, so the second alone has what was read.
    let first = s.ask("GET", &path, Some(&s.jules), None);
    let left = tokio::time::timeout(Duration::from_millis(2500), first).await;
    assert!(left.is_err(), "it was not slow");
    s.view(&s.mate, MANAGED, 400).await;
    assert_eq!(s.fake.statuses.load(SeqCst), 1, "they share it");
    s.fake.slow.lock().unwrap()[0] = Duration::ZERO;
    tokio::time::sleep_until(begun + Duration::from_millis(11_200)).await;
    s.view(&s.mate, MANAGED, 400).await;
    assert_eq!(s.fake.statuses.load(SeqCst), 2, "it was kept for too long");
}

/// A page that lacks the one read it found no place for is not drawn either,
/// where the other is kept from before.
#[tokio::test]
async fn a_history_without_a_place_is_not_drawn_as_none() {
    let s = server().await;
    s.view(&s.jules, MANAGED, 398).await;
    let _full = all_places(&s.places);
    let path = format!("/api/{MANAGED}/ticket/400");
    let (status, body) = s.ask("GET", &path, Some(&s.jules), None).await;
    assert_eq!(status, 503, "{body}");
    assert!(
        body.contains("There is no place to read the factory"),
        "{body}"
    );
}

/// Without a place to read the factory a page is not drawn as if the factory
/// had nothing to say, an answer is not sent, and both say so. An open page
/// has its ticket as soon as there is one.
#[tokio::test]
async fn without_a_place_to_read_the_factory_the_page_and_the_press_say_so() {
    let s = server().await;
    let full = all_places(&s.places);
    let mut stream = s.stream(&s.jules, 398).await;
    let (status, body) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/398"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 503, "{body}");
    assert!(
        body.contains("There is no place to read the factory just now. Try again in a moment."),
        "{body}"
    );
    let (status, v) = s
        .act(
            &s.jules,
            MANAGED,
            398,
            json!({"issue": 398, "choice": "retry", "by": "jules"}),
        )
        .await;
    assert_eq!(status, 503, "{v}");
    let said = v["title"].as_str().unwrap();
    assert!(said.contains("Nothing was sent."), "{said}");
    assert!(s.fake.answers.lock().unwrap().is_empty());
    assert!(s.fake.questions.lock().unwrap().is_empty());
    let (name, data) = stream.event().await;
    assert_eq!((name.as_str(), &data["status"]), ("failed", &json!(503)));
    drop(full);
    let end = tokio::time::timeout(Duration::from_secs(30), stream.view());
    assert_eq!(
        end.await.expect("the next tick").len(),
        workshop::PARTS.len()
    );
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
    assert_eq!(
        v["title"],
        "An answer is given as the account signed in, not as another."
    );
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
async fn the_logbook_is_a_list_with_one_box_after_it() {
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
    // The server renders the logbook as a list with no control in it, and
    // one box with one button after it.
    let logbook = workshop::logbook(&v);
    assert_eq!(logbook.matches("<li>").count(), 2, "{logbook}");
    let (list, after) = logbook.split_once("</ul>").unwrap();
    for control in ["<button", "<textarea", "<input", "<form", "<select"] {
        assert!(!list.contains(control), "the list has a {control}");
        let one = usize::from(["<button", "<textarea"].contains(&control));
        assert_eq!(after.matches(control).count(), one, "{control}: {after}");
    }
}

/// The logbook is Markdown, rendered on the server by the one renderer and
/// sent as `html` beside the text; a press is text and has none.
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
    s.store
        .chat_add(MANAGED, 398, who("jules"), 1, ChatKind::Press, "**mine**")
        .unwrap();
    let v = s.view(&s.jules, MANAGED, 398).await;
    let book = v["logbook"].as_array().unwrap();
    assert_eq!(book[0]["html"], "<p>What issue 398 asks for.</p>");
    assert_eq!(
        book[1]["html"],
        "<p><strong>Decided</strong>: see <a href=\"12\">#12</a>.</p><p>&lt;img src=x onerror=boom&gt;</p>"
    );
    assert_eq!(v["chat"][0]["text"], "**mine**");
    assert!(v["chat"][0].get("html").is_none(), "{v}");
}

/// What people wrote on a ticket, its own body among it, is text in the parts
/// that the page puts in place, on its stream and in a press's answer.
#[tokio::test]
async fn what_people_wrote_on_a_ticket_is_text_in_its_parts() {
    const MARKUP: &str = "\"'><img src=x onerror=alert(1)><script>alert(1)</script>";
    let s = server().await;
    let said = |what: &str| format!("{what} {MARKUP}");
    let mut it = issue(
        398,
        &["tehas:ready"],
        vec![comment("teammate", &said("Comment"))],
    );
    it["title"] = said("Title").into();
    it["body"] = said("Body").into();
    s.fake.put(it);
    for (login, text) in [("jules", "Press"), ("teammate", "Line")] {
        let id = s
            .store
            .chat_add(MANAGED, 398, who(login), 1, ChatKind::Press, &said(text));
        s.store
            .chat_logged(id.unwrap(), " JavaScript:alert(1)")
            .unwrap();
    }
    let mut stream = s.stream(&s.jules, 398).await;
    let streamed = stream.view().await;
    let hold = json!({"kind": "hold", "reason": said("Reason")});
    let (status, v) = s.act(&s.jules, MANAGED, 398, hold).await;
    assert_eq!(status, 200, "{v}");
    let answered =
        workshop::PARTS.map(|p| (p.to_owned(), v["parts"][p].as_str().unwrap().to_owned()));
    let shown = |parts: &BTreeMap<String, String>, all: &[(&str, &str)]| {
        for (part, html) in parts {
            for raw in ["<img", "<script", "href=\" J", "href=\"J"] {
                assert!(!html.contains(raw), "{part}: {html}");
            }
        }
        for (part, what) in all {
            // Text has its quotes as they are or written out.
            let html = parts[*part].replace("&quot;", "\"").replace("&#39;", "'");
            let text = format!("{what} \"'&gt;&lt;img src=x onerror=alert(1)&gt;&lt;script&gt;");
            assert!(html.contains(&text), "{part}, {what}: {html}");
        }
    };
    let all = [
        ("head", "Title"),
        ("chat", "Press"),
        ("chat", "Line"),
        ("logbook", "Body"),
        ("logbook", "Comment"),
    ];
    shown(&streamed, &all);
    let more = [("logbook", "Reason")];
    shown(&answered.into(), &[&all[..], &more].concat());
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
        .chat_add("acme", 398, who("jules"), 2, ChatKind::Press, "New.")
        .unwrap();
    drop(store);
    let db = rusqlite::Connection::open(&path).unwrap();
    let kept = "SELECT count(*) FROM ticket_chat WHERE shaped = 0";
    let kept: i64 = db.query_row(kept, [], |r| r.get(0)).unwrap();
    assert_eq!(kept, 2);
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
async fn the_view_names_no_label() {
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
}

#[tokio::test]
async fn an_issue_number_out_of_range_is_400_and_unknown_is_404() {
    let s = server().await;
    for bad in ["0", "01", "abc", "-1", "1000000000", "18446744073709551616"] {
        let (status, body) = s
            .ask(
                "GET",
                &format!("/api/{MANAGED}/ticket/{bad}"),
                Some(&s.jules),
                None,
            )
            .await;
        assert_eq!(status, 400, "{bad}: {body}");
        let (status, why) = s.act(&s.jules, MANAGED, bad, note()).await;
        assert_eq!(status, 400, "a press on {bad}: {why}");
        let says = why["title"].as_str().unwrap();
        assert!(says.starts_with("the issue number is not"), "{bad}: {says}");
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
    let (status, body) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/777"),
            Some(&s.jules),
            None,
        )
        .await;
    assert_eq!(status, 404);
    assert!(body.contains(NOTHING), "{body}");
    let (status, body) = s
        .ask(
            "POST",
            &format!("/api/{MANAGED}/ticket/777/act"),
            Some(&s.jules),
            Some(json!({"kind": "log", "text": "hello"})),
        )
        .await;
    assert_eq!(status, 404);
    assert!(body.contains(NOTHING), "{body}");
    let (status, body) = s
        .ask("GET", "/api/elsewhere/ticket/398", Some(&s.jules), None)
        .await;
    assert_eq!(status, 404);
    assert!(body.contains(NOTHING), "{body}");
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
        "teammate" => "id-teammate",
        "reader" => "id-reader",
        "JuleS" => "",
        _ => "id-jules",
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
        account: None,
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
    let presses = [
        row(
            2,
            "teammate",
            200,
            ChatKind::Press,
            "teammate asked for a blueprint",
        ),
        row(3, "jules", 300, ChatKind::Press, "jules held this: waits"),
    ];
    let rows = [
        history(50, "the factory started the blueprint"),
        history(250, "teammate asked for a blueprint"),
        history(320, "jules held this"),
        history(5000, "jules held this"),
    ];
    let t = ticket_chat::thread(&presses, &rows, who("jules"));
    let shown: Vec<(&str, &str)> = t
        .iter()
        .map(|r| (r["kind"].as_str().unwrap(), r["text"].as_str().unwrap()))
        .collect();
    assert_eq!(
        shown,
        [
            ("line", "the factory started the blueprint"),
            ("line", "teammate asked for a blueprint"),
            ("press", "jules held this: waits"),
            ("line", "jules held this"),
        ]
    );
}

#[test]
fn a_store_reads_the_presses_of_one_ticket_alone() {
    let d = dir();
    let store = Store::open(&d.path().join("chat.db")).unwrap();
    store
        .chat_add("f", 398, who("jules"), 1, ChatKind::Say, "mine")
        .unwrap();
    store
        .chat_add("f", 398, who("teammate"), 2, ChatKind::Say, "theirs")
        .unwrap();
    store
        .chat_add("f", 399, who("jules"), 3, ChatKind::Press, "elsewhere")
        .unwrap();
    let a = store
        .chat_add("f", 398, who("teammate"), 4, ChatKind::Press, "pressed")
        .unwrap();
    let presses = store.presses("f", 398).unwrap();
    assert_eq!(presses.len(), 1);
    assert_eq!(presses[0].login, "teammate");
    store
        .chat_logged(a, "https://github.com/a/b/issues/398#c")
        .unwrap();
    assert_eq!(
        store.presses("f", 398).unwrap()[0].logged.as_deref(),
        Some("https://github.com/a/b/issues/398#c")
    );
    // An older store opens again and keeps them.
    drop(store);
    let again = Store::open(&d.path().join("chat.db")).unwrap();
    assert_eq!(again.presses("f", 398).unwrap().len(), 1);
}

// --- the logbook's long entries ----------------------------------------------

fn long_comment(who: &str, id: u64, body: &str) -> Value {
    let mut c = comment(who, body);
    c["url"] = json!(format!(
        "https://github.com/acme/acme-web/issues/398#issuecomment-{id}"
    ));
    c
}

#[tokio::test]
async fn a_clipped_logbook_entry_says_so_on_the_page() {
    let long = "abcd".repeat(1250);
    let s = server().await;
    s.fake.put(issue(
        398,
        &[],
        vec![
            long_comment("teammate", 77, &long),
            long_comment("jules", 79, "Short and whole."),
        ],
    ));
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
}

// --- the chat the page had before 2.3 ----------------------------------------

/// A row of each kind the chat kept for a person, as 2.2 left them.
fn old_rows() -> [(ChatKind, String); 5] {
    [
        (ChatKind::Say, "old words of jules".to_owned()),
        (ChatKind::Assistant, "old answer to jules".to_owned()),
        (
            ChatKind::File,
            json!({"name": "old-file.txt", "kind": "text file", "size": 9, "text": "old text"})
                .to_string(),
        ),
        (ChatKind::Propose, json!({"kind": "top"}).to_string()),
        (
            ChatKind::Propose,
            json!({"edit": {"title": "old title", "body": "old body"}, "shaped_with": []})
                .to_string(),
        ),
    ]
}

/// What a person wrote in the chat of 2.2, and what it answered, stays in
/// the store and is shown to nobody: not to them, not to another person, in
/// no view, no stream and no answer of a press.
#[tokio::test]
async fn the_old_chat_is_kept_and_shown_to_nobody() {
    let s = server().await;
    for (kind, text) in old_rows() {
        s.store
            .chat_add(MANAGED, 398, who("jules"), seconds(), kind, &text)
            .unwrap();
    }
    let kept = s.kept();
    assert_eq!(kept.len(), 5);
    let clean = |shown: &str| {
        for old in [
            "old words",
            "old answer",
            "old-file",
            "old text",
            "old title",
            "old body",
        ] {
            assert!(!shown.contains(old), "{old}: {shown}");
        }
    };
    for handle in [&s.jules, &s.mate] {
        let v = s.view(handle, MANAGED, 398).await;
        assert_eq!(v["chat"], json!([]), "{v}");
        assert_eq!(v["assistant"], json!({"on": false, "thinking": false}));
        clean(&v.to_string());
        let mut stream = s.stream(handle, 398).await;
        for html in stream.view().await.values() {
            clean(html);
        }
    }
    let log = json!({"kind": "log", "text": "New."});
    let (status, v) = s.act(&s.jules, MANAGED, 398, log).await;
    assert_eq!(status, 200, "{v}");
    clean(&v.to_string());
    let after = s.kept();
    assert_eq!(after[..5], kept[..], "the old rows are as they were");
}

/// A person's own press stays on their page, whatever number of rows of the
/// chat of 2.2 was written after it.
#[tokio::test]
async fn an_own_press_stays_on_the_page_behind_many_old_rows() {
    let s = server().await;
    let add = |kind, text: &str| {
        s.store
            .chat_add(MANAGED, 398, who("jules"), seconds(), kind, text)
            .unwrap();
    };
    add(ChatKind::Press, "jules held this");
    for n in 0..501 {
        let old = [ChatKind::Say, ChatKind::Assistant][n % 2];
        add(old, "old words");
    }
    let v = s.view(&s.jules, MANAGED, 398).await;
    let chat = v["chat"].as_array().unwrap();
    let shown: Vec<_> = chat.iter().map(|r| (&r["kind"], &r["text"])).collect();
    assert_eq!(shown, [(&json!("press"), &json!("jules held this"))]);
}

// --- the page's script --------------------------------------------------------

#[tokio::test]
async fn the_page_reads_its_ticket_from_one_stream_alone() {
    // No `GET` of the view and no EventSource: the first parts of one
    // stream draw the page, followed with the kit's stream over `fetch`,
    // and its presses are the kit's.
    // The page's behaviour is in its render module; how it asks is in its
    // wire module.
    let js = [
        page_file("industry-ticket.render.js"),
        page_file("industry-ticket.wire.js"),
        page_file("ticket.js"),
    ]
    .concat();
    assert!(!js.contains(".EventSource"), "a second way to follow");
    assert!(!js.contains("\"GET\""), "a GET of the view");
    assert!(!js.contains("getReader("), "a stream reader of its own");
    assert!(!js.contains("fetch("), "a request of its own");
    assert_eq!(js.matches("base + \"/events\"").count(), 1);
    assert!(js.contains("followStream(base + \"/events\", { on: onEvent, heard })"));
    // It follows as every page does, which goes by the kit's stream, and
    // imports the press and the shared helpers; its page preloads them, and
    // keeps no copy.
    assert!(js.contains("import { follow as followStream } from \"./page-stream.render.js\";"));
    assert!(
        page_file("page-stream.render.js")
            .contains("import { stream } from \"../../../vendor/tehas/host/fun/kit/stream.js\";")
    );
    // A press goes through the pages' own, which names who the page is of.
    assert!(js.contains("import { PressError, press } from \"./page-press.wire.js\";"));
    assert!(page_file("page-press.wire.js").contains(
        "import { PressError, press as kitPress } from \"../../../vendor/tehas/host/fun/kit/press.js\";"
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

// --- on the factory's own site (spec 2026-11-08-host-bridge.md) --------------

/// A factory's site has the bridge and the link to a ticket, and nothing else of
/// a ticket. Whoever brings a cookie there is nobody, and is given none.
#[tokio::test]
async fn with_host_sites_a_factory_site_holds_no_session_and_links_on() {
    let s = server_on("https://industry.example.org", true).await;
    // The landing session, as if another site were handed it.
    let cookies = [COOKIE, HOST_COOKIE].map(|name| format!("{name}={}", s.jules));
    let there = "https://industry.example.org/f/acme-web/t/398";
    for cookie in [None, Some(&cookies[0]), Some(&cookies[1])] {
        let mut headers = vec![("origin", "https://acme-web.example.org")];
        headers.extend(cookie.map(|c| ("cookie", c.as_str())));
        for (method, path, want) in [
            ("GET", "/host/bridge.json", 200),
            ("GET", "/host/ticket/398", 303),
            ("GET", "/host/ticket/abc", 404),
            ("GET", "/host/ticket/", 404),
            ("POST", "/host/ticket/398", 404),
            ("GET", "/host/api/ticket/398", 404),
            ("GET", "/host/api/ticket/398/events", 404),
            ("POST", "/host/api/ticket/399/act", 404),
            ("GET", "/host/ticket.js", 404),
            ("GET", "/host/theme.css", 404),
            ("GET", "/host/auth/take?code=x", 404),
            ("POST", "/host/auth/signout", 404),
            ("POST", "/host/cli/sign-in", 404),
            ("GET", "/host/cli/ticket/1", 404),
            ("GET", "/host/cli/approve", 404),
            ("POST", "/host/cli/approve", 404),
        ] {
            let ask = (method, "acme-web.example.org", path);
            let top = json!({"kind": "top"}).to_string();
            let got = s.doors.ask(ask, None, &headers, &top).await;
            assert_eq!(got.status, want, "{method} {path} {cookie:?}: {got:?}");
            assert!(!got.headers.contains_key("set-cookie"), "{path}: {got:?}");
            let location = got.headers.get("location").map(|l| l.to_str().unwrap());
            assert_eq!(location, (want == 303).then_some(there), "{path}");
            if want == 200 {
                // It names the link that the dashboard follows here, and no token.
                let v = got.json();
                assert_eq!(v["ticketLink"], web::TICKET_LINK);
                assert!(v.get("tokens").is_none(), "{v}");
            }
        }
        let ask = ("GET", "acme-web.example.org", "/auth/pass?state=x");
        let got = s.doors.passed_on(ask, &headers).await;
        assert_eq!(got.status, 404, "{cookie:?}: {got:?}");
    }
    assert!(s.fake.writes().is_empty());
    assert_eq!(s.fake.reads(398), 0);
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
pub(crate) fn hold_comment(by: &str, reason: &str, waited_on: &[u64]) -> String {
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
    assert!(s.store.cut(MANAGED, 398, who("reader")).unwrap().is_some());
    reader_may_write(&s);
    let (status, why) = s.act(&s.reader, MANAGED, 398, hold).await;
    assert_eq!(status, 200, "{why}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1, "one note: {writes:?}");
    assert_eq!(writes[0].1.remove, vec!["tehas:ready".to_owned()]);
    let ready = queue::ticket::mark_of("tehas:ready");
    assert!(!marks_of(&s, 398).contains(&ready));
    assert_eq!(s.store.cut(MANAGED, 398, who("reader")).unwrap(), None);
}

impl Server {
    /// The press that adds a text to the logbook, with a key of its own.
    fn note(&self) -> Value {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let key = format!("note-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        json!({"kind": "log", "text": "One word.", "key": key})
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
            "log" => s.note(),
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
    assert_eq!((first.0, second.0), (503, 200), "{first:?} {second:?}");
    assert_eq!(s.fake.writes().len(), 1);
}

/// A press behind one of another content, or of another person, is judged
/// for itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_press_behind_another_one_is_judged_for_itself() {
    let s = server().await;
    let (one, two) = (s.note(), s.note());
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
    /// The handle of a sign-in of its own for `login`, whose account has the number
    /// `account`.
    fn session_of(&self, login: &str, account: &str) -> String {
        let token = format!("tok-{login}");
        let person = Person::signed_in(login.into(), account.into(), token, i64::MAX);
        self.fake.sign_in(&person);
        self.doors.handle(person)
    }

    /// The same for jules, with a token that is good until `ends`. It was opened a
    /// minute before that, as one that ends sooner is not opened.
    fn session_until(&self, ends: i64) -> String {
        let person = Person::signed_in("jules".into(), "id-jules".into(), "tok".into(), ends);
        self.fake.sign_in(&person);
        let then = Moment {
            wall: ends - 60,
            steady: Instant::now(),
        };
        let handle = self.app.people().open(person, then).unwrap();
        handle.expose().to_owned()
    }
}

/// How long a press has to come to where it waits, or half a press to be read as
/// its person's.
const IT_WAITS: Duration = Duration::from_millis(500);

/// Ends once `ends`, a time in whole seconds, is past.
async fn past(ends: i64) {
    while seconds() <= ends {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// An equal press has the answer of the one before it for the same account
/// alone, in the same browser or in another.
#[tokio::test(flavor = "multi_thread")]
async fn an_equal_press_has_the_answer_of_the_same_account_alone() {
    let top = json!({"kind": "top"});
    for (login, account, made) in [
        ("jules", "id-jules", 1),
        ("jules", "99", 2),
        ("renamed", "id-jules", 1),
    ] {
        let s = server().await;
        let other = s.session_of(login, account);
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
            let ends = seconds() + 4;
            let own = match runs_out {
                Some(true) => s.session_until(ends),
                _ => s.session_of("jules", "id-jules"),
            };
            let meanwhile = async {
                tokio::time::sleep(IT_WAITS).await;
                match runs_out {
                    None => {}
                    Some(false) => assert_eq!(s.doors.sign_out(&own).await.status, 204),
                    Some(true) => {
                        assert!(seconds() < ends, "the press came too late to wait");
                        past(ends).await;
                    }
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
        let until = seconds() + 4;
        let own = match ends {
            "runs out" => s.session_until(until),
            _ => s.session_of("jules", "id-jules"),
        };
        let press = json!({"kind": "top"}).to_string();
        let (one, two) = press.split_at(5);
        let mut stream = s.doors.socket_line().await;
        let head = format!(
            "POST /v1/f/{MANAGED}/ticket/398/act HTTP/1.1\r\nhost: ui.sock\r\n\
             x-industry-person: {own}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{one}",
            press.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        tokio::time::sleep(IT_WAITS).await;
        match ends {
            "signs out" => assert_eq!(s.doors.sign_out(&own).await.status, 204),
            "runs out" => {
                assert!(seconds() < until, "half a press came too late");
                past(until).await;
            }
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
    let first = s.note();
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
            let ends = seconds() + 4;
            let own = s.session_until(ends);
            let press = s.act(&own, MANAGED, 398, first.clone());
            let told = press.await;
            assert_eq!(told.0, 401, "{told:?}");
        })
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(s.fake.writes().len(), 1);
    let next = s.note();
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
        .held_press(s.note(), async {
            for (f, n) in [(MANAGED, 399), (LABELS, 398)] {
                let (status, body) = s.act(&s.jules, f, n, s.note()).await;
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
        .held_press(s.note(), async {
            // One that they may make.
            let other = s.act(&s.mate, MANAGED, 398, s.note());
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
            s.store.cut(MANAGED, 398, who("reader")).unwrap().is_some(),
            "{press} leaves what is left to finish"
        );
    }
    reader_may_write(&s);
    let (status, why) = s.act(&s.reader, MANAGED, 398, hold).await;
    assert_eq!(status, 200, "{why}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1, "one note: {writes:?}");
    assert_eq!(s.store.cut(MANAGED, 398, who("reader")).unwrap(), None);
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

/// A close is its note, the close, and then each label it takes off. Ended after
/// any of these writes it leaves no open ticket without its labels, says what was
/// done, and the next close finishes it with no second note. So does one whose
/// answer was lost, though the write was made.
#[tokio::test]
async fn a_close_that_ends_after_any_write_is_told_and_finished() {
    let labels = queue::ticket::CLOSE_REMOVES;
    let marks: Vec<_> = labels.iter().map(|l| queue::ticket::mark_of(l)).collect();
    let close = json!({"kind": "close", "reason": "not_planned", "note": "Not this year."});
    for (writes, lands) in (0..6).flat_map(|n| [(n, false), (n, true)]) {
        let at = format!("after {writes}, lands {lands}");
        let s = server().await;
        s.fake.put(issue(398, &labels, Vec::new()));
        let why = match lands {
            true => tehas_ports::Outcome::Unread(tehas_ports::Unread::Malformed),
            false => tehas_ports::Outcome::Unavailable {
                why: tehas_ports::Passing::Unreachable,
                sent: tehas_ports::Sent::No,
            },
        };
        s.fake
            .site
            .stop(crate::ports_forward::Stop { writes, why, lands });
        let (status, body) = s.act(&s.jules, MANAGED, 398, close.clone()).await;
        // One that wrote nothing says so.
        let made = writes + usize::from(lands);
        assert_eq!(status, if made == 0 { 503 } else { 502 }, "{at}: {body}");
        let said = body["title"].as_str().unwrap();
        let open = ticket_chat::is_open(&ports_fake::item(&s.fake.site, 398));
        let on = marks_of(&s, 398);
        assert_eq!(open, made < 2, "{at}");
        if made <= 2 {
            assert!(marks.iter().all(|m| on.contains(m)), "{at}: {on:?}");
        }
        if writes >= 2 {
            assert!(said.starts_with("#398 is closed, but"), "{at}: {said}");
            for (i, label) in labels.iter().enumerate() {
                assert_eq!(
                    said.contains(label),
                    i + 2 >= writes,
                    "{at}: {label}: {said}"
                );
            }
        } else {
            assert!(!said.contains("is closed"), "{at}: {said}");
        }

        let (status, body) = s.act(&s.jules, MANAGED, 398, close.clone()).await;
        assert_eq!(status, 200, "{at}: {body}");
        assert!(
            !ticket_chat::is_open(&ports_fake::item(&s.fake.site, 398)),
            "{at}"
        );
        let on = marks_of(&s, 398);
        assert!(!marks.iter().any(|m| on.contains(m)), "{at}: {on:?}");
        assert_eq!(s.fake.writes().len(), 1, "{at}: one note");
        assert_eq!(
            s.store.cut(MANAGED, 398, who("jules")).unwrap(),
            None,
            "{at}"
        );
    }
}

/// A ticket that was closed with labels left on it, and that somebody opened again,
/// is closed anew by the next close: the labels alone would leave it open.
#[tokio::test]
async fn a_ticket_opened_again_with_labels_left_is_closed_anew() {
    let s = server().await;
    let labels = queue::ticket::CLOSE_REMOVES;
    s.fake.put(issue(398, &labels, Vec::new()));
    let why = tehas_ports::Outcome::Unread(tehas_ports::Unread::Malformed);
    let lands = false;
    s.fake.site.stop(crate::ports_forward::Stop {
        writes: 3,
        why,
        lands,
    });
    let close = json!({"kind": "close", "reason": "completed"});
    let (status, body) = s.act(&s.jules, MANAGED, 398, close.clone()).await;
    assert_eq!(status, 502, "{body}");
    assert!(
        body["title"]
            .as_str()
            .unwrap()
            .contains("within 30 minutes"),
        "{body}"
    );
    assert!(s.store.cut(MANAGED, 398, who("jules")).unwrap().is_some());
    assert!(!ticket_chat::is_open(&ports_fake::item(&s.fake.site, 398)));
    ports_fake::open_again(s.fake.world(), &issue(398, &labels, Vec::new()), 9398);
    assert!(ticket_chat::is_open(&ports_fake::item(&s.fake.site, 398)));
    let notes = s.fake.writes().len();
    let (status, body) = s.act(&s.jules, MANAGED, 398, close).await;
    assert_eq!(status, 200, "{body}");
    assert!(!ticket_chat::is_open(&ports_fake::item(&s.fake.site, 398)));
    assert_eq!(s.fake.writes().len(), notes + 1, "a note of its own");
    let on = marks_of(&s, 398);
    assert!(
        !labels
            .iter()
            .any(|l| on.contains(&queue::ticket::mark_of(l))),
        "{on:?}"
    );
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
        let mut cut = s.store.cut(MANAGED, 398, who("reader")).unwrap().unwrap();
        cut.posted.take().unwrap();
        s.store
            .set_cut(MANAGED, 398, who("reader"), &cut, seconds())
            .unwrap();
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
    (testing::fake_mcp::Fake, crate::support::Reads),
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
    let gate = workshop_sync::Gate::new("/bin/sh", vec!["-c".into(), script, "sh".into()]);
    let host = crate::support::Reads::over_mcp(MANAGED);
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
        factory: host.factory(MANAGED, &mcp_fake.url),
        queue,
        ordering: workshop_sync::Ordering::new(Arc::new(workshop_sync::GateOrders {
            gate,
            project: MANAGED.into(),
            factory: MANAGED.into(),
        })),
    };
    (watched, log, (mcp_fake, host))
}

/// The sync, in process, on the real App (the lead's ruling (b) on #1736):
/// a queue site over tehas's World holding the page's tickets, one
/// `watch::queue_pass` with the start order going to a gate that is a
/// script, then the program's calls. Three things are read back: a synced
/// view on `GET /v1/f/<f>/queue`, the order reaching the gate, and a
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

// --- the link into the shell (#2098, spec 2026-12-01-ui-layer.md, section 5) --

const LANDING: &str = "industry.example.org";
const LANDING_ORIGIN: &str = "http://industry.example.org";

impl Server {
    /// The answer to a call that came to `host`, a factory's site, and is passed on
    /// from there: the status, where it leads and the body.
    async fn passed(
        &self,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (u16, Option<String>, String) {
        let got = self.doors.ask(("GET", host, path), None, headers, "").await;
        assert!(!got.headers.contains_key("set-cookie"), "{host} {path}");
        let to = got.headers.get("location");
        let to = to.map(|l| l.to_str().unwrap().to_owned());
        let body = String::from_utf8_lossy(&got.body).into_owned();
        (got.status, to, body)
    }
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
        (
            "acme-web.example.org",
            "/host/ticket/398?back=//evil.example",
        ),
    ] {
        let from = [("origin", "https://evil.example")];
        let (status, to, body) = s.passed(host, path, &from).await;
        assert_eq!(status, 303, "{host} {path}: {body}");
        let want = format!("{LANDING_ORIGIN}/f/acme-web/t/398");
        assert_eq!(to, Some(want), "{host} {path}");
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
        let (status, to, body) = s.passed("acme-web.example.org", path, &[]).await;
        assert!(status == 404 || status == 400, "{path}: {status} {body}");
        assert_eq!(to, None, "{path}");
    }
    // The labels factory leads into the shell as well; a host that is no
    // factory's whole name has no site at all.
    let path = "/host/ticket/7";
    let (status, to, _) = s.passed("acme-api.example.org", path, &[]).await;
    let want = format!("{LANDING_ORIGIN}/f/acme-api/t/7");
    assert_eq!((status, to), (303, Some(want)));
    for host in [
        "acme-other.example.org",
        "example.org",
        "acme-web.evil.example",
    ] {
        let (status, to, body) = s.passed(host, path, &[]).await;
        assert_eq!((status, to), (404, None), "{host}: {body}");
    }
    // The chat's queue links there too, through /api/factories.
    know_repos(&s.app);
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

// --- a press asks for the person's standing ----------------------------------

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

/// GitHub hides a repository from one who may not read it.
const SHUT: tehas_ports::Outcome = tehas_ports::Outcome::NotFound;
const SILENT: tehas_ports::Outcome = tehas_ports::Outcome::Unavailable {
    why: tehas_ports::Passing::Timeout,
    sent: tehas_ports::Sent::Maybe,
};

/// The repository private or public. Of a private one the code host tells
/// the teammate nothing, and gives jules no answer; the reader may read it.
async fn standing_server(private: bool) -> Server {
    let s = server_read(LANDING_ORIGIN, false, Some(true), "jules", private).await;
    if private {
        s.fake.site.tell("teammate", Some(SHUT));
        s.fake.site.tell("jules", Some(SILENT));
    }
    s
}

/// The status line and the body `s` answers a POST at the socket's `path`, for
/// the handle `who`, whose head names a body of which nothing is sent; None when
/// it waits for that body.
async fn head_alone(s: &Server, path: &str, who: &str) -> Option<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = s.doors.socket_line().await;
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: ui.sock\r\nx-industry-person: {who}\r\n\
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

/// A public repository's ticket takes a note of any account.
#[tokio::test]
async fn a_note_on_a_public_ticket_is_anyones_who_signed_in() {
    let s = standing_server(false).await;
    let (status, v) = s.act(&s.mate, MANAGED, 398, note()).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(s.fake.writes().len(), 1);
}

/// A note for the ticket's logbook, which any reader may leave.
fn note() -> Value {
    json!({"kind": "log", "text": "Noted."})
}

/// What a press is told while the code host does not tell of its person. The
/// page says besides what failed.
const UNCHECKED: &str = "What your account may do could not be checked.";

/// While the code host does not tell of a person, their presses on a public
/// factory are refused as its page is for them, signed in.
#[tokio::test]
async fn a_press_on_a_public_factory_is_refused_while_its_page_is() {
    let s = &standing_server(false).await;
    with_milestones(s);
    s.fake.site.tell("jules", Some(SILENT));
    let ticket = format!("/api/{MANAGED}/ticket/398");
    let page = s.ask("GET", &ticket, Some(&s.jules), None).await;
    assert_eq!(page.0, 503, "{}", page.1);
    for (press, body) in [
        (format!("{ticket}/act"), note()),
        (format!("{ticket}/act"), json!({"kind": "top"})),
        (
            format!("/factory/{MANAGED}/milestones"),
            json!({"action": "patch"}),
        ),
    ] {
        let got = s.ask("POST", &press, Some(&s.jules), Some(body)).await;
        assert_eq!(got.0, page.0, "{press}");
        assert!(got.1.contains(UNCHECKED), "{press}: {}", got.1);
    }
    assert!(s.fake.writes().is_empty());
}

// --- the door of a press (`App::may_begin`) ----------------------------------

/// The presses the door stands before: the page's own read, the press, and the
/// press's path on the socket.
fn doors(n: u64) -> [(String, String, String); 2] {
    let ticket = format!("/api/{MANAGED}/ticket/{n}");
    let plans = format!("/factory/{MANAGED}/milestones");
    [
        (
            ticket.clone(),
            format!("{ticket}/act"),
            format!("/v1/f/{MANAGED}/ticket/{n}/act"),
        ),
        (
            format!("{plans}.json"),
            plans,
            format!("/v1/f/{MANAGED}/milestones"),
        ),
    ]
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
        note(),
        json!({"issue": 398, "choice": "retry", "by": "jules"}),
        json!({"action": "patch"}),
        json!({"action": "pull", "epic": 405, "into": "next"}),
        json!({"action": "drop", "milestone": 1}),
        json!("no press"),
    ]
}

/// A press by one who may not read the repository, and by one the code host
/// does not tell of, is answered as the page is for them, the second in words of
/// its own ([`UNCHECKED`]), whatever is pressed and whether the ticket is there or
/// not. It is answered before the body is read, but for a press on a ticket in
/// doubt, whose body may be a note that was posted before. Nothing is asked of
/// GitHub as the App, no pass is woken, and the work order stays. One who may read
/// presses.
#[tokio::test]
async fn a_press_is_refused_as_its_page_is() {
    let server = Arc::new(standing_server(true).await);
    let s = &*server;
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
    for (login, who, want) in [("teammate", &s.mate, 403), ("jules", &s.jules, 503)] {
        // #777 is no ticket.
        for n in [398, 777] {
            for (page, press, inside) in doors(n) {
                let at = format!("{login}, {press}");
                let (status, says) = s.ask("GET", &page, Some(who), None).await;
                assert_eq!(status, want, "{at}: {says}");
                let kind = if want == 403 {
                    "not-a-reader"
                } else {
                    "unsure"
                };
                assert!(says.contains(&format!(":{kind}\"")), "{at}: {says}");
                let before = (s.fake.reads(n), ours(s));
                match head_alone(s, &inside, who).await {
                    None if want == 503 && press.ends_with("/act") => {}
                    Some(a) if a.starts_with(&format!("HTTP/1.1 {want} ")) => {}
                    a => wrong.push(format!("{at}: the head alone is answered {a:?}")),
                }
                let mut sent = tokio::task::JoinSet::new();
                for body in presses() {
                    let s = Arc::clone(&server);
                    let (press, who) = (press.clone(), who.clone());
                    sent.spawn(async move {
                        let one = Some(body.clone());
                        (body, s.ask("POST", &press, Some(&who), one).await)
                    });
                }
                for (body, got) in sent.join_all().await {
                    let as_wanted = match want {
                        503 => got.1.contains(UNCHECKED),
                        _ => got.1 == says,
                    };
                    if got.0 != status || !as_wanted {
                        wrong.push(format!("{at} {body}: {} {}", got.0, got.1));
                    }
                }
                let after = (s.fake.reads(n), ours(s));
                if after != before {
                    wrong.push(format!("{at}: read {before:?} became {after:?}"));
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
    for (press, body) in [
        (
            format!("/api/{MANAGED}/ticket/400/act"),
            json!({"kind": "top"}),
        ),
        (
            format!("/factory/{MANAGED}/milestones"),
            json!({"action": "patch", "version": "1.0.0"}),
        ),
    ] {
        let got = s.ask("POST", &press, Some(&s.reader), Some(body)).await;
        assert_eq!(got.0, 409, "{press}: {}", got.1);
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
    let s = &standing_server(false).await;
    with_milestones(s);
    s.app.set_known(workshop_sync::Known {
        factories: [MANAGED.to_owned()].into(),
        ..Default::default()
    });
    let presses = [
        ("/api/F/ticket/398/act", note(), 200),
        ("/api/F/ticket/398/act", json!({"kind": "top"}), 200),
        // The door let it through: there is no release yet to patch.
        (
            "/factory/F/milestones",
            json!({"action": "patch", "version": "1.0.0"}),
            409,
        ),
    ];
    let press = async |handle: &str, f: &str, i: usize| {
        let path = presses[i].0.replace("/F/", &format!("/{f}/"));
        s.ask("POST", &path, Some(handle), Some(presses[i].1.clone()))
            .await
    };
    let refused = async |handle: &str, why: &str| {
        for (i, p) in presses.iter().enumerate() {
            let here = press(handle, MANAGED, i).await;
            assert_eq!(here.0, 404, "{why}, {}: {}", p.0, here.1);
            assert!(here.1.contains(NOTHING), "{why}, {}: {}", p.0, here.1);
            assert_eq!(here, press(handle, "acme-none", i).await, "{why}, {}", p.0);
        }
    };
    refused(&s.jules, "no list").await;
    labellers(s, "");
    refused(&s.jules, "a list of nobody").await;
    labellers(s, "mona JuleS");
    refused(&s.mate, "not on the list").await;
    assert_eq!(s.fake.reads(398), 0);
    assert!(s.fake.writes().is_empty());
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
    let mut c = s.doors.socket_line().await;
    c.write_all(bytes.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(10), c.read_to_end(&mut out)).await;
    read.expect("the connection closes").unwrap();
    let out = String::from_utf8_lossy(&out).into_owned();
    let heads = out.split("HTTP/1.1 ").skip(1);
    heads.map(|h| h[..3].parse().unwrap()).collect()
}

/// A note as raw bytes, for the sign-in of the handle `who`.
fn raw_note(method: &str, path: &str, more: &str, who: &str) -> String {
    let body = note().to_string();
    format!(
        "{method} {path} HTTP/1.1\r\nhost: ui.sock\r\n{more}x-industry-person: {who}\r\n\
         content-length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// Another method, a doubled slash or a second host is no way to a press: a
/// person who may not read has none taken, and nothing is left of it.
#[tokio::test]
async fn an_odd_request_is_no_press() {
    let s = standing_server(true).await;
    let act = format!("/v1/f/{MANAGED}/ticket/398/act");
    let doubled = [act.replace("/act", "//act"), format!("/{act}")];
    let close = "connection: close\r\n";
    let second = format!("{close}host: {LANDING}\r\n");
    for (method, path, more, want) in [
        ("PUT", &act, close, 405),
        ("PATCH", &act, close, 405),
        ("OPTIONS", &act, close, 405),
        ("POST", &doubled[0], close, 404),
        ("POST", &doubled[1], close, 404),
        ("POST", &act, &second, 403),
    ] {
        let got = statuses_of(&s, &raw_note(method, path, more, &s.mate)).await;
        assert_eq!(got, [want], "{method} {path} {more}");
    }
    assert_eq!((s.fake.reads(398), s.fake.writes().len()), (0, 0));
}

/// Two people on one connection are each asked for: the first may read, and
/// the second is refused.
#[tokio::test]
async fn each_press_on_one_connection_asks_for_its_own_person() {
    let s = standing_server(true).await;
    let act = format!("/v1/f/{MANAGED}/ticket/398/act");
    let both = raw_note("POST", &act, "", &s.reader)
        + &raw_note("POST", &act, "connection: close\r\n", &s.mate);
    assert_eq!(statuses_of(&s, &both).await, [200, 403]);
    assert_eq!(s.fake.writes().len(), 1);
}

/// A cut hold's note at the code host is known by its id, whatever its words
/// are by now, where the number of its author does not speak against it. The
/// row names the login alone, so that both sign-ins find it.
#[tokio::test]
async fn a_cut_holds_note_is_known_by_its_id_and_its_authors_number() {
    let old = Whose {
        login: "reader",
        account: "",
    };
    for (number, notes) in [("id-reader", 1), ("", 1), ("22", 2)] {
        let s = server().await;
        let hold = json!({"kind": "hold", "reason": "not yet"});
        let (status, why) = s.act(&s.reader, MANAGED, 398, hold.clone()).await;
        assert_eq!(status, 502, "{why}");
        let mut cut = s.store.cut(MANAGED, 398, who("reader")).unwrap().unwrap();
        let item = ports_fake::item(&s.fake.site, 398);
        let last = item.ticket_comments().items.last().unwrap().id.clone();
        assert_eq!(cut.posted.as_deref(), Some(last.as_str()));
        // The note was edited there since: its words do not find it.
        cut.note = Some("Other words.".to_owned());
        s.store.clear_cut(MANAGED, 398, who("reader")).unwrap();
        s.store.set_cut(MANAGED, 398, old, &cut, seconds()).unwrap();
        let db = rusqlite::Connection::open(s._dir.path().join("chat.db")).unwrap();
        let done = db.execute("UPDATE cut_presses SET login = 'reader'", []);
        assert_eq!(done.unwrap(), 1);
        reader_may_write(&s);
        let next = s.session_of("reader", number);
        let (status, view) = s.act(&next, MANAGED, 398, hold).await;
        assert_eq!(status, 200, "{number:?}: {view}");
        let writes = s.fake.writes();
        assert_eq!(writes.len(), notes, "{number:?}: {writes:?}");
        let ready = queue::ticket::mark_of("tehas:ready");
        assert!(!marks_of(&s, 398).contains(&ready), "{number:?}");
    }
}

// --- at the old address ------------------------------------------------------

/// The two rules below are the Interface's by now. Until the one that industry pins
/// has a test of them they ask the old web server, with the cookie of a sign-in of
/// jules: the address and that cookie.
async fn old_address(s: &Server) -> (std::net::SocketAddr, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(s.app.clone().serve(listener));
    let jules = person("jules", "tok-jules");
    s.fake.sign_in(&jules);
    let id = s.auth.open_session(jules, seconds()).unwrap();
    (addr, format!("{HOST_COOKIE}={id}"))
}

/// A script elsewhere reads nothing: no answer names another origin as one that
/// may read it.
#[tokio::test]
async fn a_read_is_lent_to_no_other_origin() {
    let s = server_on("https://industry.example.org", true).await;
    let (addr, cookie) = old_address(&s).await;
    for (host, path) in [
        ("acme-web-host.example.org", "/api/ticket/398"),
        ("acme-web-host.example.org", "/ticket/398"),
        (LANDING, "/api/acme-web/ticket/398"),
        (LANDING, "/f/acme-web/t/398"),
    ] {
        for origin in [
            "https://acme-web.example.org",
            "https://uat-7.acme-web.example.org",
        ] {
            let line = TcpStream::connect(addr).await.unwrap();
            let with = [("cookie", cookie.as_str()), ("origin", origin)];
            let got = send(line, ("GET", host, path), &with, Full::new(Bytes::new())).await;
            assert_eq!(got.status(), 200, "{host}{path}");
            let lent = |k: &hyper::header::HeaderName| k.as_str().starts_with("access-control-");
            assert!(!got.headers().keys().any(lent), "{host}{path}: {got:?}");
        }
    }
}

/// The name of a factory and the number of a ticket are read as the raw path
/// spells them.
#[tokio::test]
async fn the_shell_ticket_page_goes_by_the_address_as_it_is_spelled() {
    let s = server_on("https://industry.example.org", true).await;
    let (addr, cookie) = old_address(&s).await;
    for (path, want) in [
        ("/f/acme-web/t/398", 200),
        ("/f/ACME-WEB/t/398", 404),
        ("/f/acme%2Dweb/t/398", 404),
        ("/f/acme-web/t/%33%39%38", 400),
        ("/f/acme-web/t/398x", 400),
    ] {
        let line = TcpStream::connect(addr).await.unwrap();
        let with = [("cookie", cookie.as_str())];
        let got = send(line, ("GET", LANDING, path), &with, Full::new(Bytes::new())).await;
        assert_eq!(got.status(), want, "{path}");
    }
}
