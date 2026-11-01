//! A visitor's press, through the server, a real gate and a fake GitHub: the
//! one write this service makes.

#[path = "../../mcp/tests/fake/mod.rs"]
mod fake_mcp;

mod fake;

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use concierge::config::Config;
use concierge::draft::filed_body;
use concierge::gate::State;
use concierge::github::{Anonymous, Filer, LABEL, Unfiled};
use concierge::limits::Refusal;
use concierge::model::{Answer, Call, Failure, Model};
use concierge::reach::Live;
use concierge::store::{self, Secret, Store};
use concierge::web::{App, Log, Options, wall_clock};
use fake_mcp::Script;
use serde_json::{Value, json};
use settings::ConciergeApp;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const F: &str = "acme-web";
const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const REPO: &str = "/repos/acme/web";
const ISSUES: &str = "/repos/acme/web/issues";
const TOKENS: &str = "/app/installations/2/access_tokens";
const TOKEN: &str = "ghs_a-token-of-the-fake";
const FILED_URL: &str = "https://github.com/acme/web/issues/77";
const HEADER: &str = "x-visitor";
const ADDRESS: &str = "203.0.113.7";

static NEXT: AtomicU64 = AtomicU64::new(0);

fn app() -> ConciergeApp {
    ConciergeApp {
        id: 1,
        installation: 2,
        login: "acme-concierge[bot]".to_owned(),
    }
}

fn config(mcp_url: &str, app: Option<&ConciergeApp>) -> Config {
    serde_json::from_value(json!({
        "concierge": {
            "listen": "127.0.0.1:8491",
            "url": "https://concierge.example.org",
            "address_header": HEADER,
            "label": "Ask the concierge",
            "model": "a-model",
            "pool": "main",
            "app": app,
            "limits": {
                "tokens_per_day": 500_000,
                "conversations_per_day": 100,
                "filed_per_day": 5,
                "messages_per_conversation": 12,
            },
            "factories": {
                F: {
                    "repo": "acme/web",
                    "dashboard": "https://acme-web.example.org",
                    "mcp_url": mcp_url,
                    "managed": true,
                },
            },
        },
        "gateway_url": "http://gateway.example.org:8490",
    }))
    .unwrap()
}

/// A model that says what the test wrote, then "a reply".
#[derive(Default)]
struct Scripted {
    answers: Mutex<VecDeque<Answer>>,
}

impl Model for Scripted {
    async fn ask(&self, _messages: &[Value], _tools: &[Value]) -> Result<Answer, Failure> {
        let next = self.answers.lock().unwrap().pop_front();
        Ok(next.unwrap_or_else(|| Answer {
            text: Some("a reply".to_owned()),
            calls: Vec::new(),
            tokens: 100,
            cut: false,
        }))
    }
}

fn calls(calls: &[(&str, Value)]) -> Answer {
    Answer {
        text: None,
        calls: calls
            .iter()
            .enumerate()
            .map(|(i, (name, args))| Call {
                id: format!("c{i}"),
                name: (*name).to_owned(),
                args: args.clone(),
            })
            .collect(),
        tokens: 100,
        cut: false,
    }
}

struct Site {
    port: u16,
    store: Arc<Store>,
    live: Arc<Live>,
    github: fake::Fake,
    logs: Arc<Mutex<Vec<String>>>,
    dir: PathBuf,
    _mcp: fake_mcp::Fake,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn now() -> i64 {
    wall_clock()()
}

struct Got {
    status: u16,
    body: String,
}

impl Got {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }
}

async fn request(port: u16, method: &str, path: &str, extra: &str, body: &str) -> Got {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: concierge.example.org\r\n\
         Content-Length: {}\r\n{extra}\r\n{body}",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes).await;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Got {
        status,
        body: body.to_owned(),
    }
}

