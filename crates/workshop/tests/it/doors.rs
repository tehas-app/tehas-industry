//! The doors by which a program really asks the workshop, for any App of a
//! test: the socket of the Interface's program, the port for the annexes and
//! the senders, and the agent's socket for the queue. Each is opened by the
//! crate's own functions, as a start of the workshop opens it, so whatever they
//! check of a caller is checked here too. [`Doors::ask`] takes an address as
//! a people's site has it and asks where a program does. One that it does not know ends
//! the test.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::client::conn::http1::SendRequest;
use hyper::header::HeaderMap;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, UnixStream};
use workshop::web::App;
use workshop::{AnnexSocket, Handles, MillSocket, Moment, ProgramSocket};
use workshop_auth::Person;

/// What `hello` names as the people's address where a test does not ask it.
pub(crate) const LISTEN: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 9);

/// Answers the Interface's program on a new socket `at`, asked by `uid`, for the
/// people of `handles`.
pub(crate) fn program(app: &Arc<App>, at: &Path, uid: u32, listen: SocketAddr, handles: Handles) {
    let listener = std::os::unix::net::UnixListener::bind(at).unwrap();
    let socket = ProgramSocket { listener, uid };
    let app = Arc::clone(app);
    tokio::spawn(workshop::serve_program(app, socket, listen, handles));
}

/// Answers the annexes and the senders at the address given back. A test asks
/// from loopback, where a start lets in root alone, so every caller may ask.
pub(crate) fn port(app: &Arc<App>) -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let (app, socket) = (Arc::clone(app), AnnexSocket { listener });
    tokio::spawn(workshop::serve_annexes_for(app, socket, 1024, |_| true));
    at
}

/// Answers the agent of `factory`, which is `uid`, on a new socket `at`.
pub(crate) fn mill(app: &Arc<App>, at: &Path, factory: &str, uid: u32) {
    let socket = MillSocket {
        name: workshop::mill_socket(factory),
        listener: std::os::unix::net::UnixListener::bind(at).unwrap(),
        uid,
    };
    tokio::spawn(workshop::serve_mill(Arc::clone(app), socket));
}

/// The program's socket and the annexes' port of one App.
pub(crate) struct Doors {
    app: Arc<App>,
    socket: PathBuf,
    port: SocketAddr,
}

/// A whole answer.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
}

impl Answer {
    /// The body as JSON, null where it is none.
    pub(crate) fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }

    /// The status of a refusal, and its kind.
    pub(crate) fn refusal(&self) -> (u16, String) {
        let kind = self.json()["type"].as_str().unwrap_or_default().to_owned();
        (self.status, kind.rsplit(':').next().unwrap().to_owned())
    }
}

impl Doors {
    /// Both doors of `app`, for this user and the people that `app` itself holds.
    /// The socket is made in `dir`.
    pub(crate) fn of(app: &Arc<App>, dir: &Path) -> Doors {
        let socket = dir.join("ui.sock");
        let handles = workshop::handles_of(app.people());
        program(
            app,
            &socket,
            nix::unistd::getuid().as_raw(),
            LISTEN,
            handles,
        );
        Doors::at(app, socket, port(app))
    }

    /// The doors of an `app` that has both open already.
    pub(crate) fn at(app: &Arc<App>, socket: PathBuf, port: SocketAddr) -> Doors {
        Doors {
            app: Arc::clone(app),
            socket,
            port,
        }
    }

    /// The handle of a new sign-in of `person`.
    pub(crate) fn handle(&self, person: Person) -> String {
        let handle = self.app.people().open(person, Moment::now()).unwrap();
        handle.expose().to_owned()
    }

    /// The code that the program gets for the page of an annex at `origin`, for
    /// the sign-in of `handle`. The annex trades it at `/annex/<annex>/take`.
    pub(crate) async fn frame(&self, handle: &str, origin: &str, challenge: &str) -> String {
        let got = self.frame_asked(handle, origin, challenge).await;
        assert_eq!(got.status, 200, "{got:?}");
        got.json()["code"].as_str().unwrap().to_owned()
    }

    /// What the program is answered when it asks for the code of [`Doors::frame`].
    pub(crate) async fn frame_asked(&self, handle: &str, origin: &str, challenge: &str) -> Answer {
        let body = json!({"origin": origin, "challenge": challenge}).to_string();
        self.of_person(("POST", "/v1/people/frame"), handle, body)
            .await
    }

