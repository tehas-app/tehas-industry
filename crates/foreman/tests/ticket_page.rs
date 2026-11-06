//! The ticket page (spec `docs/specs/2026-11-05-ticket-state.md`, "The
//! ticket page"): served by foreman's chat site, with GitHub stood in for.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use foreman::auth::{Auth, COOKIE, Oauth, Person};
use foreman::github::Gh;
use foreman::pacer::Input;
use foreman::store::{ChatKind, ChatRow, HistoryRow, Store};
use foreman::ticket_chat::{self, Fut, Issues, Setup};
use foreman::web::{App, Sink};
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use queue::ticket::{Source, Step};
use queue::{Epic, Item, Pin, State, View};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

const MANAGED: &str = "acme-web";
const LABELS: &str = "acme-api";
const CHAT: &str = "chat.example.org";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "foreman-ticket-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

struct Quiet;

impl Sink for Quiet {
    fn input(&self, _: Input) {}
}

fn seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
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
        "url": "https://github.com/acme/acme-web/issues/1#issuecomment-1",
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
        "author": {"login": "janit"},
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "comments": {"nodes": comments},
        "timelineItems": {"nodes": []},
    })
}

/// GitHub, as the ticket page reaches it: the issues it has, and every
/// write made, with the token it was made with.
#[derive(Default)]
struct Fake {
    issues: Mutex<BTreeMap<u64, Value>>,
    writes: Mutex<Vec<(u64, Step, String)>>,
}

impl Fake {
    fn put(&self, v: Value) {
        let n = v["number"].as_u64().unwrap();
        self.issues.lock().unwrap().insert(n, v);
    }

    fn writes(&self) -> Vec<(u64, Step, String)> {
        self.writes.lock().unwrap().clone()
    }

    fn set_labels(&self, n: u64, labels: &[&str]) {
        let mut issues = self.issues.lock().unwrap();
        let i = issues.get_mut(&n).unwrap();
        i["labels"]["nodes"] = labels.iter().map(|l| json!({"name": l})).collect();
    }
}

fn login_of(token: &str) -> &str {
    match token {
        "tok-janit" => "janit",
        "tok-mate" => "teammate",
        _ => "someone",
    }
}

impl Issues for Fake {
    fn issue<'a>(&'a self, _repo: &'a str, n: u64) -> Fut<'a, Option<Value>> {
        let got = self.issues.lock().unwrap().get(&n).cloned();
        Box::pin(async move { Ok(got) })
    }

    fn write<'a>(
        &'a self,
        _repo: &'a str,
        n: u64,
        step: &'a Step,
        token: &'a str,
    ) -> Fut<'a, String> {
        let mut issues = self.issues.lock().unwrap();
        let count = self.writes.lock().unwrap().len();
        let url = format!("https://github.com/acme/acme-web/issues/{n}#issuecomment-{count}");
        if let Some(i) = issues.get_mut(&n) {
            let mut labels: BTreeSet<String> = i["labels"]["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l["name"].as_str().unwrap().to_owned())
                .collect();
            for l in &step.remove {
                labels.remove(*l);
            }
            labels.extend(step.add.iter().map(|l| (*l).to_owned()));
            i["labels"]["nodes"] = labels.iter().map(|l| json!({"name": l})).collect();
            let mut c = comment(login_of(token), &step.comment);
            c["createdAt"] = json!(stamp());
            c["url"] = json!(url);
            i["comments"]["nodes"].as_array_mut().unwrap().push(c);
        }
        self.writes
            .lock()
            .unwrap()
            .push((n, step.clone(), token.to_owned()));
        Box::pin(async move { Ok(url) })
    }
}

fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("Issue {issue}"),
        state,
    }
}

/// Epic #405 with parts #423, #424 and #425, in that order; loose #398,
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
                item(425, State::CanStart),
            ],
        },
    );
    let mut loose = BTreeMap::new();
    for n in [398, 399, 400] {
        loose.insert(n, item(n, State::CanStart));
    }
    View { epics, loose }
}

