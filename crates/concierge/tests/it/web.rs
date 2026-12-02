use crate::facts;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use concierge::assets;
use concierge::config::Config;
use concierge::limits::{
    CALLS_AT_ONCE, Refusal, TURNS_WAITING, WAITS_PER_ADDRESS, WAITS_PER_FACTORY,
};
use concierge::store::{self, Kind, Secret, Store};
use concierge::web::{App, BODY_MAX, CONNECTIONS, Clock, Log, Options};
use facts::FakeFacts;
use model_client::{Answer, Call, Failure, Model};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

/// Held by the two tests that hold [`CONNECTIONS`] connections open. Each
/// needs two descriptors per connection, so the pair at once would pass a
/// 1024 open-files limit (the factory sandbox's) with the other tests'.
static MANY_CONNECTIONS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const F: &str = "acme-web";
const OTHER: &str = "acme-site";
const HEADER: &str = "x-visitor";
const NOW: i64 = 20_000 * 86_400 + 100;
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
                   img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
                   frame-ancestors https://acme-web.example.org";

fn config() -> Config {
    serde_json::from_value(json!({
        "concierge": {
            "listen": "127.0.0.1:8491",
            "url": "https://concierge.example.org",
            "address_header": HEADER,
            "label": "Ask the concierge",
            "model": "a-model",
            "pool": "main",
            "limits": {
                "tokens_per_day": 500_000,
                "conversations_per_day": 100,
                "messages_per_conversation": 12,
            },
            "factories": {
                F: {
                    "repo": "acme/web",
                    "dashboard": "https://acme-web.example.org",
                    "mcp_url": "http://acme-web.example.org/mcp",
                    "managed": true,
                },
                OTHER: {
                    "repo": "acme/site",
                    "dashboard": "https://acme.example.org",
                    "mcp_url": "https://acme.example.org/mcp",
                    "managed": false,
                },
            },
        },
        "gateway_url": "http://gateway.example.org:8490",
        // The tests reach the concierge from the loopback, as Caddy would
        // from the bridge: the header is believed from there.
        "proxy": "127.0.0.1",
    }))
    .unwrap()
}

/// A model that says what the test wrote, then "a reply". With `held`, each
/// ask waits for a permit.
#[derive(Default)]
struct Fake {
    answers: Mutex<VecDeque<Result<Answer, Failure>>>,
    held: bool,
    release: Option<Semaphore>,
    asks: AtomicUsize,
    /// The last line each ask was given, in order.
    asked: Mutex<Vec<String>>,
}

impl Fake {
    fn held() -> Fake {
        Fake {
            held: true,
            release: Some(Semaphore::new(0)),
            ..Fake::default()
        }
    }

    fn saying(answers: Vec<Result<Answer, Failure>>) -> Fake {
        Fake {
            answers: Mutex::new(answers.into()),
            ..Fake::default()
        }
    }

    fn free(&self, n: usize) {
        self.release.as_ref().unwrap().add_permits(n);
    }

    fn asks(&self) -> usize {
        self.asks.load(Ordering::SeqCst)
    }
}

impl Model for Fake {
    async fn ask(&self, messages: &[Value], _tools: &[Value]) -> Result<Answer, Failure> {
        self.asks.fetch_add(1, Ordering::SeqCst);
        let last = messages
            .last()
            .map_or("", |m| m["content"].as_str().unwrap_or(""));
        self.asked.lock().unwrap().push(last.to_owned());
        if self.held {
            let permit = self.release.as_ref().unwrap().acquire().await.unwrap();
            permit.forget();
        }
        let next = self.answers.lock().unwrap().pop_front();
        next.unwrap_or_else(|| Ok(text("a reply")))
    }
}

fn text(s: &str) -> Answer {
    Answer {
        text: Some(s.to_owned()),
        calls: Vec::new(),
        tokens: 100,
        cut: false,
    }
}

fn calling(name: &str, args: Value) -> Answer {
    Answer {
        text: None,
        calls: vec![Call {
            id: "c1".to_owned(),
            name: name.to_owned(),
            args,
        }],
        tokens: 100,
        cut: false,
    }
}

struct Site {
    port: u16,
    store: Arc<Store>,
    model: Arc<Fake>,
    facts: Arc<FakeFacts>,
    now: Arc<AtomicI64>,
    logs: Arc<Mutex<Vec<String>>>,
    _dir: testing::TestDir,
}

struct Build {
    config: Config,
    model: Fake,
    options: Options,
}

impl Default for Build {
    fn default() -> Build {
        Build {
            config: config(),
            model: Fake::default(),
            options: Options::default(),
        }
    }
}

impl Build {
    async fn start(self) -> Site {
        self.start_in(testing::TestDir::new("concierge-web")).await
    }

    /// As `start`, on the store `dir` already holds, if it holds one.
    async fn start_in(self, dir: testing::TestDir) -> Site {
        let store = Arc::new(Store::open(&dir.join("concierge.db")).unwrap());
        let model = Arc::new(self.model);
        let facts = Arc::new(FakeFacts::default());
        let now = Arc::new(AtomicI64::new(NOW));
        let logs = Arc::new(Mutex::new(Vec::new()));
        let clock: Clock = {
            let now = Arc::clone(&now);
            Arc::new(move || now.load(Ordering::SeqCst))
        };
        let log: Log = {
            let logs = Arc::clone(&logs);
            Arc::new(move |line: &str| logs.lock().unwrap().push(line.to_owned()))
        };
        let options = Options {
            log,
            ..self.options
        };
        let app = App::with(
            self.config,
            Arc::clone(&store),
            Arc::clone(&model),
            Arc::clone(&facts),
            clock,
            options,
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(app.serve(listener));
        Site {
            port,
            store,
            model,
            facts,
            now,
            logs,
            _dir: dir,
        }
    }
}

async fn site() -> Site {
    Build::default().start().await
}

struct Got {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Got {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// One request, by hand, so a test can send what a client library will not.
async fn raw(port: u16, head: &str, body: &[u8]) -> Got {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes).await;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    Got {
        status,
        headers,
        body: body.to_owned(),
    }
}

/// `extra` is whole header lines, each ending in CRLF.
async fn request(port: u16, method: &str, path: &str, extra: &str, body: &str) -> Got {
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: concierge.example.org\r\n\
         Content-Length: {}\r\n{extra}\r\n",
        body.len()
    );
    raw(port, &head, body.as_bytes()).await
}

fn bearer(secret: &str) -> String {
    format!("Authorization: Bearer {secret}\r\n")
}

fn from(address: &str) -> String {
    format!("{HEADER}: {address}\r\n")
}

const JSON: &str = "Content-Type: application/json\r\n";

impl Site {
    async fn get(&self, path: &str, secret: Option<&str>) -> Got {
        let extra = secret.map(bearer).unwrap_or_default();
        request(self.port, "GET", path, &extra, "").await
    }

    /// A message to `factory`, from `address`.
    async fn say_at(&self, factory: &str, secret: Option<&str>, address: &str, words: &str) -> Got {
        let extra = format!(
            "{JSON}{}{}",
            secret.map(bearer).unwrap_or_default(),
            from(address)
        );
        let body = json!({"text": words}).to_string();
        let path = format!("/f/{factory}/messages");
        request(self.port, "POST", &path, &extra, &body).await
    }

    async fn say(&self, secret: Option<&str>, words: &str) -> Got {
        self.say_at(F, secret, "203.0.113.7", words).await
    }

    /// A new conversation and its secret, its turn finished.
    async fn open(&self) -> String {
        let got = self.say(None, "hello").await;
        assert_eq!(got.status, 202, "{}", got.body);
        let secret = got.json()["secret"].as_str().unwrap().to_owned();
        self.settled(&secret).await;
        secret
    }

