//! The agent's own socket for the queue (`src/inside/mill.rs`), beside the
//! program's: who is let in on each, what each answers, and what the
//! people's address does once the agent has a way of its own.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use queue::{Pin, State, View};
use serde_json::{Value, json};
use testing::TestDir;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio::sync::broadcast;
use workshop::web::{App, BODY_MAX};
use workshop::{MillSocket, ProgramSocket, mill_socket, serve_mill, serve_program};
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::{Kind, Sink};
use workshop_sync::Store;

use crate::support::{Double, FACTORY, LANDING, item};

const CHAT: &str = "chat.example.org";
/// A handle that is good on the program's socket.
const HANDLE: &str = "handle-1";

/// A workshop at the people's address, and at each socket it was handed.
struct Workshop {
    dir: TestDir,
    app: Arc<App>,
    store: Arc<Store>,
    session: Arc<Double>,
    people: SocketAddr,
}

/// An answer: the status, and the body as JSON, a queue's two times out.
type Answer = (u16, Value);

impl Workshop {
    /// One whose queue was read, with the program's socket for the uid
    /// `program` and the agent's for `agent`, each where there is one.
    async fn with(program: Option<u32>, agent: Option<u32>) -> Workshop {
        let dir = TestDir::new("mill");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(64);
        let session = Arc::new(Double::default());
        let sink: Arc<dyn Sink> = session.clone();
        let app = App::new(store.clone(), notify, vec![(FACTORY.to_owned(), sink)]);
        let mut view = View::default();
        for n in [9, 10] {
            view.loose.insert(n, item(n, State::CanStart));
        }
        app.synced(FACTORY, view, vec![9]).await.unwrap();
        let bind = |name| std::os::unix::net::UnixListener::bind(dir.path().join(name)).unwrap();
        if let Some(uid) = program {
            let listener = bind("ui.sock");
            let socket = ProgramSocket { listener, uid };
            let listen = ([127, 0, 0, 1], 1).into();
            tokio::spawn(serve_program(
                Arc::clone(&app),
                socket,
                listen,
                Arc::new(|handle| {
                    (handle == HANDLE).then(|| Person::new("person-1".into(), "made-up".into()))
                }),
            ));
        }
        if let Some(uid) = agent {
            let listener = bind("mill.sock");
            tokio::spawn(serve_mill(
                Arc::clone(&app),
                MillSocket {
                    name: mill_socket(FACTORY),
                    listener,
                    uid,
                },
            ));
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let people = listener.local_addr().unwrap();
        tokio::spawn(Arc::clone(&app).serve(listener));
        Workshop {
            dir,
            app,
            store,
            session,
            people,
        }
    }

    fn sign_in(&self) {
        let origin = format!("https://{LANDING}");
        self.app.sign_in_with(Arc::new(Auth::new(Sites { origin })));
    }

    /// A socket for `factory`'s sessions, which this user may ask on.
    fn socket_of(&self, factory: &str) -> String {
        let name = mill_socket(factory);
        let listener = std::os::unix::net::UnixListener::bind(self.at(&name)).unwrap();
        let uid = own_uid();
        let socket = MillSocket {
            name: name.clone(),
            listener,
            uid,
        };
        tokio::spawn(serve_mill(Arc::clone(&self.app), socket));
        name
    }

    fn at(&self, socket: &str) -> PathBuf {
        self.dir.path().join(socket)
    }

    /// A call on `socket`, with these headers.
    async fn on(
        &self,
        socket: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Answer {
        let stream = UnixStream::connect(self.at(socket)).await.unwrap();
        call(stream, method, path, headers, body).await
    }

    /// The queue on the agent's socket: read, or moved by `body`.
    async fn agent(&self, factory: &str, method: &str, body: &str) -> Answer {
        let path = workshop::mill_queue(factory);
        self.on("mill.sock", method, &path, &[("host", "x")], body)
            .await
    }

    /// The queue at the people's address, from this machine, by a window or
    /// by nobody.
    async fn people(
        &self,
        factory: &str,
        method: &str,
        viewer: Option<&str>,
        body: &str,
    ) -> Answer {
        let stream = TcpStream::connect(self.people).await.unwrap();
        let mut headers = vec![("host", CHAT)];
        headers.extend(viewer.map(|v| ("x-viewer", v)));
        let path = format!("/api/{factory}/queue");
        call(stream, method, &path, &headers, body).await
    }

    fn priority(&self) -> Vec<Pin> {
        self.store.order(FACTORY).unwrap().priority
    }

    /// What the chat says was done, and by whom.
    fn notes(&self) -> Vec<String> {
        let lines = self.store.since(FACTORY, 0, 1000).unwrap();
        let notes = lines.into_iter().filter(|(_, l)| l.kind == Kind::Note);
        notes.map(|(_, l)| l.text).collect()
    }
}

async fn call<S>(
    stream: S,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Answer
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let io = TokioIo::new(stream);
    let (mut tx, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(conn);
    let mut req = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let req = req.body(Full::new(Bytes::from(body.to_owned()))).unwrap();
    let got = tx.send_request(req).await.unwrap();
    let status = got.status().as_u16();
    let body = got.into_body().collect().await.unwrap().to_bytes();
    let mut body: Value = serde_json::from_slice(&body)
        .unwrap_or_else(|_| json!(String::from_utf8_lossy(&body).into_owned()));
    if let Some(queue) = body.as_object_mut() {
        queue.remove("age");
        queue.remove("generatedAt");
    }
    (status, body)
}

fn own_uid() -> u32 {
    nix::unistd::getuid().as_raw()
}

fn pin(issue: u64) -> String {
    json!({"kind": "pin", "pin": {"issue": issue}, "at": 0}).to_string()
}

/// Whether a peer of this test's uid is closed on, with no byte said, on
/// `socket`, whatever it asks.
async fn refused(w: &Workshop, socket: &str, path: &str) -> bool {
    let mut stream = UnixStream::connect(w.at(socket)).await.unwrap();
    let ask = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    // The other end may be gone already.
    let _ = stream.write_all(ask.as_bytes()).await;
    let mut got = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut got));
    // An end or a reset, by whether the ask lay there unread.
    let _ = end.await.expect("the connection is closed");
    got.is_empty()
}

/// Both sockets at once, each for one user. The test is one user, so it is
/// the program's in one workshop and the agent's in the other.
#[tokio::test]
async fn each_socket_lets_in_its_own_user_and_not_the_other_s() {
    let queue = workshop::mill_queue(FACTORY);
    let as_program = Workshop::with(Some(own_uid()), Some(own_uid() + 1)).await;
    assert!(!refused(&as_program, "ui.sock", "/v1/known").await);
    assert!(refused(&as_program, "mill.sock", &queue).await);
    let as_agent = Workshop::with(Some(own_uid() + 1), Some(own_uid())).await;
    assert!(refused(&as_agent, "ui.sock", "/v1/known").await);
    assert!(!refused(&as_agent, "mill.sock", &queue).await);
}

/// The same asks, in the same order, of a workshop by the agent's socket and
/// of one that has none by the people's address: the same answers, the same
/// order kept, the same words in the chat, and nothing told to millwright,
/// who made the moves.
#[tokio::test]
async fn the_socket_answers_as_the_people_s_address_did() {
    let new = Workshop::with(None, Some(own_uid())).await;
    let old = Workshop::with(None, None).await;
    let big = " ".repeat(BODY_MAX + 1);
    for (factory, method, body, status) in [
        (FACTORY, "GET", "", 200),
        (FACTORY, "POST", pin(10).as_str(), 200),
        (FACTORY, "GET", "", 200),
        (FACTORY, "POST", &pin(77), 409),
        (FACTORY, "POST", "{}", 400),
        (FACTORY, "POST", &big, 413),
        ("other", "GET", "", 404),
        ("other", "POST", &pin(10), 404),
    ] {
        let got = new.agent(factory, method, body).await;
        assert_eq!(got.0, status, "{method} {factory}: {got:?}");
        let was = old.people(factory, method, None, body).await;
        assert_eq!(got, was, "{method} {factory}");
    }
    for w in [&new, &old] {
        assert_eq!(w.priority(), [Pin::Issue(10)]);
        assert_eq!(
            w.notes(),
            ["Millwright moved #10 to Priority: it goes next"]
        );
        assert!(w.session.got().is_empty());
    }
}

/// The agent's socket has the queue and nothing else. The program's
/// reads and moves the queue for a person, and never as millwright.
#[tokio::test]
async fn the_agent_s_socket_has_the_queue_alone_and_the_program_s_is_for_people() {
    let w = Workshop::with(Some(own_uid()), Some(own_uid())).await;
    let queue = workshop::mill_queue(FACTORY);
    let people = format!("/api/{FACTORY}/queue");
    let say = format!("/v1/f/{FACTORY}/say");
    let presses = ["milestones", "ticket/9/act", "waits", "control"];
    let presses = presses.map(|p| format!("/v1/f/{FACTORY}/{p}"));
    let passed = format!("/v1/public{people}");
    let theirs = ["hello", "status", "usage", "live", "known", "activity"];
    let theirs = theirs.iter().chain(&["line", "factories", "annexes"]);
    let of_one = ["milestones", "releases", "ticket/9", "ticket/9/events"];
    let of_one = of_one.iter().chain(&["lines", "events", "waits"]);
    let of_one = of_one.map(|p| format!("/v1/f/{FACTORY}/{p}"));
    let theirs: Vec<String> = theirs.map(|p| format!("/v1/{p}")).chain(of_one).collect();
    let theirs = theirs.iter().map(|p| ("mill.sock", "GET", p.as_str()));
    for (socket, method, path) in theirs.chain([
        ("mill.sock", "GET", "/v1/public/host/bridge.json"),
        ("mill.sock", "POST", say.as_str()),
        ("mill.sock", "POST", presses[0].as_str()),
        ("mill.sock", "POST", presses[1].as_str()),
        ("mill.sock", "POST", presses[2].as_str()),
        ("mill.sock", "POST", presses[3].as_str()),
        ("mill.sock", "POST", &passed),
        ("ui.sock", "GET", &passed),
        ("ui.sock", "POST", &passed),
        ("mill.sock", "GET", &people),
        ("mill.sock", "PUT", &queue),
        ("mill.sock", "DELETE", &queue),
        ("ui.sock", "PUT", &queue),
        ("ui.sock", "DELETE", &queue),
        ("ui.sock", "POST", &people),
    ]) {
        let headers = [("host", CHAT), ("x-industry-person", HANDLE)];
        let (status, body) = w.on(socket, method, path, &headers, &pin(10)).await;
        // The program's calls have this path, and not these methods.
        let other_method = socket == "ui.sock" && path == queue;
        let want = if other_method { 405 } else { 404 };
        assert_eq!(status, want, "{socket} {method} {path}: {body}");
    }
    // The program's moves it for an operator alone, whom this handle does not
    // name, and never for millwright.
    let headers = [("host", "x"), ("x-industry-person", HANDLE)];
    let (status, body) = w.on("ui.sock", "POST", &queue, &headers, &pin(10)).await;
    assert_eq!(status, 403, "{body}");
    let read = w.on("ui.sock", "GET", &queue, &headers, "").await;
    assert_eq!(read.0, 200, "{read:?}");
    assert_eq!(read, w.agent(FACTORY, "GET", "").await);
    assert!(w.priority().is_empty());
    assert!(w.notes().is_empty());
}

/// Who asks on the agent's socket is known by the socket: a header that
/// names a window makes no window of it.
#[tokio::test]
async fn a_window_named_on_the_agent_s_socket_is_not_read() {
    let w = Workshop::with(None, Some(own_uid())).await;
    let path = workshop::mill_queue(FACTORY);
    let headers = [("host", "x"), ("x-viewer", "w1")];
    let (status, _) = w.on("mill.sock", "POST", &path, &headers, &pin(10)).await;
    assert_eq!(status, 200);
    assert_eq!(
        w.notes(),
        ["Millwright moved #10 to Priority: it goes next"]
    );
}

/// With the agent's socket, a move at the people's address is a window's: one
/// that names none is refused, and where people sign in, one with no person.
/// The agent asks on its socket.
#[tokio::test]
async fn with_the_socket_a_move_at_the_people_s_address_is_a_window_s() {
    let w = Workshop::with(None, Some(own_uid())).await;
    let (status, body) = w.people(FACTORY, "POST", None, &pin(10)).await;
    assert_eq!(
        (status, &body["title"]),
        (400, &json!("X-Viewer is missing"))
    );
    assert!(w.priority().is_empty());
    let (status, _) = w.people(FACTORY, "POST", Some("w1"), &pin(10)).await;
    assert_eq!(status, 200);
    assert_eq!(w.priority(), [Pin::Issue(10)]);

    let w = Workshop::with(None, Some(own_uid())).await;
    w.sign_in();
    for method in ["GET", "POST"] {
        let (status, _) = w.people(FACTORY, method, None, &pin(10)).await;
        assert_eq!(status, 401, "{method}");
    }
    assert!(w.priority().is_empty());
    // The sign-in is the people's: the agent's way asks for none.
    assert_eq!(w.agent(FACTORY, "POST", &pin(10)).await.0, 200);
}

/// Each factory's socket is for that factory's queue alone. Another's is not
/// there, read or moved, in the words for a name that nobody has.
#[tokio::test]
async fn a_factorys_socket_has_no_queue_but_that_factorys() {
    let w = Workshop::with(None, None).await;
    let another = w.socket_of("acme-api");
    for (method, body) in [("GET", ""), ("POST", pin(10).as_str())] {
        let ask = |factory: &str| {
            let path = workshop::mill_queue(factory);
            let another = &another;
            let w = &w;
            async move { w.on(another, method, &path, &[("host", "x")], body).await }
        };
        let (status, said) = ask(FACTORY).await;
        assert_eq!(status, 404, "{said}");
        assert_eq!(ask("nobody-has-this").await, (status, said));
    }
    assert!(w.priority().is_empty());
}

/// The people's address asks for a window from the moment the agent's socket
/// is given to be served, before anything runs there.
#[tokio::test]
async fn the_people_s_address_asks_for_a_window_once_serve_mill_is_called() {
    let w = Workshop::with(None, None).await;
    let listener = std::os::unix::net::UnixListener::bind(w.at("mill.sock")).unwrap();
    let uid = own_uid();
    let _never_polled = serve_mill(
        Arc::clone(&w.app),
        MillSocket {
            name: mill_socket(FACTORY),
            listener,
            uid,
        },
    );
    let (status, body) = w.people(FACTORY, "POST", None, &pin(10)).await;
    assert_eq!(
        (status, &body["title"]),
        (400, &json!("X-Viewer is missing"))
    );
    assert!(w.priority().is_empty());
    assert!(w.notes().is_empty());
}

/// With no socket of the agent's, whether the program has one or not, the
/// queue command's way is the people's address.
#[tokio::test]
async fn without_the_socket_the_queue_is_asked_at_the_people_s_address() {
    for program in [None, Some(own_uid())] {
        let w = Workshop::with(program, None).await;
        w.sign_in();
        assert_eq!(w.people(FACTORY, "GET", None, "").await.0, 200);
        assert_eq!(w.people(FACTORY, "POST", None, &pin(10)).await.0, 200);
        assert_eq!(
            w.notes(),
            ["Millwright moved #10 to Priority: it goes next"]
        );
    }
}