struct Server {
    _dir: Dir,
    addr: SocketAddr,
    store: Arc<Store>,
    fake: Arc<Fake>,
    janit: String,
    mate: String,
}

async fn server() -> Server {
    let d = dir();
    let store = Arc::new(Store::open(&d.0.join("chat.db")).unwrap());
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
    app.synced(MANAGED, view(), Vec::new(), Vec::new())
        .await
        .unwrap();
    app.synced(LABELS, view(), Vec::new(), Vec::new())
        .await
        .unwrap();
    let auth = Arc::new(Auth::new(
        Oauth {
            client_id: "client".into(),
            client_secret: "secret".into(),
            web: "https://github.com".into(),
            origin: "http://industry.example.org".into(),
        },
        Arc::new(Gh::new(1, 1, String::new())),
    ));
    let at = seconds();
    let janit = auth
        .open_session(Person::new("janit".into(), "tok-janit".into()), at)
        .unwrap();
    let mate = auth
        .open_session(Person::new("teammate".into(), "tok-mate".into()), at)
        .unwrap();
    app.sign_in_with(auth);
    let fake = Arc::new(Fake::default());
    for n in [398, 399, 423, 424, 425] {
        fake.put(issue(n, &["tehas:ready"], Vec::new()));
    }
    fake.put(issue(400, &["tehas:ready", "tehas:running"], Vec::new()));
    let markers: BTreeSet<String> = ["janit".to_owned()].into();
    app.keep_tickets(
        vec![
            Setup {
                factory: MANAGED.into(),
                repo: "acme/acme-web".into(),
                tickets: settings::Tickets::Managed,
                markers: markers.clone(),
            },
            Setup {
                factory: LABELS.into(),
                repo: "acme/acme-api".into(),
                tickets: settings::Tickets::Labels,
                markers,
            },
        ],
        fake.clone(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.clone().serve(listener));
    Server {
        _dir: d,
        addr,
        store,
        fake,
        janit,
        mate,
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
            req = req.header("cookie", format!("{COOKIE}={s}"));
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
    /// The next `ticket` event's data.
    async fn next(&mut self) -> Value {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let event: String = self.buf.drain(..end + 2).collect();
                let data: String = event
                    .lines()
                    .filter_map(|l| l.strip_prefix("data: "))
                    .collect();
                if event.lines().any(|l| l == "event: ticket") {
                    return serde_json::from_str(&data).unwrap();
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

#[tokio::test]
async fn a_chat_is_seen_only_by_its_person() {
    let s = server().await;
    let mine = s.say(&s.janit, 398, "Only for me to read").await;
    assert_eq!(texts(&mine), ["Only for me to read"]);
    assert_eq!(mine["chat"][0]["kind"], "say");
    let theirs = s.view(&s.mate, MANAGED, 398).await;
    assert!(!theirs.to_string().contains("Only for me"), "{theirs}");
    let other_ticket = s.view(&s.janit, MANAGED, 399).await;
    assert!(!other_ticket.to_string().contains("Only for me"));
    // Their stream starts from their own view too.
    let mut stream = s.stream(&s.mate, 398).await;
    assert!(!stream.next().await.to_string().contains("Only for me"));
    // A row of someone else's chat cannot be logged by naming its id.
    let id = mine["chat"][0]["id"].as_i64().unwrap();
    let (status, _) = s
        .act(&s.mate, MANAGED, 398, json!({"kind": "log", "row": id}))
        .await;
    assert_eq!(status, 404);
    assert!(s.fake.writes().is_empty());
}

#[tokio::test]
async fn a_stream_for_398_carries_nothing_of_399() {
    let s = server().await;
    let mut stream = s.stream(&s.janit, 398).await;
    let first = stream.next().await;
    assert_eq!(first["issue"], 398);
    s.say(&s.janit, 399, "about the other one").await;
    s.act(
        &s.mate,
        MANAGED,
        399,
        json!({"kind": "hold", "reason": "not yet"}),
    )
    .await;
    s.say(&s.janit, 398, "about this one").await;
    loop {
        let v = stream.next().await;
        assert_eq!(v["issue"], 398);
        let text = v.to_string();
        assert!(
            !text.contains("other one") && !text.contains("not yet"),
            "{text}"
        );
        if text.contains("about this one") {
            break;
        }
    }
}

#[tokio::test]
async fn add_to_logbook_posts_one_comment_as_the_person() {
    let s = server().await;
    let v = s.say(&s.janit, 398, "Hold it until the spec merges.").await;
    let id = v["chat"][0]["id"].as_i64().unwrap();
    let (status, after) = s
        .act(&s.janit, MANAGED, 398, json!({"kind": "log", "row": id}))
        .await;
    assert_eq!(status, 200, "{after}");
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1);
    let (n, step, token) = &writes[0];
    assert_eq!((*n, token.as_str()), (398, "tok-janit"));
    assert_eq!(step.comment, "Hold it until the spec merges.");
    assert!(step.add.is_empty() && step.remove.is_empty());
    let row = &after["chat"][0];
    assert_eq!(row["id"], id);
    assert!(row["logged"].as_str().unwrap().contains("/issues/398#"));
    // The logbook has it, as janit's.
    let last = after["logbook"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["who"], "janit");
    assert_eq!(last["text"], "Hold it until the spec merges.");
    // Pressed again, nothing more is posted.
    let (again, _) = s
        .act(&s.janit, MANAGED, 398, json!({"kind": "log", "row": id}))
        .await;
    assert_eq!(again, 409);
    assert_eq!(s.fake.writes().len(), 1);
    // The page sends a row, never text of its own to post.
    let (status, _) = s
        .act(
            &s.janit,
            MANAGED,
            398,
            json!({"kind": "log", "text": "made up"}),
        )
        .await;
    assert_eq!(status, 400);
    assert_eq!(s.fake.writes().len(), 1);
}

#[tokio::test]
async fn a_press_on_a_locked_ticket_is_refused() {
    let s = server().await;
    let v = s.view(&s.janit, MANAGED, 400).await;
    assert!(v["lock"].as_str().unwrap().contains("A cycle runs on it"));
    for a in v["actions"].as_array().unwrap() {
        assert_eq!(a["enabled"], false, "{a}");
    }
    let (status, why) = s
        .act(
            &s.janit,
            MANAGED,
            400,
            json!({"kind": "hold", "reason": "wait"}),
        )
        .await;
    assert_eq!(status, 409);
    assert!(
        why["error"].as_str().unwrap().contains("until it stops"),
        "{why}"
    );
    let row = s.say(&s.janit, 400, "Is it going well?").await["chat"][0]["id"].clone();
    let (status, _) = s
        .act(&s.janit, MANAGED, 400, json!({"kind": "log", "row": row}))
        .await;
    assert_eq!(status, 409);
    // A page drawn before the cycle started still offers Hold; the server
    // reads the ticket again when the press comes.
    let before = s.view(&s.janit, MANAGED, 398).await;
    assert_eq!(action(&before, "hold")["enabled"], true);
    s.fake.set_labels(398, &["tehas:ready", "tehas:running"]);
    let (status, _) = s
        .act(
            &s.janit,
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
    let v = s.view(&s.janit, MANAGED, 425).await;
    let line = v["waits"]["text"].as_str().unwrap();
    assert_eq!(
        line,
        "Part 3 of epic #405. It waits on #423 and #424, and can be assigned to be worked on once they close."
    );
    assert_eq!(v["waits"]["on"], json!([423, 424]));
    for kind in ["start", "retry", "plan"] {
        assert_eq!(action(&v, kind)["enabled"], false, "{kind}");
    }
    assert_eq!(action(&v, "hold")["enabled"], true);
    assert_eq!(action(&v, "top")["enabled"], true);
    for kind in ["start", "plan", "refine", "retry"] {
        let (status, why) = s.act(&s.janit, MANAGED, 425, json!({"kind": kind})).await;
        assert_eq!(status, 409, "{kind}");
        assert!(
            why["error"].as_str().unwrap().contains("#423 and #424"),
            "{why}"
        );
    }
    assert!(s.fake.writes().is_empty());
    // The logbook stays open.
    let row = s.say(&s.janit, 425, "Noted.").await["chat"][0]["id"].clone();
    let (status, _) = s
        .act(&s.janit, MANAGED, 425, json!({"kind": "log", "row": row}))
        .await;
    assert_eq!(status, 200);
    // The first part waits on nothing.
    let first = s.view(&s.janit, MANAGED, 423).await;
    assert!(first["waits"].is_null());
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
    let janit = s.view(&s.janit, MANAGED, 398).await;
    let line = &janit["chat"][0];
    assert_eq!(line["kind"], "line");
    assert_eq!(line["text"], "teammate held this: waits for the spec");
    assert!(line["logged"].is_string());
    // Held, the button is Release, which assigns work, so it is janit's.
    assert_eq!(action(&janit, "release")["enabled"], true);
    assert_eq!(action(&v, "release")["enabled"], false);
    assert_eq!(
        action(&v, "release")["why"],
        json!(ticket_chat::NOT_ALLOWED)
    );
}

#[tokio::test]
async fn an_answer_counts_only_from_an_account_the_factory_takes_work_from() {
    let s = server().await;
    let question = comment(
        "tehas-app[bot]",
        "The plan has one open point.\n\n- [ ] Update this issue\n- [ ] End this planning session",
    );
    s.fake.put(issue(398, &["tehas:question"], vec![question]));
    let theirs = s.view(&s.mate, MANAGED, 398).await;
    assert_eq!(
        theirs["question"]["choices"],
        json!(["Update this issue", "End this planning session"])
    );
    assert_eq!(theirs["question"]["why"], json!(ticket_chat::NOT_ALLOWED));
    let (status, _) = s
        .act(
            &s.mate,
            MANAGED,
            398,
            json!({"kind": "answer", "choice": "Update this issue"}),
        )
        .await;
    assert_eq!(status, 409);
    let (status, _) = s
        .act(
            &s.janit,
            MANAGED,
            398,
            json!({"kind": "answer", "choice": "Something else"}),
        )
        .await;
    assert_eq!(status, 409);
    assert!(s.fake.writes().is_empty());
    let (status, _) = s
        .act(
            &s.janit,
            MANAGED,
            398,
            json!({"kind": "answer", "choice": "Update this issue"}),
        )
        .await;
    assert_eq!(status, 200);
    let writes = s.fake.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].1.comment, "janit answered: Update this issue");
    assert_eq!(writes[0].2, "tok-janit");
}

#[tokio::test]
async fn to_the_top_puts_it_first_in_priority() {
    let s = server().await;
    let (status, _) = s.act(&s.mate, MANAGED, 399, json!({"kind": "top"})).await;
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
    let v = s.view(&s.janit, MANAGED, 398).await;
    let book = v["logbook"].as_array().unwrap();
    assert_eq!(book.len(), 2);
    assert_eq!(book[0]["kind"], "opened");
    assert_eq!(book[1]["text"], "Decided: the chat stays in industry.");
    for e in book {
        let keys: BTreeSet<&str> = e.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["at", "kind", "text", "url", "who"].into());
    }
    // The script draws the logbook as a list with no form, box or button.
    let js = include_str!("../assets/ticket.js");
    let logbook = js.split("function logbook(v)").nth(1).unwrap();
    let logbook = logbook.split("function draw()").next().unwrap();
    for control in ["\"button\"", "\"textarea\"", "\"input\"", "\"form\""] {
        assert!(!logbook.contains(control), "the logbook draws a {control}");
    }
}

#[tokio::test]
async fn the_page_names_no_label() {
    let s = server().await;
    let hold = queue::ticket::hold_comment("janit", "waits for #423", &[]);
    s.fake.put(issue(398, &[], vec![comment("janit", &hold)]));
    s.fake.put(issue(
        399,
        &["tehas:question", "needs-human-attention", "tehas:blocked"],
        vec![comment("tehas-app[bot]", "- [ ] Retry\n- [ ] Leave it")],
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
                source: Source::Person("janit".into()),
                what: queue::ticket::words("tehas:ready", true, Some("janit")),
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
        let v = s.view(&s.janit, f, n).await.to_string();
        assert!(
            !v.contains("tehas:") && !v.contains("needs-human"),
            "{f} #{n}: {v}"
        );
    }
    let held = s.view(&s.janit, MANAGED, 398).await;
    assert_eq!(held["state"]["says"], "Held: waits for #423");
    assert_eq!(held["logbook"][1]["kind"], "hold");
    assert_eq!(
        held["logbook"][1]["text"],
        "janit held this: waits for #423"
    );
    let (status, page) = s
        .ask(
            "GET",
            &format!("/{MANAGED}/ticket/398"),
            Some(&s.janit),
            None,
        )
        .await;
    assert_eq!(status, 200);
    let js = include_str!("../assets/ticket.js");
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
                Some(&s.janit),
                None,
            )
            .await;
        assert_eq!(status, 400, "{bad}");
        let (status, _) = s
            .ask(
                "GET",
                &format!("/{MANAGED}/ticket/{bad}"),
                Some(&s.janit),
                None,
            )
            .await;
        assert_eq!(status, 400, "page {bad}");
    }
    let (status, _) = s
        .ask(
            "GET",
            &format!("/api/{MANAGED}/ticket/777"),
            Some(&s.janit),
            None,
        )
        .await;
    assert_eq!(status, 404);
    let (status, _) = s
        .ask(
            "POST",
            &format!("/api/{MANAGED}/ticket/777/say"),
            Some(&s.janit),
            Some(json!({"text": "hello"})),
        )
        .await;
    assert_eq!(status, 404);
    let (status, _) = s
        .ask("GET", "/api/elsewhere/ticket/398", Some(&s.janit), None)
        .await;
    assert_eq!(status, 404);
    let (status, page) = s
        .ask(
            "GET",
            &format!("/{MANAGED}/ticket/398"),
            Some(&s.janit),
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert!(page.contains("data-issue=\"398\""), "{page}");
    assert!(page.contains("<span class=\"who\">janit</span>"));
}

#[tokio::test]
async fn a_labels_factory_shows_the_page_without_actions() {
    let s = server().await;
    let hold = queue::ticket::hold_comment("janit", "not now", &[]);
    s.fake.put(issue(398, &[], vec![comment("janit", &hold)]));
    let v = s.view(&s.janit, LABELS, 398).await;
    assert_eq!(v["managed"], false);
    assert_eq!(v["actions"], json!([]));
    // No holds under labels: the labels alone say where it stands.
    assert_eq!(v["state"]["says"], "Not assigned");
    let (status, why) = s.act(&s.janit, LABELS, 398, json!({"kind": "start"})).await;
    assert_eq!(status, 409);
    assert_eq!(why["error"], ticket_chat::LABELS_ONLY);
    assert!(s.fake.writes().is_empty());
    let running = s.view(&s.janit, LABELS, 400).await;
    assert!(running["lock"].is_string());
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
    let before = s.store.chat(MANAGED, 398, "janit").unwrap().len();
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
                    Some(&s.janit),
                    Some(body),
                    origin,
                )
                .await;
            assert_eq!(resp.status(), 403, "{what} from {origin:?}");
        }
    }
    assert!(s.fake.writes().is_empty());
    assert_eq!(s.store.chat(MANAGED, 398, "janit").unwrap().len(), before);
    assert_eq!(s.store.order(MANAGED).unwrap().priority, order);
    // The same press from the chat site itself goes through.
    let (status, _) = s.act(&s.janit, MANAGED, 398, json!({"kind": "top"})).await;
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
fn the_choices_are_the_newest_question_s_checkboxes() {
    let i = issue(
        1,
        &[],
        vec![
            comment("bot", "- [ ] Old choice"),
            comment("bot", "Pick one:\n- [ ] Yes\n* [x] No\n- [ ]\nnot a box"),
            comment("janit", "No boxes here."),
        ],
    );
    assert_eq!(ticket_chat::choices(&i), ["Yes", "No"]);
}