async fn start_with(github_app: Option<ConciergeApp>, script: Vec<Answer>) -> Site {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("concierge-filing-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(Store::open(&dir.join("concierge.db")).unwrap());

    let github = fake::start();
    github.set(REPO, 200, &json!({"private": false}));
    github.set(TOKENS, 201, &json!({"token": TOKEN}));
    github.set(ISSUES, 201, &json!({"number": 77, "html_url": FILED_URL}));
    let mcp = fake_mcp::start(
        Script::default()
            .tool(
                "factory_status",
                json!({"repo": "acme/web", "paused": false}),
            )
            .tool("factory_issues", json!({})),
    );
    let config = config(&mcp.url, github_app.as_ref());
    let keys = BTreeMap::from([(F.to_owned(), fake_mcp::KEY.to_owned())]);
    let live = Arc::new(Live::at(&config, keys, Anonymous::new_at(&github.url)).unwrap());
    live.check(now()).await;
    assert!(matches!(live.state(F), State::Open { .. }));

    let logs = Arc::new(Mutex::new(Vec::new()));
    let log: Log = {
        let logs = Arc::clone(&logs);
        Arc::new(move |line: &str| logs.lock().unwrap().push(line.to_owned()))
    };
    let filer = github_app.map(|a| Filer::new_at(&github.url, &a, KEY.to_owned()));
    let model = Arc::new(Scripted {
        answers: Mutex::new(script.into()),
    });
    let server = App::with(
        config,
        Arc::clone(&store),
        model,
        Arc::clone(&live),
        wall_clock(),
        Options {
            log,
            filer,
            ..Options::default()
        },
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(server.serve(listener));
    Site {
        port,
        store,
        live,
        github,
        logs,
        dir,
        _mcp: mcp,
    }
}

async fn start() -> Site {
    start_with(Some(app()), Vec::new()).await
}

fn hash(address: &str, store: &Store) -> String {
    store.address(store::day(now()), address).unwrap()
}

impl Site {
    /// A conversation from `address`, with drafts, and its secret. It is made
    /// in the store, as what is tested here starts at the press.
    fn chat(&self, address: &str, drafts: &[(&str, &str)]) -> (String, i64) {
        let secret = Secret::new().unwrap();
        let hashed = hash(address, &self.store);
        let id = self
            .store
            .open_conversation(F, &Secret::hash(secret.text()), &hashed, now())
            .unwrap();
        for (title, body) in drafts {
            self.store
                .add_draft(id, title, body, now())
                .unwrap()
                .unwrap();
        }
        (secret.text().to_owned(), id)
    }

    fn one_draft(&self, address: &str) -> (String, i64) {
        self.chat(address, &[("A title", "A body.")])
    }

    async fn press_from(&self, secret: Option<&str>, draft: &str, address: &str) -> Got {
        let auth = secret.map_or_else(String::new, |s| format!("Authorization: Bearer {s}\r\n"));
        let extra = format!("{auth}{HEADER}: {address}\r\n");
        let path = format!("/f/{F}/drafts/{draft}/file");
        request(self.port, "POST", &path, &extra, "").await
    }

    async fn press(&self, secret: &str) -> Got {
        self.press_from(Some(secret), "1", ADDRESS).await
    }

    async fn draft_line(&self, secret: &str) -> Value {
        let extra = format!("Authorization: Bearer {secret}\r\n");
        let path = format!("/f/{F}/lines?after=0");
        let got = request(self.port, "GET", &path, &extra, "").await;
        assert_eq!(got.status, 200, "{}", got.body);
        let lines = got.json()["lines"].as_array().unwrap().clone();
        lines.into_iter().find(|l| l["kind"] == "draft").unwrap()
    }

    fn filed(&self, conversation: i64, id: i64) -> Option<String> {
        self.store.draft(conversation, id).unwrap().unwrap().filed
    }

    fn counted(&self, address: &str) -> (u32, u32) {
        let c = self
            .store
            .count(F, None, &hash(address, &self.store), now())
            .unwrap();
        (c.address_filed, c.factory_filed)
    }

    fn posts(&self) -> usize {
        self.github.asked(ISSUES)
    }

    fn posted(&self) -> Value {
        let seen = self.github.seen();
        let post = seen.iter().find(|s| s.path == ISSUES).unwrap();
        serde_json::from_str(&post.body).unwrap()
    }
}

fn refused(got: &Got, status: u16, word: &str) {
    assert_eq!(got.status, status, "{}", got.body);
    assert_eq!(got.json()["refused"], word, "{}", got.body);
}

// --- a press ------------------------------------------------------------------

#[tokio::test]
async fn press_files_the_stored_text() {
    let s = start().await;
    let (secret, id) = s.chat(ADDRESS, &[("A title", "A body with `@alice`, stored.")]);
    let got = s.press(&secret).await;
    assert_eq!(got.status, 201, "{}", got.body);
    assert_eq!(got.json(), json!({"url": FILED_URL}));

    assert_eq!(
        s.posted(),
        json!({
            "title": "A title",
            "body": filed_body("A body with `@alice`, stored."),
            "labels": ["concierge"],
        })
    );
    assert_eq!(s.filed(id, 1).as_deref(), Some(FILED_URL));
    assert_eq!(s.draft_line(&secret).await["file"], false);
    assert_eq!(s.counted(ADDRESS), (1, 1));
    let stats = s.store.stats(store::day(now())).unwrap();
    assert_eq!(stats["factories"][F]["filed"], 1);
}

#[tokio::test]
async fn the_model_cannot_file() {
    let draft = json!({"title": "A title", "body": "A body."});
    let script = vec![
        calls(&[
            ("propose_issue", draft.clone()),
            ("file_issue", json!({"id": 1})),
            ("file", json!({"draft": 1})),
        ]),
        calls(&[
            ("propose_issue", draft.clone()),
            ("create_issue", json!({"title": "x", "body": "y"})),
        ]),
        calls(&[("propose_issue", draft)]),
    ];
    let s = start_with(Some(app()), script).await;
    let extra = format!("Content-Type: application/json\r\n{HEADER}: {ADDRESS}\r\n");
    let body = json!({"text": "please file this"}).to_string();
    let path = format!("/f/{F}/messages");
    let got = request(s.port, "POST", &path, &extra, &body).await;
    assert_eq!(got.status, 202, "{}", got.body);
    let secret = got.json()["secret"].as_str().unwrap().to_owned();

    for _ in 0..200 {
        let id = s
            .store
            .conversation(F, &Secret::hash(&secret))
            .unwrap()
            .unwrap()
            .id;
        let text = s.store.lines(id, 0, 100).unwrap();
        if text.iter().any(|l| l.text == "a reply") {
            let drafts = text.iter().filter(|l| l.draft.is_some()).count();
            assert_eq!(drafts, 3);
            assert_eq!(s.github.asked(TOKENS), 0);
            assert_eq!(s.posts(), 0);
            let c = s.store.conversation_by_id(F, id).unwrap().unwrap();
            assert!(!c.filed);
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the turn did not end");
}

#[tokio::test]
async fn the_token_is_for_one_repository_and_issues_write() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    assert_eq!(s.press(&secret).await.status, 201);

    let seen = s.github.seen();
    let mint = seen.iter().find(|r| r.path == TOKENS).unwrap();
    let body: Value = serde_json::from_str(&mint.body).unwrap();
    assert_eq!(
        body,
        json!({"repositories": ["web"], "permissions": {"issues": "write"}})
    );
    // The app's own word, a signed JSON Web Token, is what asks for it.
    let jwt = mint.headers["authorization"]
        .strip_prefix("Bearer ")
        .unwrap();
    assert_eq!(jwt.split('.').count(), 3);
    let post = seen.iter().find(|r| r.path == ISSUES).unwrap();
    assert_eq!(post.headers["authorization"], format!("Bearer {TOKEN}"));
}

#[tokio::test]
async fn each_filing_mints_its_own_token() {
    let s = start().await;
    let (one, _) = s.one_draft(ADDRESS);
    let (two, _) = s.one_draft(ADDRESS);
    assert_eq!(s.press(&one).await.status, 201);
    assert_eq!(s.press(&two).await.status, 201);
    assert_eq!(s.github.asked(TOKENS), 2);
}

#[tokio::test]
async fn the_token_goes_nowhere_but_the_post() {
    let s = start().await;
    let (secret, id) = s.one_draft(ADDRESS);
    let got = s.press(&secret).await;
    assert_eq!(got.status, 201);
    assert!(!got.body.contains(TOKEN));
    assert!(s.logs.lock().unwrap().iter().all(|l| !l.contains(TOKEN)));
    let lines = serde_json::to_string(&s.store.lines(id, 0, 100).unwrap()).unwrap();
    assert!(!lines.contains(TOKEN));
    assert!(!s.filed(id, 1).unwrap().contains(TOKEN));
    for name in ["concierge.db", "concierge.db-wal"] {
        if let Ok(bytes) = fs::read(s.dir.join(name)) {
            let held = bytes.windows(TOKEN.len()).any(|w| w == TOKEN.as_bytes());
            assert!(!held, "{name} holds the token");
        }
    }
    let line = s.draft_line(&secret).await;
    assert!(!line.to_string().contains(TOKEN));
}

#[tokio::test]
async fn logs_say_the_factory_and_a_word() {
    let s = start().await;
    let (secret, _) = s.chat(ADDRESS, &[("A private title", "A private body.")]);
    assert_eq!(s.press(&secret).await.status, 201);
    let logs = s.logs.lock().unwrap().clone();
    assert!(logs.iter().any(|l| l == &format!("{F} filed")), "{logs:?}");
    for line in &logs {
        for held in ["A private", ADDRESS, &secret, "issues/77"] {
            assert!(!line.contains(held), "{line}");
        }
    }
}

// --- the check just before ----------------------------------------------------

#[tokio::test]
async fn filing_rechecks_visibility() {
    let s = start().await;
    let (secret, id) = s.one_draft(ADDRESS);
    s.github.set(REPO, 200, &json!({"private": true}));
    refused(&s.press(&secret).await, 403, "closed");
    assert_eq!(s.github.asked(TOKENS), 0);
    assert_eq!(s.posts(), 0);
    assert!(matches!(
        s.live.state(F),
        State::Closed { ref why, .. } if why == "private"
    ));
    assert_eq!(s.filed(id, 1), None);
    assert_eq!(s.counted(ADDRESS), (0, 0));
}

#[tokio::test]
async fn a_repository_gone_from_sight_closes_too() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    s.github.set(REPO, 404, &json!({}));
    refused(&s.press(&secret).await, 403, "closed");
    assert_eq!(s.posts(), 0);
    assert!(matches!(s.live.state(F), State::Closed { .. }));
}

#[tokio::test]
async fn a_doubt_about_visibility_posts_nothing_and_can_be_tried_again() {
    let s = start().await;
    let (secret, id) = s.one_draft(ADDRESS);
    s.github.set_raw(REPO, 500, "no", &[]);
    refused(&s.press(&secret).await, 403, "closed");
    assert_eq!(s.github.asked(TOKENS), 0);
    assert_eq!(s.posts(), 0);
    assert_eq!(s.filed(id, 1), None);
    assert_eq!(s.counted(ADDRESS), (0, 0));

    // A doubt is for this filing. It leaves the reads to the gate.
    assert!(matches!(s.live.state(F), State::Open { .. }));
    s.github.set(REPO, 200, &json!({"private": false}));
    assert_eq!(s.press(&secret).await.status, 201);
}

#[tokio::test]
async fn a_closed_gate_asks_github_nothing() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    s.github.set(REPO, 404, &json!({}));
    s.live.check(now()).await;
    let asked = s.github.asked(REPO);
    refused(&s.press(&secret).await, 403, "closed");
    assert_eq!(s.github.asked(REPO), asked);
    assert_eq!(s.posts(), 0);
}

#[tokio::test]
async fn a_press_past_a_limit_costs_github_nothing() {
    let s = start().await;
    let day = store::day(now());
    for _ in 0..5 {
        s.store
            .note_filed(F, &hash(ADDRESS, &s.store), day)
            .unwrap();
    }
    let (secret, _) = s.one_draft("203.0.113.8");
    let asked = s.github.asked(REPO);
    assert_eq!(
        s.press_from(Some(&secret), "1", "203.0.113.8").await.status,
        429
    );
    assert_eq!(s.github.asked(REPO), asked);
}

// --- the limits ---------------------------------------------------------------

#[tokio::test]
async fn five_a_day_per_factory() {
    let s = start().await;
    for i in 0..5 {
        let address = format!("203.0.113.{}", 10 + i);
        let (secret, _) = s.one_draft(&address);
        let got = s.press_from(Some(&secret), "1", &address).await;
        assert_eq!(got.status, 201, "{}", got.body);
    }
    let (secret, id) = s.one_draft("203.0.113.20");
    let got = s.press_from(Some(&secret), "1", "203.0.113.20").await;
    refused(&got, 429, "factory-day");
    assert_eq!(s.posts(), 5);
    assert_eq!(s.filed(id, 1), None);
    let stats = s.store.stats(store::day(now())).unwrap();
    assert_eq!(stats["factories"][F]["refusals"]["factory-day"], 1);
}

#[tokio::test]
async fn two_a_day_per_address() {
    let s = start().await;
    let (one, _) = s.one_draft(ADDRESS);
    let (two, _) = s.one_draft(ADDRESS);
    let (three, _) = s.one_draft(ADDRESS);
    assert_eq!(s.press(&one).await.status, 201);
    assert_eq!(s.press(&two).await.status, 201);
    refused(&s.press(&three).await, 429, "address-conversations");
    assert_eq!(s.posts(), 2);
}

#[tokio::test]
async fn one_per_conversation() {
    let s = start().await;
    let (secret, id) = s.chat(ADDRESS, &[("One", "A."), ("Two", "B.")]);
    assert_eq!(s.press(&secret).await.status, 201);
    let again = s.press(&secret).await;
    assert_eq!(again.status, 409, "{}", again.body);
    let other = s.press_from(Some(&secret), "2", ADDRESS).await;
    assert_eq!(other.status, 409, "{}", other.body);
    assert_eq!(s.posts(), 1);
    assert_eq!(s.filed(id, 2), None);
    assert_eq!(s.counted(ADDRESS), (1, 1));
}

// --- two presses at once ------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_presses_at_once_file_one_issue() {
    let s = start().await;
    // GitHub takes its time, so the second press lands during the first.
    s.github.delay(ISSUES, Duration::from_millis(100));
    for round in 0..5 {
        let address = format!("203.0.113.{}", 50 + round);
        let (secret, id) = s.one_draft(&address);
        let before = s.posts();
        let (a, b) = tokio::join!(
            s.press_from(Some(&secret), "1", &address),
            s.press_from(Some(&secret), "1", &address),
        );
        let mut statuses = [a.status, b.status];
        statuses.sort_unstable();
        assert_eq!(statuses, [201, 409], "{} {}", a.body, b.body);
        assert_eq!(s.posts(), before + 1);
        assert_eq!(s.filed(id, 1).as_deref(), Some(FILED_URL));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_drafts_of_one_chat_at_once_file_one_issue() {
    let s = start().await;
    s.github.delay(ISSUES, Duration::from_millis(100));
    let (secret, id) = s.chat(ADDRESS, &[("One", "A."), ("Two", "B.")]);
    let (a, b) = tokio::join!(
        s.press_from(Some(&secret), "1", ADDRESS),
        s.press_from(Some(&secret), "2", ADDRESS),
    );
    let mut statuses = [a.status, b.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 409], "{} {}", a.body, b.body);
    assert_eq!(s.posts(), 1);
    let filed = [s.filed(id, 1), s.filed(id, 2)];
    assert_eq!(filed.iter().flatten().count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn presses_at_once_stay_within_the_address_limit() {
    let s = start().await;
    s.github.delay(ISSUES, Duration::from_millis(100));
    let chats: Vec<String> = (0..8).map(|_| s.one_draft(ADDRESS).0).collect();
    let mut tasks = Vec::new();
    for secret in chats {
        let port = s.port;
        tasks.push(tokio::spawn(async move {
            let auth = format!("Authorization: Bearer {secret}\r\n{HEADER}: {ADDRESS}\r\n");
            let path = format!("/f/{F}/drafts/1/file");
            request(port, "POST", &path, &auth, "").await.status
        }));
    }
    let mut filed = 0;
    for t in tasks {
        let status = t.await.unwrap();
        assert!(matches!(status, 201 | 429), "{status}");
        filed += usize::from(status == 201);
    }
    assert_eq!(filed, 2);
    assert_eq!(s.posts(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn presses_at_once_stay_within_the_factory_limit() {
    let s = start().await;
    s.github.delay(ISSUES, Duration::from_millis(100));
    let mut tasks = Vec::new();
    for i in 0..12 {
        let address = format!("203.0.113.{}", 30 + i);
        let (secret, _) = s.one_draft(&address);
        let port = s.port;
        tasks.push(tokio::spawn(async move {
            let auth = format!("Authorization: Bearer {secret}\r\n{HEADER}: {address}\r\n");
            let path = format!("/f/{F}/drafts/1/file");
            request(port, "POST", &path, &auth, "").await.status
        }));
    }
    let mut filed = 0;
    for t in tasks {
        filed += usize::from(t.await.unwrap() == 201);
    }
    assert_eq!(filed, 5);
    assert_eq!(s.posts(), 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_visitor_who_leaves_does_not_undo_the_filing() {
    let s = start().await;
    s.github.delay(ISSUES, Duration::from_millis(200));
    let (secret, id) = s.one_draft(ADDRESS);
    let mut stream = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
    let head = format!(
        "POST /f/{F}/drafts/1/file HTTP/1.1\r\nHost: concierge.example.org\r\n\
         Content-Length: 0\r\nAuthorization: Bearer {secret}\r\n{HEADER}: {ADDRESS}\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(stream);

    for _ in 0..200 {
        if s.filed(id, 1).is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(s.filed(id, 1).as_deref(), Some(FILED_URL));
    assert_eq!(s.posts(), 1);
    assert_eq!(s.press(&secret).await.status, 409);
    assert_eq!(s.posts(), 1);
}

// --- who may press ------------------------------------------------------------

#[tokio::test]
async fn someone_elses_draft_is_404() {
    let s = start().await;
    let (_owner, id) = s.one_draft(ADDRESS);
    let (stranger, _) = s.chat("203.0.113.8", &[]);
    let got = s.press_from(Some(&stranger), "1", "203.0.113.8").await;
    assert_eq!(got.status, 404, "{}", got.body);
    assert_eq!(s.posts(), 0);
    assert_eq!(s.filed(id, 1), None);
    assert_eq!(s.counted("203.0.113.8"), (0, 0));
}

#[tokio::test]
async fn a_draft_that_is_not_there_is_404() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    for id in ["2", "0", "-1", "x", "99999999999999999999"] {
        let got = s.press_from(Some(&secret), id, ADDRESS).await;
        assert_eq!(got.status, 404, "{id}: {}", got.body);
    }
    assert_eq!(s.posts(), 0);
}

#[tokio::test]
async fn a_press_needs_a_secret() {
    let s = start().await;
    s.one_draft(ADDRESS);
    assert_eq!(s.press_from(None, "1", ADDRESS).await.status, 401);
    assert_eq!(
        s.press_from(Some("nothing"), "1", ADDRESS).await.status,
        401
    );
    assert_eq!(s.posts(), 0);
}

#[tokio::test]
async fn a_get_files_nothing() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    let auth = format!("Authorization: Bearer {secret}\r\n");
    let got = request(s.port, "GET", &format!("/f/{F}/drafts/1/file"), &auth, "").await;
    assert_eq!(got.status, 404);
    assert_eq!(s.posts(), 0);
}

#[tokio::test]
async fn a_body_past_the_limit_is_refused() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    let auth = format!("Authorization: Bearer {secret}\r\n{HEADER}: {ADDRESS}\r\n");
    let large = "x".repeat(concierge::web::BODY_MAX + 1);
    let got = request(
        s.port,
        "POST",
        &format!("/f/{F}/drafts/1/file"),
        &auth,
        &large,
    )
    .await;
    assert_eq!(got.status, 413);
    assert_eq!(s.posts(), 0);
}

// --- GitHub says no -----------------------------------------------------------

#[tokio::test]
async fn github_refusal_leaves_the_draft() {
    let s = start().await;
    let (secret, id) = s.one_draft(ADDRESS);
    let words = "secret words of github";
    s.github.set(ISSUES, 403, &json!({"message": words}));
    let got = s.press(&secret).await;
    assert_eq!(got.status, 502, "{}", got.body);
    assert!(got.json()["error"].is_string());
    assert!(!got.body.contains(words));

    assert_eq!(s.filed(id, 1), None);
    assert_eq!(s.counted(ADDRESS), (0, 0));
    assert_eq!(s.draft_line(&secret).await["file"], true);

    s.github.set(ISSUES, 201, &json!({"html_url": FILED_URL}));
    assert_eq!(s.press(&secret).await.status, 201);
    assert_eq!(s.filed(id, 1).as_deref(), Some(FILED_URL));
    assert_eq!(s.counted(ADDRESS), (1, 1));
}

#[tokio::test]
async fn presses_github_keeps_refusing_stop_at_the_address_rate() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    s.github.set(ISSUES, 403, &json!({"message": "no"}));
    let mut last = s.press(&secret).await;
    for _ in 0..12 {
        if last.status != 502 {
            break;
        }
        last = s.press(&secret).await;
    }
    refused(&last, 429, Refusal::AddressRate.word());
}

#[tokio::test]
async fn a_token_refused_leaves_the_draft() {
    let s = start().await;
    let (secret, id) = s.one_draft(ADDRESS);
    let words = "secret words of github";
    s.github.set(TOKENS, 401, &json!({"message": words}));
    let got = s.press(&secret).await;
    assert_eq!(got.status, 502, "{}", got.body);
    assert!(!got.body.contains(words));
    assert_eq!(s.posts(), 0);
    assert_eq!(s.filed(id, 1), None);
    assert_eq!(s.draft_line(&secret).await["file"], true);

    s.github.set(TOKENS, 201, &json!({"token": TOKEN}));
    assert_eq!(s.press(&secret).await.status, 201);
}

#[tokio::test]
async fn a_token_that_cannot_be_read_posts_nothing() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    for answer in [json!({}), json!({"token": ""}), json!({"token": 7})] {
        s.github.set(TOKENS, 201, &answer);
        assert_eq!(s.press(&secret).await.status, 502);
    }
    assert_eq!(s.posts(), 0);
}

/// An answer that does not say nothing was made. A second press could make a
/// second issue, so the claim stays and the link to GitHub is what is left.
#[tokio::test]
async fn an_unclear_answer_keeps_the_claim() {
    for (status, body) in [(500, json!({})), (502, json!({})), (201, json!({}))] {
        let s = start().await;
        let (secret, id) = s.one_draft(ADDRESS);
        s.github.set(ISSUES, status, &body);
        let got = s.press(&secret).await;
        assert_eq!(got.status, 502, "{}", got.body);
        assert!(got.json()["error"].is_string());
        assert_eq!(s.filed(id, 1), None);
        assert_eq!(s.counted(ADDRESS), (1, 1));

        let line = s.draft_line(&secret).await;
        assert_eq!(line["file"], false);
        assert!(line["link"].is_string());
        s.github.set(ISSUES, 201, &json!({"html_url": FILED_URL}));
        assert_eq!(s.press(&secret).await.status, 409);
        assert_eq!(s.posts(), 1);
    }
}

/// A reload has only what a read says, so a read says what became of a press.
#[tokio::test]
async fn a_line_keeps_the_link_of_a_filed_draft() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    let line = s.draft_line(&secret).await;
    assert_eq!(line["filed"], Value::Null);
    assert_eq!(line["unsure"], false);

    assert_eq!(s.press(&secret).await.status, 201);
    let line = s.draft_line(&secret).await;
    assert_eq!(line["filed"], FILED_URL);
    assert_eq!(line["file"], false);
    assert_eq!(line["unsure"], false);
}

#[tokio::test]
async fn a_draft_beside_the_filed_one_has_no_link() {
    let s = start().await;
    let (secret, _) = s.chat(ADDRESS, &[("One", "A body."), ("Two", "A body.")]);
    assert_eq!(s.press(&secret).await.status, 201);
    let extra = format!("Authorization: Bearer {secret}\r\n");
    let path = format!("/f/{F}/lines?after=1");
    let got = request(s.port, "GET", &path, &extra, "").await;
    let line = got.json()["lines"][0].clone();
    assert_eq!(line["title"], "Two");
    assert_eq!(line["filed"], Value::Null);
    assert_eq!(line["file"], false);
    assert_eq!(line["unsure"], false);
}

/// The claim is what says nobody knows, and it stays past a reload.
#[tokio::test]
async fn a_line_says_when_a_press_has_no_clear_answer() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    s.github.set(ISSUES, 500, &json!({}));
    assert_eq!(s.press(&secret).await.status, 502);
    let line = s.draft_line(&secret).await;
    assert_eq!(line["filed"], Value::Null);
    assert_eq!(line["file"], false);
    assert_eq!(line["unsure"], true);
}

#[tokio::test]
async fn a_read_during_a_press_says_nobody_knows_yet() {
    let s = start().await;
    let s = Arc::new(s);
    s.github.delay(ISSUES, Duration::from_millis(300));
    let (secret, _) = s.one_draft(ADDRESS);
    let pressing = {
        let (s, secret) = (Arc::clone(&s), secret.clone());
        tokio::spawn(async move { s.press(&secret).await.status })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    let line = s.draft_line(&secret).await;
    assert_eq!(line["file"], false);
    assert_eq!(line["unsure"], true);

    assert_eq!(pressing.await.unwrap(), 201);
    let line = s.draft_line(&secret).await;
    assert_eq!(line["filed"], FILED_URL);
    assert_eq!(line["unsure"], false);
}

#[tokio::test]
async fn a_claim_given_back_is_no_doubt() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    s.github.set(ISSUES, 422, &json!({}));
    assert_eq!(s.press(&secret).await.status, 502);
    let line = s.draft_line(&secret).await;
    assert_eq!(line["file"], true);
    assert_eq!(line["unsure"], false);
}

/// A doubt about the repository stops one press, not the chat.
#[tokio::test]
async fn a_doubt_leaves_a_read_and_a_message_open() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    s.github.set_raw(REPO, 500, "no", &[]);
    refused(&s.press(&secret).await, 403, "closed");
    assert_eq!(s.draft_line(&secret).await["file"], true);
    let extra = format!(
        "Authorization: Bearer {secret}\r\n{HEADER}: {ADDRESS}\r\n\
         Content-Type: application/json\r\n"
    );
    let path = format!("/f/{F}/messages");
    let got = request(s.port, "POST", &path, &extra, r#"{"text":"still here"}"#).await;
    assert_eq!(got.status, 202, "{}", got.body);
}

// --- no app -------------------------------------------------------------------

#[tokio::test]
async fn no_app_means_no_path() {
    let s = start_with(None, Vec::new()).await;
    let (secret, id) = s.one_draft(ADDRESS);
    let got = s.press(&secret).await;
    assert_eq!(got.status, 404, "{}", got.body);
    assert_eq!(s.draft_line(&secret).await["file"], false);
    assert_eq!(s.posts(), 0);
    assert_eq!(s.github.asked(TOKENS), 0);
    assert_eq!(s.filed(id, 1), None);
}

#[tokio::test]
async fn the_button_shows_when_the_path_works() {
    let s = start().await;
    let (secret, _) = s.one_draft(ADDRESS);
    assert_eq!(s.draft_line(&secret).await["file"], true);
    assert_eq!(s.press(&secret).await.status, 201);
}

// --- what goes to GitHub ------------------------------------------------------

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[tokio::test]
async fn only_one_label_in_the_crate() {
    assert_eq!(LABEL, "concierge");

    // What is sent, for a draft that asks for more.
    let s = start().await;
    let (secret, _) = s.chat(ADDRESS, &[("tehas:ready", "labels: tehas:ready")]);
    assert_eq!(s.press(&secret).await.status, 201);
    let posted = s.posted();
    assert_eq!(posted["labels"], json!([LABEL]));
    let mut keys: Vec<&String> = posted.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["body", "labels", "title"]);
    assert_eq!(s.github.asked(ISSUES), 1);
    let writes = s.github.seen();
    let other = writes.iter().filter(|r| !r.body.is_empty());
    let paths: Vec<&str> = other.map(|r| r.path.as_str()).collect();
    assert_eq!(paths, [TOKENS, ISSUES]);

    // What could be sent. `system.md` names tehas's labels for the model and
    // goes nowhere near GitHub, so only the code is read.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(!files.is_empty());
    let mut bodies = 0;
    for path in files {
        let text = fs::read_to_string(&path).unwrap();
        let at = path.display();
        assert!(!text.contains("tehas:"), "{at} holds a tehas label");
        assert!(!text.contains("/labels"), "{at} calls GitHub's labels");
        bodies += text.matches("\"labels\": [").count();
        assert!(
            !text.contains("\"labels\": [") || text.contains("\"labels\": [LABEL]"),
            "{at} sends another label"
        );
    }
    assert_eq!(bodies, 1);
}

#[test]
fn nothing_the_model_runs_can_name_the_filer() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in ["tools.rs", "turn.rs", "model.rs"] {
        let text = fs::read_to_string(root.join(file)).unwrap();
        for word in ["Filer", "filer", "recheck", "Gated"] {
            assert!(!text.contains(word), "{file} holds {word}");
        }
    }
}

// --- the Filer alone ----------------------------------------------------------

fn filer(github: &fake::Fake) -> Filer {
    Filer::new_at(&github.url, &app(), KEY.to_owned())
}

#[tokio::test]
async fn a_github_that_cannot_be_reached_refuses() {
    let down = Filer::new_at("http://127.0.0.1:1", &app(), KEY.to_owned());
    let got = down.file("acme/web", "T", "B", 1_793_000_000).await;
    assert_eq!(got, Err(Unfiled::Refused));
}

#[tokio::test]
async fn a_token_error_is_our_own_words() {
    let github = fake::start();
    let words = "secret words of github";
    github.set(TOKENS, 500, &json!({"message": words}));
    let said = filer(&github).token("acme/web", 1_793_000_000).await;
    assert!(!said.unwrap_err().contains(words));
}

#[tokio::test]
async fn a_repo_with_no_name_is_refused() {
    let github = fake::start();
    let said = filer(&github).token("acme", 1_793_000_000).await;
    assert!(said.is_err());
    assert!(github.seen().is_empty());
}