    /// Ends the sign-in of `handle`, as the program does when its person signs
    /// out.
    pub(crate) async fn sign_out(&self, handle: &str) -> Answer {
        self.of_person(("DELETE", "/v1/people"), handle, String::new())
            .await
    }

    /// A new connection to the port for the annexes and the senders, for a
    /// request that a test writes by hand.
    pub(crate) async fn port_line(&self) -> TcpStream {
        TcpStream::connect(self.port).await.unwrap()
    }

    /// The same to the program's socket.
    pub(crate) async fn socket_line(&self) -> UnixStream {
        UnixStream::connect(&self.socket).await.unwrap()
    }

    async fn of_person(&self, call: (&str, &str), handle: &str, body: String) -> Answer {
        let stream = self.socket_line().await;
        let ask = (call.0, "ui.sock", call.1);
        let body = Full::new(Bytes::from(body));
        whole(send(stream, ask, &[(PERSON, handle)], body).await).await
    }

    /// The answer to a read of the socket by its own `path`, for the sign-in of
    /// the handle `who` or for nobody, as far as its head.
    pub(crate) async fn read(&self, path: &str, who: Option<&str>) -> Response<Incoming> {
        let person = who.map(|handle| (PERSON, handle));
        let stream = self.socket_line().await;
        let none = Full::new(Bytes::new());
        send(stream, ("GET", "ui.sock", path), person.as_slice(), none).await
    }

    /// [`Doors::read`], whole.
    pub(crate) async fn get(&self, path: &str, who: Option<&str>) -> Answer {
        whole(self.read(path, who).await).await
    }

    /// The answer to `ask`, an address of a people's site, for the sign-in of
    /// the handle `who` or for nobody.
    pub(crate) async fn ask(
        &self,
        ask: Ask<'_>,
        who: Option<&str>,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Answer {
        let body = Full::new(Bytes::from(body.to_owned()));
        whole(self.open(ask, who, headers, body).await).await
    }

    /// The answer to `ask` as a call that the program passes on, whatever its
    /// address: for what the socket itself refuses there.
    pub(crate) async fn passed_on(
        &self,
        (method, host, path): Ask<'_>,
        headers: &[(&str, &str)],
    ) -> Answer {
        let stream = self.socket_line().await;
        let path = format!("/v1/public{path}");
        let none = Full::new(Bytes::new());
        whole(send(stream, (method, host, &path), headers, none).await).await
    }

    /// The answer to `ask` at the port for the annexes and the senders, whatever
    /// its address: for what the port itself refuses.
    pub(crate) async fn at_the_port(
        &self,
        ask: Ask<'_>,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Answer {
        let stream = self.port_line().await;
        let body = Full::new(Bytes::from(body.to_owned()));
        whole(send(stream, ask, headers, body).await).await
    }

    /// [`Doors::ask`] as far as the answer's head, for a stream.
    pub(crate) async fn open<B>(
        &self,
        ask: Ask<'_>,
        who: Option<&str>,
        headers: &[(&str, &str)],
        body: B,
    ) -> Response<Incoming>
    where
        B: hyper::body::Body<Data = Bytes> + Send + Unpin + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let (method, mut host, _) = ask;
        let (door, path, window) = place(ask);
        let mut with = headers.to_vec();
        if door == Door::Person {
            host = "ui.sock";
            for (name, _) in &mut with {
                assert_ne!(*name, "cookie", "{ask:?}: a handle says who asks there");
                if *name == "x-viewer" {
                    *name = VIEWER;
                }
            }
            with.extend(who.map(|handle| (PERSON, handle)));
            with.extend(window.map(|window| (VIEWER, window)));
        } else {
            assert_eq!(who, None, "{ask:?}: no handle is read there");
        }
        let ask = (method, host, path.as_str());
        match door {
            Door::Port => {
                let stream = self.port_line().await;
                send(stream, ask, &with, body).await
            }
            Door::Person | Door::Public => {
                let stream = self.socket_line().await;
                send(stream, ask, &with, body).await
            }
        }
    }
}

/// The person's handle, and the id of a window, on the program's socket.
pub(crate) const PERSON: &str = "x-industry-person";
const VIEWER: &str = "x-industry-viewer";