#[test]
fn a_part_waits_on_the_open_parts_before_it_and_its_blockers() {
    let mut v = view();
    v.epics.get_mut(&405).unwrap().parts[2].state = State::Waits(vec![398]);
    assert_eq!(ticket_chat::waits_of(&v, 425), [398, 423, 424]);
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

fn row(id: i64, login: &str, at: i64, kind: ChatKind, text: &str) -> ChatRow {
    ChatRow {
        id,
        login: login.into(),
        at,
        kind,
        text: text.into(),
        logged: (kind == ChatKind::Press).then(|| "https://github.com/a/b/issues/1".into()),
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
        row(1, "janit", 100, ChatKind::Say, "Should it wait?"),
        row(3, "janit", 300, ChatKind::Press, "janit held this: waits"),
    ];
    let presses = [
        row(
            2,
            "teammate",
            200,
            ChatKind::Press,
            "teammate asked for a plan",
        ),
        own[1].clone(),
    ];
    let rows = [
        history(50, "the factory started planning"),
        history(250, "teammate asked for a plan"),
        history(320, "janit held this"),
        history(5000, "janit held this"),
    ];
    let t = ticket_chat::thread(&own, &presses, &rows, "janit");
    let shown: Vec<(&str, &str)> = t
        .iter()
        .map(|r| (r["kind"].as_str().unwrap(), r["text"].as_str().unwrap()))
        .collect();
    assert_eq!(
        shown,
        [
            ("line", "the factory started planning"),
            ("say", "Should it wait?"),
            ("line", "teammate asked for a plan"),
            ("press", "janit held this: waits"),
            ("line", "janit held this"),
        ]
    );
}

#[test]
fn a_store_keeps_each_person_s_chat_apart() {
    let d = dir();
    let store = Store::open(&d.0.join("chat.db")).unwrap();
    let a = store
        .chat_add("f", 398, "janit", 1, ChatKind::Say, "mine")
        .unwrap();
    store
        .chat_add("f", 398, "teammate", 2, ChatKind::Say, "theirs")
        .unwrap();
    store
        .chat_add("f", 399, "janit", 3, ChatKind::Say, "elsewhere")
        .unwrap();
    store
        .chat_add("f", 398, "teammate", 4, ChatKind::Press, "pressed")
        .unwrap();
    let mine = store.chat("f", 398, "janit").unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].text, "mine");
    assert!(store.chat_row("f", 398, "teammate", a).unwrap().is_none());
    assert!(store.chat_row("f", 399, "janit", a).unwrap().is_none());
    let presses = store.presses("f", 398).unwrap();
    assert_eq!(presses.len(), 1);
    assert_eq!(presses[0].login, "teammate");
    store
        .chat_logged(a, "https://github.com/a/b/issues/398#c")
        .unwrap();
    assert_eq!(
        store
            .chat_row("f", 398, "janit", a)
            .unwrap()
            .unwrap()
            .logged
            .as_deref(),
        Some("https://github.com/a/b/issues/398#c")
    );
    // An older store opens again and keeps them.
    drop(store);
    let again = Store::open(&d.0.join("chat.db")).unwrap();
    assert_eq!(again.chat("f", 398, "janit").unwrap().len(), 1);
}

#[tokio::test]
async fn the_page_and_its_files_are_served_and_cannot_be_framed() {
    let s = server().await;
    for (path, kind) in [
        ("/ticket.js", "text/javascript; charset=utf-8"),
        ("/ticket.css", "text/css; charset=utf-8"),
    ] {
        let resp = s.send("GET", path, None, None).await;
        assert_eq!(resp.status(), 200, "{path}");
        assert_eq!(resp.headers()["content-type"], kind);
    }
    let resp = s
        .send(
            "GET",
            &format!("/{MANAGED}/ticket/398"),
            Some(&s.janit),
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