    async fn settled(&self, secret: &str) {
        for _ in 0..200 {
            // After nothing, so there is a line and the read does not wait.
            let got = self
                .get(&format!("/f/{F}/lines?after=0"), Some(secret))
                .await;
            if got.json()["thinking"] == json!(false) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the turn did not end");
    }

    async fn lines(&self, secret: &str) -> Vec<Value> {
        let got = self
            .get(&format!("/f/{F}/lines?after=0"), Some(secret))
            .await;
        assert_eq!(got.status, 200, "{}", got.body);
        got.json()["lines"].as_array().unwrap().clone()
    }

    fn hash(&self, address: &str) -> String {
        let now = self.now.load(Ordering::SeqCst);
        self.store.address(store::day(now), address).unwrap()
    }

    fn conversation(&self, secret: &str) -> i64 {
        self.store
            .conversation(F, &Secret::hash(secret))
            .unwrap()
            .unwrap()
            .id
    }

    fn logs(&self) -> String {
        self.logs.lock().unwrap().join("\n")
    }

    async fn asks_reach(&self, n: usize) {
        for _ in 0..400 {
            if self.model.asks() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the model was asked {} times, not {n}", self.model.asks());
    }
}

fn refused(got: &Got, status: u16, r: Refusal) {
    assert_eq!(got.status, status, "{}", got.body);
    assert_eq!(
        got.json(),
        json!({"refused": r.word(), "text": r.text()}),
        "{}",
        r.word()
    );
}

// --- secrets -----------------------------------------------------------------

#[tokio::test]
async fn first_message_opens_and_returns_a_secret_once() {
    let s = site().await;
    let got = s.say(None, "hello").await;
    assert_eq!(got.status, 202);
    let v = got.json();
    assert_eq!(v["seq"], 1);
    let secret = v["secret"].as_str().unwrap().to_owned();
    assert_eq!(secret.len(), 64);

    let next = s.say(Some(&secret), "again").await;
    s.settled(&secret).await;
    assert!(!next.body.contains(&secret));
    let lines = s.get(&format!("/f/{F}/lines"), Some(&secret)).await;
    assert!(!lines.body.contains(&secret));
    assert!(!s.logs().contains(&secret));
}

#[tokio::test]
async fn lines_need_the_secret() {
    let s = site().await;
    let got = s.get(&format!("/f/{F}/lines"), None).await;
    assert_eq!(got.status, 401);
    assert!(got.json()["error"].is_string());
}

#[tokio::test]
async fn wrong_secret_is_401() {
    let s = site().await;
    let got = s.get(&format!("/f/{F}/lines"), Some("0123")).await;
    assert_eq!(got.status, 401);
    let got = s.say(Some("0123"), "hello").await;
    assert_eq!(got.status, 401);
    assert_eq!(s.model.asks(), 0);
}

#[tokio::test]
async fn a_bad_authorization_header_opens_nothing() {
    let s = site().await;
    let path = format!("/f/{F}/messages");
    let extra = format!("{JSON}Authorization: Basic abc\r\n");
    let got = request(s.port, "POST", &path, &extra, r#"{"text":"hi"}"#).await;
    assert_eq!(got.status, 401);
    assert_eq!(
        s.store.stats(store::day(NOW)).unwrap()["factories"],
        json!({})
    );
}

#[tokio::test]
async fn secret_of_another_factory_is_not_found() {
    let s = site().await;
    let secret = s.open().await;
    let line = "a line only this chat has";
    s.say(Some(&secret), line).await;
    s.settled(&secret).await;

    let got = s.get(&format!("/f/{OTHER}/lines"), Some(&secret)).await;
    assert_eq!(got.status, 404);
    assert!(!got.body.contains(line));
    let got = s.say_at(OTHER, Some(&secret), "203.0.113.7", "hi").await;
    assert_eq!(got.status, 404);
    assert_eq!(got.body, s.get("/f/nobody", None).await.body);
}

// --- turns -------------------------------------------------------------------

#[tokio::test]
async fn message_during_a_turn_is_409() {
    let s = Build {
        model: Fake::held(),
        ..Build::default()
    }
    .start()
    .await;
    let got = s.say(None, "first").await;
    let secret = got.json()["secret"].as_str().unwrap().to_owned();
    s.asks_reach(1).await;

    let during = s.say(Some(&secret), "second").await;
    assert_eq!(during.status, 409);
    assert!(during.json()["error"].is_string());
    let lines = s.get(&format!("/f/{F}/lines"), Some(&secret)).await.json();
    assert_eq!(lines["thinking"], true);
    assert_eq!(lines["lines"].as_array().unwrap().len(), 1, "not stored");

    s.model.free(1);
    s.settled(&secret).await;
    assert_eq!(s.say(Some(&secret), "third").await.status, 202);
}

#[tokio::test]
async fn lines_wait_for_the_reply() {
    let s = Build {
        model: Fake::held(),
        ..Build::default()
    }
    .start()
    .await;
    let got = s.say(None, "first").await;
    let secret = got.json()["secret"].as_str().unwrap().to_owned();
    let seq = got.json()["seq"].as_i64().unwrap();
    s.asks_reach(1).await;

    let port = s.port;
    let path = format!("/f/{F}/lines?after={seq}");
    let extra = bearer(&secret);
    let wait = tokio::spawn(async move { request(port, "GET", &path, &extra, "").await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!wait.is_finished());
    s.model.free(1);
    let v = tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .unwrap()
        .unwrap()
        .json();
    assert_eq!(v["lines"][0]["text"], "a reply");
    assert_eq!(v["lines"][0]["kind"], "concierge");
    assert_eq!(v["lines"][0]["seq"], seq + 1);
    assert_eq!(v["lines"][0]["at"], NOW);
    assert_eq!(v["thinking"], false);
    assert_eq!(v["state"], "open");
}

#[tokio::test]
async fn a_store_error_on_a_read_is_not_a_missing_chat() {
    let s = Build {
        model: Fake::held(),
        options: Options {
            wait: Duration::from_millis(300),
            ..Options::default()
        },
        ..Build::default()
    }
    .start()
    .await;
    let got = s.say(None, "first").await;
    let secret = got.json()["secret"].as_str().unwrap().to_owned();
    let seq = got.json()["seq"].as_i64().unwrap();
    s.asks_reach(1).await;

    let port = s.port;
    let path = format!("/f/{F}/lines?after={seq}");
    let extra = bearer(&secret);
    let wait = tokio::spawn(async move { request(port, "GET", &path, &extra, "").await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    // The read has passed its secret. The store now fails on the second look.
    rusqlite::Connection::open(s._dir.join("concierge.db"))
        .unwrap()
        .execute_batch("ALTER TABLE conversations RENAME TO broken")
        .unwrap();
    let got = wait.await.unwrap();
    // 401 tells the page to forget its only key to this chat.
    assert_eq!(got.status, 500, "{}", got.body);
    assert!(got.header("www-authenticate").is_none());
}

/// A read of `secret`'s chat past its end, from `address`, left running.
fn held_read(s: &Site, factory: &str, secret: &str, address: &str) -> tokio::task::JoinHandle<Got> {
    let port = s.port;
    let path = format!("/f/{factory}/lines?after=999999");
    let extra = format!("{}{}", bearer(secret), from(address));
    tokio::spawn(async move { request(port, "GET", &path, &extra, "").await })
}

fn held() -> Build {
    Build {
        model: Fake::held(),
        ..Build::default()
    }
}

async fn opened(s: &Site, factory: &str, address: &str) -> String {
    let got = s.say_at(factory, None, address, "hello").await;
    assert_eq!(got.status, 202, "{}", got.body);
    got.json()["secret"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_read_with_no_turn_running_does_not_wait() {
    let s = site().await;
    let secret = s.open().await;
    // A chat of any age: nothing can add a line, so holding a place is for
    // nothing, and a secret lives for 30 days.
    s.now.fetch_add(29 * 86_400, Ordering::SeqCst);
    let path = format!("/f/{F}/lines?after=999999");
    let got = tokio::time::timeout(Duration::from_secs(2), s.get(&path, Some(&secret)))
        .await
        .expect("the read held a place");
    assert_eq!(
        got.json(),
        json!({"lines": [], "thinking": false, "state": "read-only"})
    );
}

#[tokio::test]
async fn one_address_holds_few_waits_and_the_rest_read_at_once() {
    let s = held().start().await;
    let address = "203.0.113.7";
    let mut secrets = Vec::new();
    for _ in 0..=WAITS_PER_ADDRESS {
        secrets.push(opened(&s, F, address).await);
    }
    let last = secrets.pop().unwrap();
    let held: Vec<_> = secrets
        .iter()
        .map(|c| held_read(&s, F, c, address))
        .collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(held.iter().all(|h| !h.is_finished()));

    let past = held_read(&s, F, &last, address);
    let got = tokio::time::timeout(Duration::from_secs(2), past)
        .await
        .expect("a read past the bound held a place")
        .unwrap();
    assert_eq!(got.status, 200, "{}", got.body);
    // Still thinking: the page goes on reading, at its own pace.
    assert_eq!(got.json()["thinking"], true);

    // The same chat from another address has somewhere to wait.
    let other = held_read(&s, F, &last, "203.0.113.8");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!other.is_finished());

    for path in ["/health".to_owned(), format!("/f/{F}")] {
        let got = tokio::time::timeout(Duration::from_secs(1), s.get(&path, None))
            .await
            .expect("no place left");
        assert_eq!(got.status, 200, "{path}");
    }
}

#[tokio::test]
async fn one_factory_holds_few_waits_and_others_keep_theirs() {
    let s = held().start().await;
    let mut secrets = Vec::new();
    for i in 0..=WAITS_PER_FACTORY {
        // Few chats from any one address, so the factory's bound is the one met.
        secrets.push(opened(&s, F, &format!("203.0.113.{}", i / 5 + 1)).await);
    }
    let other = opened(&s, OTHER, "203.0.114.1").await;
    let last = secrets.pop().unwrap();
    let held: Vec<_> = secrets
        .iter()
        .enumerate()
        .map(|(i, c)| held_read(&s, F, c, &format!("198.51.100.{i}")))
        .collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(held.iter().all(|h| !h.is_finished()));

    let past = held_read(&s, F, &last, "198.51.100.200");
    tokio::time::timeout(Duration::from_secs(2), past)
        .await
        .expect("a read past the bound held a place")
        .unwrap();

    let elsewhere = held_read(&s, OTHER, &other, "198.51.100.201");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!elsewhere.is_finished());
}

#[tokio::test]
async fn a_wait_that_ends_gives_its_place_back() {
    let s = Build {
        options: Options {
            wait: Duration::from_millis(50),
            ..Options::default()
        },
        ..held()
    }
    .start()
    .await;
    let address = "203.0.113.7";
    let secret = opened(&s, F, address).await;
    for _ in 0..=WAITS_PER_ADDRESS {
        let start = std::time::Instant::now();
        held_read(&s, F, &secret, address).await.unwrap();
        // Each of them waited: a place left taken would answer at once.
        assert!(start.elapsed() >= Duration::from_millis(50));
    }
}

#[tokio::test]
async fn lines_give_up_after_the_wait() {
    let s = Build {
        options: Options {
            wait: Duration::from_millis(50),
            ..Options::default()
        },
        ..Build::default()
    }
    .start()
    .await;
    let secret = s.open().await;
    let got = s.get(&format!("/f/{F}/lines?after=9"), Some(&secret)).await;
    assert_eq!(
        got.json(),
        json!({"lines": [], "thinking": false, "state": "open"})
    );
}

#[tokio::test]
async fn lines_are_at_most_a_hundred_and_oldest_first() {
    let s = site().await;
    let secret = s.open().await;
    let id = s.conversation(&secret);
    for i in 0..120 {
        s.store
            .append(id, Kind::Note, &format!("{i}"), NOW)
            .unwrap();
    }
    let lines = s.lines(&secret).await;
    assert_eq!(lines.len(), 100);
    assert_eq!(lines[0]["seq"], 1);
    assert_eq!(lines[99]["seq"], 100);
}

/// A read that will wait while its chat has a turn running: past the last line.
fn waiting_read(s: &Site, secret: &str) -> tokio::task::JoinHandle<Got> {
    let port = s.port;
    let path = format!("/f/{F}/lines?after=99");
    let extra = bearer(secret);
    tokio::spawn(async move { request(port, "GET", &path, &extra, "").await })
}

#[tokio::test]
async fn a_second_wait_answers_at_once() {
    let s = held().start().await;
    let secret = opened(&s, F, "203.0.113.7").await;
    let first = waiting_read(&s, &secret);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!first.is_finished());

    let second = waiting_read(&s, &secret);
    let got = tokio::time::timeout(Duration::from_secs(2), second)
        .await
        .expect("the second read waited")
        .unwrap();
    assert_eq!(
        got.json(),
        json!({"lines": [], "thinking": true, "state": "open"})
    );
    assert!(!first.is_finished(), "the first still has the wait");
}

#[tokio::test]
async fn the_wait_comes_free_when_it_ends() {
    let s = Build {
        options: Options {
            wait: Duration::from_millis(100),
            ..Options::default()
        },
        ..held()
    }
    .start()
    .await;
    let secret = opened(&s, F, "203.0.113.7").await;
    waiting_read(&s, &secret).await.unwrap();
    let start = std::time::Instant::now();
    waiting_read(&s, &secret).await.unwrap();
    assert!(start.elapsed() >= Duration::from_millis(100), "it waited");
}

#[tokio::test]
async fn a_read_that_went_away_gives_the_wait_back() {
    let s = Build {
        options: Options {
            wait: Duration::from_millis(100),
            ..Options::default()
        },
        ..held()
    }
    .start()
    .await;
    let secret = opened(&s, F, "203.0.113.7").await;
    let head = format!(
        "GET /f/{F}/lines?after=99 HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {secret}\r\n\r\n"
    );
    let mut gone = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
    gone.write_all(head.as_bytes()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(gone);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let start = std::time::Instant::now();
    waiting_read(&s, &secret).await.unwrap();
    assert!(start.elapsed() >= Duration::from_millis(100), "it waited");
}

#[tokio::test]
async fn two_chats_wait_side_by_side() {
    let s = held().start().await;
    let one = opened(&s, F, "203.0.113.7").await;
    let two = opened(&s, F, "203.0.113.8").await;
    let a = waiting_read(&s, &one);
    let b = waiting_read(&s, &two);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!a.is_finished() && !b.is_finished());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_secret_cannot_hold_the_connections() {
    let _turn = MANY_CONNECTIONS.lock().await;
    let s = held().start().await;
    let secret = opened(&s, F, "203.0.113.7").await;
    let mut held = Vec::new();
    for _ in 0..CONNECTIONS {
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
        let head = format!(
            "GET /f/{F}/lines?after=99 HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {secret}\r\n\r\n"
        );
        c.write_all(head.as_bytes()).await.unwrap();
        held.push(c);
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let got = tokio::time::timeout(Duration::from_secs(3), s.get("/health", None))
        .await
        .expect("no connection left");
    assert_eq!(got.status, 200);
}

#[tokio::test]
async fn bad_after_is_400() {
    let s = site().await;
    let secret = s.open().await;
    let got = s.get(&format!("/f/{F}/lines?after=x"), Some(&secret)).await;
    assert_eq!(got.status, 400);
}

#[tokio::test]
async fn the_visitors_line_is_at_the_turns_time() {
    // A turn that started before midnight and failed after it takes its
    // message back from the day it counted on.
    let s = Build {
        model: Fake {
            answers: Mutex::new(vec![Err(Failure::Busy)].into()),
            ..Fake::held()
        },
        ..Build::default()
    }
    .start()
    .await;
    let day = store::day(NOW);
    let got = s.say(None, "first").await;
    let secret = got.json()["secret"].as_str().unwrap().to_owned();
    s.asks_reach(1).await;
    s.now.store(NOW + 86_400, Ordering::SeqCst);
    s.model.free(1);
    s.settled(&secret).await;

    let stats = s.store.stats(day).unwrap();
    assert_eq!(stats["factories"][F]["messages"], 0);
    assert_eq!(stats["factories"][F]["refusals"]["rest"], 1);
    let lines = s.lines(&secret).await;
    assert_eq!(lines[0]["at"], NOW);
    assert_eq!(lines[1]["kind"], "note");
    assert_eq!(lines[1]["text"], Refusal::Rest.text());
}

#[tokio::test]
async fn rest_is_logged_by_its_word() {
    let s = Build {
        model: Fake::saying(vec![Err(Failure::Other)]),
        ..Build::default()
    }
    .start()
    .await;
    s.open().await;
    assert!(s.logs().contains(&format!("{F} rest")), "{}", s.logs());
}

#[tokio::test]
async fn the_place_is_held_for_the_whole_turn() {
    // Each conversation's first ask asks for a tool and its second is held.
    // A place given back between them would let a third conversation in.
    let answers = vec![
        Ok(calling("factory_overview", json!({}))),
        Ok(calling("factory_overview", json!({}))),
    ];
    let s = Build {
        model: Fake {
            answers: Mutex::new(answers.into()),
            ..Fake::held()
        },
        ..Build::default()
    }
    .start()
    .await;
    for (i, address) in ["203.0.113.1", "203.0.113.2", "203.0.113.3"]
        .iter()
        .enumerate()
    {
        let got = s.say_at(F, None, address, &format!("turn {i}")).await;
        assert_eq!(got.status, 202);
    }
    s.asks_reach(CALLS_AT_ONCE).await;
    s.model.free(CALLS_AT_ONCE);
    s.asks_reach(2 * CALLS_AT_ONCE).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(s.model.asks(), 2 * CALLS_AT_ONCE);
    let asked = s.model.asked.lock().unwrap().clone();
    assert!(!asked.iter().any(|m| m == "turn 2"), "{asked:?}");
    s.model.free(100);
}

// --- the gate and the refusals -----------------------------------------------

#[tokio::test]
async fn closed_factory_refuses_everything() {
    let s = site().await;
    let secret = s.open().await;
    s.facts.close(F);

    let page = s.get(&format!("/f/{F}"), None).await;
    assert_eq!(page.status, 200);
    assert!(page.body.contains(Refusal::Closed.text()));

    let lines = s.get(&format!("/f/{F}/lines"), Some(&secret)).await;
    refused(&lines, 403, Refusal::Closed);
    refused(
        &s.get(&format!("/f/{F}/lines"), None).await,
        403,
        Refusal::Closed,
    );
    refused(&s.say(Some(&secret), "hi").await, 403, Refusal::Closed);
    refused(&s.say(None, "hi").await, 403, Refusal::Closed);
    assert_eq!(s.model.asks(), 1);
}

#[tokio::test]
async fn an_open_page_does_not_say_closed() {
    let s = site().await;
    let page = s.get(&format!("/f/{F}"), None).await;
    assert!(!page.body.contains(Refusal::Closed.text()));
}

#[tokio::test]
async fn a_read_that_waits_ends_when_the_gate_closes() {
    let s = Build {
        options: Options {
            look: Duration::from_millis(10),
            ..Options::default()
        },
        ..held()
    }
    .start()
    .await;
    let secret = opened(&s, F, "203.0.113.7").await;
    let port = s.port;
    let path = format!("/f/{F}/lines?after=99");
    let extra = bearer(&secret);
    let wait = tokio::spawn(async move { request(port, "GET", &path, &extra, "").await });
    tokio::time::sleep(Duration::from_millis(30)).await;
    s.facts.close(F);
    let got = tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .unwrap()
        .unwrap();
    refused(&got, 403, Refusal::Closed);
}

/// Refused with nothing stored, and the model was not asked.
async fn nothing_came_of(s: &Site, before: usize) {
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(s.model.asks(), before);
}

#[tokio::test]
async fn every_refusal_reaches_the_page_with_its_word() {
    // Read only.
    let s = site().await;
    let secret = s.open().await;
    let lines = s.lines(&secret).await.len();
    let asks = s.model.asks();
    s.now.store(NOW + 86_400, Ordering::SeqCst);
    refused(&s.say(Some(&secret), "hi").await, 403, Refusal::ReadOnly);
    assert_eq!(s.lines(&secret).await.len(), lines);
    nothing_came_of(&s, asks).await;

    // Too long.
    let s = site().await;
    let secret = s.open().await;
    let lines = s.lines(&secret).await.len();
    let asks = s.model.asks();
    let long = "é".repeat(1001);
    refused(&s.say(Some(&secret), &long).await, 429, Refusal::TooLong);
    assert_eq!(s.say(Some(&secret), &"é".repeat(1000)).await.status, 202);
    s.settled(&secret).await;
    assert_eq!(
        s.lines(&secret).await.len(),
        lines + 2,
        "a line and its reply"
    );
    assert_eq!(s.model.asks(), asks + 1);

    // Address rate.
    let s = site().await;
    let hash = s.hash("203.0.113.7");
    for _ in 0..10 {
        s.store.note_window(&hash, NOW).unwrap();
    }
    refused(&s.say(None, "hi").await, 429, Refusal::AddressRate);
    nothing_came_of(&s, 0).await;

    // Conversations of an address.
    let s = site().await;
    let hash = s.hash("203.0.113.7");
    for i in 0..5 {
        s.store
            .open_conversation(F, &Secret::hash(&format!("{i}")), &hash, NOW)
            .unwrap();
    }
    refused(&s.say(None, "hi").await, 429, Refusal::AddressConversations);
    nothing_came_of(&s, 0).await;

    // A conversation's messages.
    let s = site().await;
    let secret = s.open().await;
    let id = s.conversation(&secret);
    let asks = s.model.asks();
    for _ in 0..11 {
        s.store.append(id, Kind::Visitor, "x", NOW).unwrap();
    }
    refused(
        &s.say(Some(&secret), "hi").await,
        429,
        Refusal::ConversationFull,
    );
    nothing_came_of(&s, asks).await;

    // A conversation's tokens.
    let s = site().await;
    let secret = s.open().await;
    let id = s.conversation(&secret);
    let asks = s.model.asks();
    s.store.add_tokens(id, F, store::day(NOW), 30_000).unwrap();
    refused(
        &s.say(Some(&secret), "hi").await,
        429,
        Refusal::ConversationFull,
    );
    nothing_came_of(&s, asks).await;

    // A factory's tokens, spent by another chat.
    let s = site().await;
    let spender = s.open().await;
    let secret = s.open().await;
    let id = s.conversation(&spender);
    let asks = s.model.asks();
    s.store.add_tokens(id, F, store::day(NOW), 500_000).unwrap();
    refused(&s.say(Some(&secret), "hi").await, 429, Refusal::FactoryDay);
    nothing_came_of(&s, asks).await;

    // A factory's conversations.
    let s = site().await;
    let hash = s.hash("203.0.113.8");
    for i in 0..100 {
        s.store
            .open_conversation(F, &Secret::hash(&format!("{i}")), &hash, NOW)
            .unwrap();
    }
    refused(&s.say(None, "hi").await, 429, Refusal::FactoryDay);
    nothing_came_of(&s, 0).await;
}

#[tokio::test]
async fn refusals_are_counted_by_their_word() {
    let s = site().await;
    s.say(None, &"x".repeat(1001)).await;
    let stats = s.store.stats(store::day(NOW)).unwrap();
    assert_eq!(stats["factories"][F]["refusals"]["too-long"], 1);
    assert!(s.logs().contains(&format!("{F} refused too-long")));
}

#[tokio::test]
async fn read_only_after_24_hours() {
    let s = site().await;
    let secret = s.open().await;

    s.now.store(NOW + 86_399, Ordering::SeqCst);
    let got = s.get(&format!("/f/{F}/lines?after=0"), Some(&secret)).await;
    assert_eq!(got.json()["state"], "open");

    s.now.store(NOW + 86_400, Ordering::SeqCst);
    let got = s.get(&format!("/f/{F}/lines?after=0"), Some(&secret)).await;
    assert_eq!(got.status, 200, "a chat that ended can still be read");
    assert_eq!(got.json()["state"], "read-only");
    assert_eq!(got.json()["lines"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn busy_when_eight_wait() {
    let s = Build {
        model: Fake::held(),
        ..Build::default()
    }
    .start()
    .await;
    let places = CALLS_AT_ONCE + TURNS_WAITING;
    assert_eq!(places, 10);
    let mut secrets = Vec::new();
    for i in 0..places {
        let got = s.say_at(F, None, &format!("203.0.113.{i}"), "hi").await;
        assert_eq!(got.status, 202, "{i}: {}", got.body);
        secrets.push(got.json()["secret"].as_str().unwrap().to_owned());
    }
    s.asks_reach(CALLS_AT_ONCE).await;
    assert_eq!(s.model.asks(), CALLS_AT_ONCE);

    let before = s.store.stats(store::day(NOW)).unwrap();
    let got = s.say_at(F, None, "203.0.113.200", "one more").await;
    refused(&got, 429, Refusal::Busy);
    let after = s.store.stats(store::day(NOW)).unwrap();
    assert_eq!(
        after["factories"][F]["messages"],
        before["factories"][F]["messages"]
    );
    assert_eq!(
        after["factories"][F]["conversations"],
        before["factories"][F]["conversations"]
    );
    assert_eq!(after["factories"][F]["refusals"]["busy"], 1);

    let hash = s.hash("203.0.113.200");
    let count = s.store.count(F, None, &hash, NOW).unwrap();
    assert_eq!(count.address_window, 0, "the message did not count");

    s.model.free(100);
    for secret in &secrets {
        s.settled(secret).await;
    }
    let got = s.say_at(F, None, "203.0.113.200", "room now").await;
    assert_eq!(got.status, 202);
}

#[tokio::test]
async fn no_address_header_shares_one_bucket() {
    let s = site().await;
    let path = format!("/f/{F}/messages");
    for _ in 0..5 {
        let got = request(s.port, "POST", &path, JSON, r#"{"text":"hi"}"#).await;
        assert_eq!(got.status, 202);
    }
    let got = request(s.port, "POST", &path, JSON, r#"{"text":"hi"}"#).await;
    refused(&got, 429, Refusal::AddressConversations);
    assert_eq!(s.say(None, "hi").await.status, 202, "another address");
    let unknown = s.hash("unknown");
    let count = s.store.count(F, None, &unknown, NOW).unwrap();
    assert_eq!(count.address_conversations, 5);
}

#[tokio::test]
async fn last_value_of_a_list_is_the_address() {
    let s = site().await;
    let path = format!("/f/{F}/messages");
    let body = r#"{"text":"hi"}"#;
    let list = format!("{JSON}{HEADER}: 198.51.100.1, 203.0.113.9\r\n");
    assert_eq!(
        request(s.port, "POST", &path, &list, body).await.status,
        202
    );
    let repeated = format!("{JSON}{HEADER}: 198.51.100.2\r\n{HEADER}: 203.0.113.9\r\n");
    assert_eq!(
        request(s.port, "POST", &path, &repeated, body).await.status,
        202
    );
    let count = s.store.count(F, None, &s.hash("203.0.113.9"), NOW).unwrap();
    assert_eq!(count.address_conversations, 2);
    let first = s
        .store
        .count(F, None, &s.hash("198.51.100.1"), NOW)
        .unwrap();
    assert_eq!(first.address_conversations, 0);
}

#[tokio::test]
async fn an_ipv6_address_counts_by_its_64() {
    let s = site().await;
    for address in ["2001:db8:1:2::1", "2001:db8:1:2:2:3:4:5"] {
        let got = s.say_at(F, None, address, "hi").await;
        assert_eq!(got.status, 202, "{}", got.body);
    }
    let count = s
        .store
        .count(F, None, &s.hash("2001:db8:1:2::"), NOW)
        .unwrap();
    assert_eq!(count.address_conversations, 2);
    assert_eq!(s.say_at(F, None, "2001:DB8:1:3::1", "hi").await.status, 202);
    let next = s
        .store
        .count(F, None, &s.hash("2001:db8:1:3::"), NOW)
        .unwrap();
    assert_eq!(next.address_conversations, 1, "the next /64 is its own");
}

#[tokio::test]
async fn a_64_cannot_mint_chats() {
    let s = site().await;
    for i in 0..5 {
        let got = s
            .say_at(F, None, &format!("2001:db8:1:2::{i:x}"), "hi")
            .await;
        assert_eq!(got.status, 202);
    }
    let got = s.say_at(F, None, "2001:db8:1:2:ffff::9", "hi").await;
    refused(&got, 429, Refusal::AddressConversations);
}

#[tokio::test]
async fn an_ipv4_mapped_address_is_the_ipv4_address() {
    let s = site().await;
    for address in ["::ffff:203.0.113.9", "::ffff:cb00:7109", "203.0.113.9"] {
        assert_eq!(s.say_at(F, None, address, "hi").await.status, 202);
    }
    let count = s.store.count(F, None, &s.hash("203.0.113.9"), NOW).unwrap();
    assert_eq!(count.address_conversations, 3);
}

/// A value that is no address is no bucket of its own: text a visitor could
/// write fresh each time counts under the one shared `unknown` (#1306).
#[tokio::test]
async fn an_address_that_does_not_parse_counts_as_unknown() {
    let s = site().await;
    for text in ["not an address", "[2001:db8::1]:443"] {
        assert_eq!(s.say_at(F, None, text, "hi").await.status, 202);
        let count = s.store.count(F, None, &s.hash(text), NOW).unwrap();
        assert_eq!(count.address_conversations, 0, "{text}");
    }
    let unknown = s.store.count(F, None, &s.hash("unknown"), NOW).unwrap();
    assert_eq!(unknown.address_conversations, 2);
}

/// Without a proxy the config names, the header is not believed: a visitor
/// who writes a fresh address each time still counts as where they came
/// from, and is stopped there (#1306).
#[tokio::test]
async fn without_the_proxy_the_header_is_not_believed() {
    let mut config = config();
    config.proxy = None;
    let s = Build {
        config,
        ..Build::default()
    }
    .start()
    .await;
    for i in 0..5 {
        let got = s.say_at(F, None, &format!("198.51.100.{i}"), "hi").await;
        assert_eq!(got.status, 202, "{}", got.body);
    }
    let got = s.say_at(F, None, "198.51.100.200", "hi").await;
    refused(&got, 429, Refusal::AddressConversations);
    let peer = s.store.count(F, None, &s.hash("127.0.0.1"), NOW).unwrap();
    assert_eq!(peer.address_conversations, 5);
    let named = s
        .store
        .count(F, None, &s.hash("198.51.100.0"), NOW)
        .unwrap();
    assert_eq!(named.address_conversations, 0);
}

/// From a peer that is not the proxy the header is not believed either.
#[tokio::test]
async fn from_another_peer_the_header_is_not_believed() {
    let mut config = config();
    config.proxy = Some("192.0.2.1".parse().unwrap());
    let s = Build {
        config,
        ..Build::default()
    }
    .start()
    .await;
    assert_eq!(s.say_at(F, None, "198.51.100.1", "hi").await.status, 202);
    let peer = s.store.count(F, None, &s.hash("127.0.0.1"), NOW).unwrap();
    assert_eq!(peer.address_conversations, 1);
}

#[tokio::test]
async fn store_full_refuses_new_conversations_only() {
    let s = Build {
        options: Options {
            store_max: 1,
            ..Options::default()
        },
        ..Build::default()
    }
    .start()
    .await;
    let id = s
        .store
        .open_conversation(F, &Secret::hash("kept"), &s.hash("203.0.113.1"), NOW)
        .unwrap();
    s.store.append(id, Kind::Visitor, "x", NOW).unwrap();

    refused(&s.say(None, "hi").await, 429, Refusal::FactoryDay);
    let stats = s.store.stats(store::day(NOW)).unwrap();
    assert_eq!(stats["factories"][F]["refusals"]["store-full"], 1);
    assert_eq!(s.model.asks(), 0);
    assert_eq!(s.say(Some("kept"), "hi").await.status, 202);
}

// --- a draft of 1.0.x and the wizard's card -----------------------------------

/// A chat 1.0.x kept, with a draft and one that was filed, read from the
/// service that opens its store.
#[tokio::test]
async fn a_draft_of_1_0_is_read_as_a_line_the_concierge_said() {
    let dir = testing::TestDir::new("concierge-web");
    let db = dir.join("concierge.db");
    crate::old_draft::store(&db);
    let id = crate::old_draft::conversation(&db, F, &Secret::hash("kept"), NOW);
    crate::old_draft::line(&db, id, "visitor", "please file this", NOW);
    crate::old_draft::keep(&db, id, "A title", "A body.\n`@alice`", NOW);
    crate::old_draft::keep_filed(
        &db,
        id,
        "A title",
        "A shorter body.",
        NOW,
        Some("https://github.com/acme/web/issues/44"),
    );
    let s = Build::default().start_in(dir).await;
    let lines = s.lines("kept").await;
    assert_eq!(
        json!(lines),
        json!([
            {"seq": 1, "at": NOW, "kind": "visitor", "text": "please file this"},
            {"seq": 2, "at": NOW, "kind": "concierge",
             "text": "I drafted this issue:\n\nA title\n\nA body.\n`@alice`"},
            {"seq": 3, "at": NOW, "kind": "concierge",
             "text": "I drafted this issue:\n\nA title\n\nA shorter body.\n\n\
                      It was filed as https://github.com/acme/web/issues/44"},
        ])
    );
    // The chat goes on from there.
    assert_eq!(s.say(Some("kept"), "thanks").await.status, 202);
}

const WIZARD_LINK: &str = "http://wizard.example.org/f/acme-web";

fn with_wizard() -> Config {
    let mut c = config();
    c.wizard.insert(F.to_owned(), WIZARD_LINK.to_owned());
    c
}

/// The plan's named test for the card's link: two factories with links of
/// their own, a chat on the second, and its card links the second's page.
#[tokio::test]
async fn offer_wizard_links_the_same_factory() {
    let mut config = config();
    config.wizard.insert(
        F.to_owned(),
        "http://wizard.example.org/f/acme-web".to_owned(),
    );
    config.wizard.insert(
        OTHER.to_owned(),
        "http://wizard.example.org/f/acme-site".to_owned(),
    );
    let s = Build {
        config,
        model: Fake::saying(vec![Ok(calling("offer_wizard", json!({})))]),
        ..Build::default()
    }
    .start()
    .await;
    let got = s
        .say_at(OTHER, None, "203.0.113.9", "I want a night mode")
        .await;
    assert_eq!(got.status, 202, "{}", got.body);
    let secret = got.json()["secret"].as_str().unwrap().to_owned();
    let mut lines = Vec::new();
    for _ in 0..200 {
        let got = s
            .get(&format!("/f/{OTHER}/lines?after=0"), Some(&secret))
            .await;
        assert_eq!(got.status, 200, "{}", got.body);
        lines = got.json()["lines"].as_array().unwrap().clone();
        if got.json()["thinking"] == json!(false) && lines.iter().any(|l| l["kind"] == "wizard") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let card = lines.iter().find(|l| l["kind"] == "wizard").unwrap();
    assert_eq!(card["text"], "Open the ticket wizard");
    assert_eq!(card["link"], "http://wizard.example.org/f/acme-site");
}

#[tokio::test]
async fn the_wizard_card_links_the_factory_s_wizard() {
    let s = Build {
        config: with_wizard(),
        model: Fake::saying(vec![Ok(calling("offer_wizard", json!({"url": "x"})))]),
        ..Build::default()
    }
    .start()
    .await;
    let secret = s.open().await;
    let lines = s.lines(&secret).await;
    let line = lines.iter().find(|l| l["kind"] == "wizard").unwrap();
    assert_eq!(line["text"], "Open the ticket wizard");
    assert_eq!(line["link"], WIZARD_LINK);
}

#[tokio::test]
async fn no_wizard_no_card() {
    let s = Build {
        config: config(),
        model: Fake::saying(vec![Ok(calling("offer_wizard", json!({})))]),
        ..Build::default()
    }
    .start()
    .await;
    let secret = s.open().await;
    let lines = s.lines(&secret).await;
    assert!(lines.iter().all(|l| l["kind"] != "wizard"), "{lines:?}");
}

#[test]
fn a_wizard_link_must_be_the_factory_s() {
    let dir = testing::TestDir::new("concierge-web-wizard");
    let path = dir.join("config.json");
    for (factory, link, ok) in [
        (F, WIZARD_LINK, true),
        (F, "http://wizard.example.org/f/acme-site", false),
        (F, "javascript:alert(1)//f/acme-web", false),
        (F, "http://wizard.example.org/prefix/f/acme-web", false),
        (F, "http://Wizard.example.org/f/acme-web", false),
        (F, "http://wizard.example.org/f/acme-web?x=1", false),
        (F, "http://user@wizard.example.org/f/acme-web", false),
        (F, "https://wizard.example.org:8492/f/acme-web", true),
        (
            "acme-nowhere",
            "http://wizard.example.org/f/acme-nowhere",
            false,
        ),
    ] {
        let mut c = config();
        c.wizard.insert(factory.to_owned(), link.to_owned());
        std::fs::write(&path, serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(
            concierge::config::load(&path).is_ok(),
            ok,
            "{factory} {link}"
        );
    }
}

#[tokio::test]
async fn filing_is_not_here_yet() {
    let s = site().await;
    let secret = s.open().await;
    let path = format!("/f/{F}/drafts/1/file");
    let got = request(s.port, "POST", &path, &bearer(&secret), "").await;
    assert_eq!(got.status, 404);
}

// --- requests ----------------------------------------------------------------

#[tokio::test]
async fn page_headers() {
    let s = site().await;
    let got = s.get(&format!("/f/{F}"), None).await;
    assert_eq!(got.status, 200);
    // No script inside the page, not even an import map: the policy
    // allows the site's own files alone.
    assert_eq!(got.header("content-security-policy"), Some(CSP));
    assert!(!got.body.contains("importmap"), "{}", got.body);
    assert_eq!(got.header("referrer-policy"), Some("no-referrer"));
    assert_eq!(got.header("x-content-type-options"), Some("nosniff"));

    let other = s.get(&format!("/f/{OTHER}"), None).await;
    let csp = other.header("content-security-policy").unwrap();
    assert!(
        csp.ends_with("frame-ancestors https://acme.example.org"),
        "{csp}"
    );
}

#[tokio::test]
async fn no_cookie_and_no_cors_on_any_path() {
    let s = site().await;
    let secret = s.open().await;
    let origin = "Origin: https://evil.example.org\r\n";
    let bodied = format!("{JSON}{origin}{}", bearer(&secret));
    let mut got = vec![
        request(s.port, "GET", "/health", origin, "").await,
        request(s.port, "GET", "/nothing", origin, "").await,
        request(s.port, "OPTIONS", &format!("/f/{F}/messages"), origin, "").await,
        request(s.port, "GET", &format!("/f/{F}"), origin, "").await,
        request(s.port, "GET", &format!("/f/{F}/lines"), &bodied, "").await,
        request(s.port, "GET", &format!("/f/{F}/lines"), origin, "").await,
    ];
    got.push(
        request(
            s.port,
            "POST",
            &format!("/f/{F}/messages"),
            &bodied,
            r#"{"text":"x"}"#,
        )
        .await,
    );
    for g in got {
        for (name, _) in &g.headers {
            let name = name.to_ascii_lowercase();
            assert_ne!(name, "set-cookie");
            assert!(!name.starts_with("access-control-"), "{name}");
        }
    }
}

#[tokio::test]
async fn what_a_visitor_said_is_not_kept_by_a_cache() {
    let s = site().await;
    let secret = s.open().await;
    let got = s.get(&format!("/f/{F}/lines"), Some(&secret)).await;
    assert_eq!(got.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn body_over_8k_is_413() {
    let s = site().await;
    let path = format!("/f/{F}/messages");
    let body = format!(r#"{{"text":"{}"}}"#, "x".repeat(BODY_MAX));
    let got = request(s.port, "POST", &path, JSON, &body).await;
    assert_eq!(got.status, 413);
    assert!(got.json()["error"].is_string());
    assert_eq!(s.model.asks(), 0);
}

#[tokio::test]
async fn a_message_is_json_with_text() {
    let s = site().await;
    let path = format!("/f/{F}/messages");
    for body in ["not json", "[]", r#"{"text":5}"#, r#"{"text":"  "}"#, ""] {
        let got = request(s.port, "POST", &path, JSON, body).await;
        assert_eq!(got.status, 400, "{body}");
    }
    assert_eq!(s.model.asks(), 0);
}

#[tokio::test]
async fn another_site_cannot_post_without_asking() {
    // A form or a plain fetch from another page sends no preflight. With no
    // CORS header, asking for JSON stops it spending a stranger's allowance.
    let s = site().await;
    let path = format!("/f/{F}/messages");
    let plain = "Content-Type: text/plain\r\n";
    let got = request(s.port, "POST", &path, plain, r#"{"text":"hi"}"#).await;
    assert_eq!(got.status, 415);
    assert_eq!(s.model.asks(), 0);
}

#[tokio::test]
async fn unknown_project_is_404() {
    let s = site().await;
    for path in [
        "/f/nobody",
        "/f/nobody/lines",
        "/f/nobody/messages",
        "/",
        "/f/",
    ] {
        assert_eq!(s.get(path, None).await.status, 404, "{path}");
    }
    assert_eq!(
        s.say_at("nobody", None, "203.0.113.7", "hi").await.status,
        404
    );
    let stats = s.store.stats(store::day(NOW)).unwrap();
    assert_eq!(
        stats["factories"],
        json!({}),
        "no row for a name from outside"
    );
}

#[tokio::test]
async fn health_says_ok_and_nothing_else() {
    let s = site().await;
    let got = s.get("/health", None).await;
    assert_eq!(got.status, 200);
    assert_eq!(got.body, "ok");
}

#[tokio::test]
async fn log_lines_hold_no_text_or_address() {
    let s = site().await;
    let marker = "a-marker-from-the-visitor";
    let address = "203.0.113.77";
    let got = s.say_at(F, None, address, marker).await;
    let secret = got.json()["secret"].as_str().unwrap().to_owned();
    s.settled(&secret).await;
    s.say_at(F, None, address, &marker.repeat(100)).await;
    s.say_at(F, Some("a-wrong-secret"), address, marker).await;

    let logs = s.logs();
    assert!(logs.contains(F), "{logs}");
    for held in [
        marker,
        address,
        secret.as_str(),
        "a-wrong-secret",
        "a reply",
    ] {
        assert!(!logs.contains(held), "{held} in {logs}");
    }
    assert!(!s.hash(address).is_empty() && !logs.contains(&s.hash(address)));
}

// --- what the service bears ---------------------------------------------------

#[tokio::test]
async fn a_request_that_does_not_arrive_is_dropped() {
    let s = Build {
        options: Options {
            request: Duration::from_millis(100),
            ..Options::default()
        },
        ..Build::default()
    }
    .start()
    .await;
    let mut slow = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
    slow.write_all(b"GET /health HTTP/1.1\r\nHost:")
        .await
        .unwrap();
    let mut bytes = Vec::new();
    let read = slow.read_to_end(&mut bytes);
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .unwrap()
        .ok();
}

#[tokio::test]
async fn a_body_that_does_not_arrive_is_408() {
    let s = Build {
        options: Options {
            request: Duration::from_millis(100),
            ..Options::default()
        },
        ..Build::default()
    }
    .start()
    .await;
    let mut slow = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
    let head =
        format!("POST /f/{F}/messages HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n{JSON}\r\n{{");
    slow.write_all(head.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    let read = slow.read_to_end(&mut bytes);
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .unwrap()
        .ok();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.starts_with("HTTP/1.1 408"), "{text}");
}

#[tokio::test]
async fn a_connection_answers_one_request() {
    // An idle connection held open would hold one of the 256 places.
    let s = site().await;
    let mut stream = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let mut bytes = Vec::new();
    let read = stream.read_to_end(&mut bytes);
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&bytes).ends_with("ok"));
}

#[tokio::test]
async fn connections_are_bounded() {
    let _turn = MANY_CONNECTIONS.lock().await;
    assert_eq!(CONNECTIONS, 256);
    let s = site().await;
    let mut held = Vec::new();
    for _ in 0..CONNECTIONS {
        held.push(TcpStream::connect(("127.0.0.1", s.port)).await.unwrap());
    }
    // Each is accepted in turn, so give the server a moment to take them.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let port = s.port;
    let over = tokio::spawn(async move { request(port, "GET", "/health", "", "").await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !over.is_finished(),
        "a connection past the limit was served"
    );
    held.clear();
    let got = tokio::time::timeout(Duration::from_secs(5), over)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.status, 200);
}

// --- the page ----------------------------------------------------------------

const NOTICE: &str = "This is an automatic assistant for this project. It only knows what is \
                      public, and it can be wrong. Your chat is private from other visitors, and \
                      this browser is the only key to it. The project's operators can read it, \
                      and it is removed after 30 days. Please do not share secrets or personal \
                      data.";

fn asset(name: &str) -> String {
    let path = format!("{}/assets/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap()
}

/// The page's own scripts, one after the other.
fn scripts() -> String {
    [
        "concierge.js",
        "industry-concierge.model.js",
        "industry-concierge.render.js",
        "industry-concierge.state.js",
        "industry-concierge.wire.js",
    ]
    .iter()
    .map(|n| asset(n))
    .collect()
}

/// The part of `html` from each `<tag` to its `>`.
fn tags<'a>(html: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    html.match_indices(&open)
        .map(|(i, _)| {
            let rest = &html[i..];
            &rest[..rest.find('>').unwrap()]
        })
        .collect()
}

#[tokio::test]
async fn page_has_no_inline_script_or_style() {
    let s = site().await;
    let page = s.get(&format!("/f/{F}"), None).await.body;
    let scripts = tags(&page, "script");
    // One script, the page's module, and no import map.
    assert_eq!(scripts.len(), 1, "{page}");
    for tag in scripts {
        assert!(tag.contains("type=\"module\" src=\"/assets/"), "{tag}");
    }
    // It is empty: its code is in its file.
    assert!(page.matches("<script").count() == page.matches("></script>").count());
    assert!(!page.contains("<style"));
    assert!(!page.contains(" style="));
    for tag in tags(&page, "") {
        assert!(!tag.contains(" on"), "{tag}");
    }
}

#[tokio::test]
async fn page_says_the_notice_word_for_word() {
    let s = site().await;
    let page = s.get(&format!("/f/{F}"), None).await.body;
    assert!(page.contains(NOTICE), "{page}");
}

#[tokio::test]
async fn page_tells_its_script_the_project_and_the_repository() {
    let s = site().await;
    let page = s.get(&format!("/f/{OTHER}"), None).await.body;
    assert!(page.contains(r#"data-project="acme-site""#), "{page}");
    assert!(page.contains(r#"data-repo="acme/site""#), "{page}");
    assert!(page.contains(r#"data-open="true""#), "{page}");
}

/// Settings are checked when they load, but the page escapes what it writes
/// all the same: the template's escape, not one applied by hand.
#[tokio::test]
async fn page_writes_a_hostile_repository_as_text() {
    let hostile = r#"acme/"><script>alert('x')</script>&{{ x }}{repo}"#;
    let mut config = config();
    config.concierge.factories.get_mut(F).unwrap().repo = hostile.to_owned();
    let s = Build {
        config,
        ..Build::default()
    }
    .start()
    .await;
    let page = s.get(&format!("/f/{F}"), None).await;
    assert_eq!(page.status, 200);
    let body = page.body;
    assert!(!body.contains("<script>alert"), "{body}");
    assert!(
        body.contains(
            r#"data-repo="acme/&quot;&gt;&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;&amp;{{ x }}{repo}""#
        ),
        "{body}"
    );
    assert!(!body.contains("{%"), "{body}");
    assert!(!body.contains("{{ project"), "{body}");
}

#[tokio::test]
async fn page_of_a_closed_factory_has_no_box() {
    let s = site().await;
    s.facts.close(F);
    let page = s.get(&format!("/f/{F}"), None).await.body;
    assert!(page.contains(r#"data-open="false""#), "{page}");
    assert!(
        page.contains(r#"<form id="box" class="compose" hidden"#),
        "{page}"
    );
}

#[tokio::test]
async fn page_assets_are_all_served() {
    let s = site().await;
    let page = s.get(&format!("/f/{F}"), None).await.body;
    let theme = s.get(assets::THEME_BEESKNEES26_CSS, None).await;
    assert_eq!(theme.status, 200);
    assert!(
        theme
            .header("content-type")
            .unwrap()
            .starts_with("text/css")
    );

    let mut paths: Vec<String> = Vec::new();
    for text in [page.as_str(), theme.body.as_str()] {
        // Each path the page or the theme names, from its opening quote:
        // the scripts the page preloads under their plain names among them.
        for from in ["\"/assets/", "\"/vendor/", "\"/crates/"] {
            for (i, _) in text.match_indices(from) {
                let rest = &text[i + 1..];
                let end = rest.find('"').unwrap();
                paths.push(rest[..end].to_owned());
            }
        }
    }
    assert!(paths.iter().any(|p| p.ends_with(".woff2")), "{paths:?}");
    assert!(paths.iter().any(|p| p.ends_with(".js")), "{paths:?}");
    assert!(
        !theme.body.contains("url(\"/fun/"),
        "CSP aside, no such path"
    );
    for path in paths {
        let got = s.get(&path, None).await;
        assert_eq!(got.status, 200, "{path}");
        assert_eq!(got.header("x-content-type-options"), Some("nosniff"));
        // A name that holds a hash never changes its bytes; a font may,
        // and a script under the plain name an import asks for is checked
        // before each use.
        let hashed = assets::FILES.iter().any(|a| a.path == path);
        let plain = assets::PLAIN.iter().any(|(p, _)| *p == path);
        let cache = if hashed {
            "public, max-age=31536000, immutable"
        } else if plain {
            "no-cache"
        } else {
            "max-age=3600"
        };
        assert_eq!(got.header("cache-control"), Some(cache), "{path}");
        if plain {
            assert!(got.header("etag").is_some(), "{path}");
        }
    }
    // The page names its module and styles by hash, and preloads every
    // script the module imports at the path the import asks for.
    for a in assets::FILES
        .iter()
        .filter(|a| a.kind == "text/css; charset=utf-8")
    {
        assert!(page.contains(a.path), "{} is not on the page", a.path);
    }
    assert!(page.contains(assets::CONCIERGE_JS));
    for path in assets::CONCIERGE_JS_IMPORTS {
        assert!(
            page.contains(&format!("<link rel=\"modulepreload\" href=\"{path}\">")),
            "{path} is not preloaded"
        );
    }
    for want in [
        "/assets/industry-concierge.render.js",
        "/crates/workshop/assets/kit.js",
        "/crates/workshop/assets/industry-ask.render.js",
        "/vendor/tehas/host/fun/kit/feed.js",
        "/vendor/tehas/host/fun/kit/press.js",
        "/vendor/tehas/host/fun/kit/vendor/solid.js",
    ] {
        assert!(assets::CONCIERGE_JS_IMPORTS.contains(&want), "{want}");
    }
    let licence = s.get("/assets/IBMPlex-OFL.txt", None).await;
    assert_eq!(licence.status, 200);
}

#[tokio::test]
async fn scripts_and_styles_go_out_gzip_to_a_browser_that_takes_it() {
    let s = site().await;
    let gzip = "Accept-Encoding: gzip\r\n";
    let plain = include_bytes!("../../assets/concierge.js");
    let js = request(s.port, "GET", assets::CONCIERGE_JS, gzip, "").await;
    assert_eq!(js.status, 200);
    assert_eq!(js.header("content-encoding"), Some("gzip"));
    assert_eq!(js.header("vary"), Some("accept-encoding"));
    assert_eq!(
        js.header("cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    let packed = site::gzip::gzip(plain).unwrap();
    assert_eq!(
        js.header("content-length"),
        Some(packed.len().to_string().as_str())
    );

    let js = s.get(assets::CONCIERGE_JS, None).await;
    assert_eq!(js.header("content-encoding"), None);
    assert_eq!(js.header("vary"), Some("accept-encoding"));
    assert_eq!(js.body.as_bytes(), plain);

    // A font is compressed already.
    let font = request(s.port, "GET", "/assets/IBMPlexSans-400.woff2", gzip, "").await;
    assert_eq!(font.status, 200);
    assert_eq!(font.header("content-encoding"), None);
}

#[tokio::test]
async fn page_assets_are_a_fixed_list() {
    let s = site().await;
    for path in [
        "/assets/concierge.test.html",
        "/assets/../src/web.rs",
        "/assets/%2e%2e/Cargo.toml",
        "/assets/",
        "/assets/nothing.css",
        // The scripts and styles by fixed names: the page names them by hash.
        "/assets/concierge.js",
        "/assets/concierge.css",
        "/assets/kit.js",
        "/assets/theme-beesknees26.css",
        "/assets/theme-industry.css",
    ] {
        assert_eq!(s.get(path, None).await.status, 404, "{path}");
    }
}

#[tokio::test]
async fn page_script_has_no_way_to_make_html() {
    // The page's own scripts and the workshop's helpers they load.
    let script = scripts()
        + &asset("../../workshop/assets/kit.js")
        + &asset("../../workshop/assets/industry-ask.render.js");
    for sink in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "eval(",
        "new Function",
        "DOMParser",
        "createContextualFragment",
        "srcdoc",
        "setAttribute(\"style",
        "location.hash",
        "location.search",
    ] {
        assert!(!script.contains(sink), "{sink}");
    }
}

#[tokio::test]
async fn page_script_keeps_the_secret_out_of_urls() {
    let script = scripts();
    // One place builds the header, and no URL is built from the secret.
    assert_eq!(script.matches("Bearer").count(), 1);
    assert!(script.contains("\"concierge:\" + "));
}

#[tokio::test]
async fn page_look_comes_from_the_factory_release() {
    let s = site().await;
    let theme = s.get(assets::THEME_BEESKNEES26_CSS, None).await.body;
    assert_eq!(theme, site::theme::theme_at("/assets/"));
    let page = s.get(&format!("/f/{F}"), None).await.body;
    let first = page.find(assets::THEME_BEESKNEES26_CSS).unwrap();
    let added = page.find(assets::THEME_INDUSTRY_CSS).unwrap();
    assert!(first < added, "industry's additions follow the theme");
    for (name, bytes) in site::theme::FONTS {
        let got = s.get(&format!("/assets/{name}"), None).await;
        assert_eq!(got.status, 200, "{name}");
        assert_eq!(got.header("content-type"), Some("font/woff2"), "{name}");
        let length = bytes.len().to_string();
        assert_eq!(
            got.header("content-length"),
            Some(length.as_str()),
            "{name}"
        );
    }
}

// --- routes a client can twist -----------------------------------------------

#[tokio::test]
async fn head_and_strange_methods_are_not_routes() {
    // Only GET and POST are ever matched, so nothing answers a HEAD and a
    // method out of place is a 404: no 405 exists anywhere.
    let s = site().await;
    for path in [
        "/health",
        &format!("/f/{F}"),
        &format!("/f/{F}/lines"),
        assets::CONCIERGE_JS,
    ] {
        let got = request(s.port, "HEAD", path, "", "").await;
        assert_eq!(got.status, 404, "HEAD {path}");
    }
    let got = request(s.port, "HEAD", &format!("/f/{F}/messages"), JSON, "").await;
    assert_eq!(got.status, 404);
    for (method, path) in [
        ("POST", "/health"),
        ("PUT", "/health"),
        ("GET", format!("/f/{F}/messages").as_str()),
        ("DELETE", format!("/f/{F}").as_str()),
    ] {
        let got = request(s.port, method, path, "", "").await;
        assert_eq!(got.status, 404, "{method} {path}");
    }
    assert_eq!(s.model.asks(), 0);
}

#[tokio::test]
async fn a_trailing_slash_is_a_route_of_its_own() {
    // segments() keeps the empty last segment, so a slash ends a route of
    // its own and never reaches the route without it.
    let s = site().await;
    let paths = vec![
        "/health/".to_owned(),
        format!("/f/{F}/"),
        format!("/f/{F}/lines/"),
        format!("{}/", assets::CONCIERGE_JS),
    ];
    for path in paths {
        assert_eq!(s.get(&path, None).await.status, 404, "{path}");
    }
    let got = request(
        s.port,
        "POST",
        &format!("/f/{F}/messages/"),
        JSON,
        r#"{"text":"hi"}"#,
    )
    .await;
    assert_eq!(got.status, 404);
    assert_eq!(s.model.asks(), 0);
    assert_eq!(s.get("/health/", None).await.body, "Not found.\n");
}

#[tokio::test]
async fn a_reply_says_what_it_is() {
    let s = site().await;
    assert_eq!(
        s.get("/health", None).await.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(
        s.get(&format!("/f/{F}"), None).await.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    let took = s.say(None, "hello").await;
    assert_eq!(took.status, 202);
    assert_eq!(took.header("content-type"), Some("application/json"));
    let secret = took.json()["secret"].as_str().unwrap().to_owned();
    s.settled(&secret).await;
    let lines = s.get(&format!("/f/{F}/lines?after=0"), Some(&secret)).await;
    assert_eq!(lines.status, 200);
    assert_eq!(lines.header("content-type"), Some("application/json"));
}

#[tokio::test]
async fn not_found_is_plain_and_says_so() {
    let s = site().await;
    for path in ["/nothing", "/f/nobody", "/assets/nothing.css"] {
        let got = s.get(path, None).await;
        assert_eq!(got.status, 404, "{path}");
        assert_eq!(got.body, "Not found.\n", "{path}");
        assert_eq!(
            got.header("content-type"),
            Some("text/plain; charset=utf-8"),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_percent_stays_a_percent_in_a_name() {
    // segments() decodes nothing, so a name that only a decoder would read
    // as a known one never matches, and it opens no store row either.
    let s = site().await;
    for path in [
        "/f/acme%2Dweb",
        "/f/acme%2Fweb",
        "/f/acme%00web",
        "/f/acme-web/li%6e%65s",
    ] {
        assert_eq!(s.get(path, None).await.status, 404, "{path}");
    }
    let got = request(
        s.port,
        "POST",
        "/f/acme%2Dweb/messages",
        JSON,
        r#"{"text":"hi"}"#,
    )
    .await;
    assert_eq!(got.status, 404);
    assert_eq!(s.model.asks(), 0);
    assert_eq!(
        s.store.stats(store::day(NOW)).unwrap()["factories"],
        json!({}),
        "no row for a name a decoder alone would know"
    );
}

#[tokio::test]
async fn an_error_says_its_whole_sentence() {
    fn says(got: Got, status: u16, sentence: &str) {
        assert_eq!(got.status, status, "{}", got.body);
        assert_eq!(got.json(), json!({"error": sentence}), "{sentence}");
        assert_eq!(got.header("content-type"), Some("application/json"));
    }
    let s = site().await;
    let path = format!("/f/{F}/messages");
    says(
        s.get(&format!("/f/{F}/lines"), None).await,
        401,
        "This chat cannot be opened here.",
    );
    let plain = "Content-Type: text/plain\r\n";
    says(
        request(s.port, "POST", &path, plain, r#"{"text":"hi"}"#).await,
        415,
        "A message is sent as JSON.",
    );
    says(
        request(s.port, "POST", &path, JSON, "not json").await,
        400,
        "That is not a message.",
    );
    let body = format!(r#"{{"text":"{}"}}"#, "x".repeat(BODY_MAX));
    says(
        request(s.port, "POST", &path, JSON, &body).await,
        413,
        "That request is too large.",
    );
    assert_eq!(s.model.asks(), 0, "a bad request never asks");
    let secret = s.open().await;
    says(
        s.get(&format!("/f/{F}/lines?after=abc"), Some(&secret))
            .await,
        400,
        "That is not a line's number.",
    );
}

#[tokio::test]
async fn a_401_names_the_key_it_wants() {
    let s = site().await;
    let got = s.get(&format!("/f/{F}/lines"), None).await;
    assert_eq!(got.status, 401);
    assert_eq!(got.header("www-authenticate"), Some("Bearer"));
    let extra = format!("{JSON}Authorization: Basic abc\r\n");
    let got = request(
        s.port,
        "POST",
        &format!("/f/{F}/messages"),
        &extra,
        r#"{"text":"hi"}"#,
    )
    .await;
    assert_eq!(got.status, 401);
    assert_eq!(got.header("www-authenticate"), Some("Bearer"));
}

#[tokio::test]
async fn every_reply_carries_the_guard() {
    // finish() runs on the health check, a taken message and a 404 the same
    // way it does on a refusal: the page and an asset set their own policy
    // and caching first, everything else gets these.
    const GUARD_CSP: &str =
        "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    let s = site().await;
    let took = s.say(None, "hello").await;
    assert_eq!(took.status, 202);
    for got in [
        s.get("/health", None).await,
        took,
        s.get("/nothing", None).await,
    ] {
        assert_eq!(got.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(got.header("referrer-policy"), Some("no-referrer"));
        assert_eq!(got.header("cache-control"), Some("no-store"));
        assert_eq!(got.header("content-security-policy"), Some(GUARD_CSP));
    }
}