/// Who answers what is asked of an address of a people's site.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Door {
    /// The program's socket, for the person of a handle.
    Person,
    /// The program's socket, for a call that the program passes on as it came.
    Public,
    /// The port for the annexes and the senders.
    Port,
}

/// Where a program asks what a people's site has at an address, and the
/// window that its query names. There the site and the method are looked at
/// too: the same path is a page on one site and a call on another. A page, a
/// file and a step of the sign-in are the Interface's, and no call of these.
fn place<'a>(ask: Ask<'a>) -> (Door, String, Option<&'a str>) {
    let (method, host, whole) = ask;
    let (path, query) = whole.split_once('?').unwrap_or((whole, ""));
    let site = host.split('.').next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    let call = match (method, site, segments.as_slice()) {
        (_, _, ["annex", _, _, ..])
        | (_, "chat", ["api", _, "messages"] | ["api", _, "messages", _]) => {
            return (Door::Port, whole.to_owned(), None);
        }
        (_, _, ["host", _, ..]) => return (Door::Public, format!("/v1/public{whole}"), None),
        ("GET", "chat", ["api", "factories"]) => "factories".to_owned(),
        ("GET", "chat", ["api", f, what @ ("lines" | "events" | "queue" | "waits")])
        | ("POST", "chat", ["api", f, what @ ("say" | "control" | "queue" | "waits")])
        | ("POST", "industry", ["factory", f, what @ "milestones"]) => format!("f/{f}/{what}"),
        ("GET", "industry", ["factory", f, "milestones.json"]) => format!("f/{f}/milestones"),
        ("GET", "industry", ["factory", f, "releases.json"]) => format!("f/{f}/releases"),
        ("GET", "chat" | "industry", ["api", f, "ticket", n]) => format!("f/{f}/ticket/{n}"),
        ("GET", "chat" | "industry", ["api", f, "ticket", n, what @ "events"])
        | ("POST", "chat" | "industry", ["api", f, "ticket", n, what @ "act"]) => {
            format!("f/{f}/ticket/{n}/{what}")
        }
        _ => panic!("{ask:?}: no door of a program answers this"),
    };
    let window = |word: &&'a str| word.starts_with("viewer=");
    let (windows, rest): (Vec<_>, Vec<_>) = query.split('&').partition(window);
    let window = windows.first().map(|word| &word["viewer=".len()..]);
    let mark = if query.is_empty() { "" } else { "?" };
    let path = format!("/v1/{call}{mark}{}", rest.join("&"));
    (Door::Person, path, window)
}

/// A method, a host and a path.
pub(crate) type Ask<'a> = (&'a str, &'a str, &'a str);

async fn whole(got: Response<Incoming>) -> Answer {
    let (head, body) = got.into_parts();
    Answer {
        status: head.status.as_u16(),
        headers: head.headers,
        body: body.collect().await.unwrap().to_bytes(),
    }
}

/// One request on `stream`, answered as far as its head.
pub(crate) async fn send<S, B>(
    stream: S,
    ask: Ask<'_>,
    headers: &[(&str, &str)],
    body: B,
) -> Response<Incoming>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    B: hyper::body::Body<Data = Bytes> + Send + Unpin + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    send_on(line_on(stream).await, ask, headers, body).await
}

/// `stream` as a line that requests with a body `B` go over.
pub(crate) async fn line_on<S, B>(stream: S) -> SendRequest<B>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    B: hyper::body::Body<Data = Bytes> + Send + Unpin + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let shaken = hyper::client::conn::http1::handshake(TokioIo::new(stream));
    let (line, conn) = shaken.await.unwrap();
    tokio::spawn(conn);
    line
}

/// One request on `line`, answered as far as its head.
pub(crate) async fn send_on<B>(
    mut line: SendRequest<B>,
    (method, host, path): Ask<'_>,
    headers: &[(&str, &str)],
    body: B,
) -> Response<Incoming>
where
    B: hyper::body::Body<Data = Bytes> + Send + 'static,
{
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let answer = line.send_request(req.body(body).unwrap());
    // Longer than any press may take, for a test that moves the clock.
    let answer = tokio::time::timeout(Duration::from_secs(150), answer).await;
    answer.expect("no answer").unwrap()
}
