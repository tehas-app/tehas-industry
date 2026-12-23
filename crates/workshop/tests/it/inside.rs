//! The local socket the Interface's program asks (`src/inside/`), and the
//! program itself on the other end of it: a real App, its socket in a
//! folder of the test, and the landing page of both on one state at one
//! moment. How the two pages may differ is [`KNOWN`], and nowhere else.
//!
//! Both sides run in this one process, so what the pages keep for a whole
//! process, the version in the foot and the adapter's label, is set once for
//! the two: a difference there is not seen here.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::header::HeaderMap;
use hyper_util::rt::TokioIo;
use interface_auth::{Exchange, Secret};
use interface_model::hello::{Hello, OriginSite};
use interface_model::{Known as KnownModel, LineRows, activity, status, usage};
use interface_program::sessions::{Mount, default_bar};
use serde_json::{Value, json};
use testing::{TestDir, free_port};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio::sync::{broadcast, oneshot};
use workshop::web::App;
use workshop::{ProgramSocket, serve_program};
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::Sink;
use workshop_sync::obeya::ObeyaAccess;
use workshop_sync::{Act, Closed, Known as Settings, Store};

use crate::ports_fake::closed_items;
use crate::route_snapshots::raw;
use crate::support::{FACTORY, LANDING, OBEYA, OBEYA_KEY, OFF, Quiet, REPO, item};

/// Half a minute after the fixture of the token use was made.
const NOW: i64 = 1_793_534_437;
const PERSON: &str = "person-1";
const FACTORY_SITE: &str = "acme-web.example.org";

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    serde_json::from_str(&std::fs::read_to_string(path.join(name)).unwrap()).unwrap()
}

/// A workshop with its people's address and the program's socket.
struct Workshop {
    _dir: TestDir,
    app: Arc<App>,
    addr: SocketAddr,
    socket: PathBuf,
    /// What `hello` names as the people's address: free, for the program.
    listen: SocketAddr,
}

impl Workshop {
    /// One with nothing set or read, whose socket answers `uid`.
    async fn bare(uid: u32) -> Workshop {
        let dir = TestDir::new("inside");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(64);
        let tab: (String, Arc<dyn Sink>) = (FACTORY.to_owned(), Arc::new(Quiet));
        let app = App::new(store, notify, vec![tab]);
        app.draw_at(NOW);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(Arc::clone(&app).serve(listener));
        let socket = dir.path().join("ui.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let listen = SocketAddr::from(([127, 0, 0, 1], free_port()));
        tokio::spawn(serve_program(
            Arc::clone(&app),
            ProgramSocket { listener, uid },
            listen,
        ));
        Workshop {
            _dir: dir,
            app,
            addr,
            socket,
            listen,
        }
    }

    /// One whose reads all came, as the route snapshots build it, with the
    /// session cookie of [`PERSON`].
    async fn read() -> (Workshop, String) {
        let w = Workshop::bare(own_uid()).await;
        let app = &w.app;
        let mut view = queue::View::default();
        view.loose.insert(9, item(9, queue::State::CanStart));
        app.synced(FACTORY, view, vec![9]).await.unwrap();
        let origin = format!("https://{LANDING}");
        let auth = Arc::new(
            Auth::new(Sites {
                origin: origin.clone(),
            })
            .with_factories([FACTORY.to_owned()])
            .with_host_sites(true),
        );
        app.sign_in_with(Arc::clone(&auth));
        app.obeya_with(
            ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_owned()]),
        );
        app.set_known(Settings {
            factories: BTreeSet::from([FACTORY.to_owned(), OFF.to_owned()]),
            repos: BTreeMap::from([(FACTORY.to_owned(), REPO.to_owned())]),
            endpoints: vec![settings::view::Endpoint {
                pool: "main".into(),
                url: "https://gateway.example.org/main".into(),
                models: vec!["small".into()],
            }],
        });
        app.keep_milestones(
            vec![workshop_sync::milestones::Setup {
                factory: FACTORY.to_owned(),
                repo: REPO.to_owned(),
                release: None,
                mode: settings::Milestones::Industry,
                control: None,
            }],
            BTreeMap::new(),
        );
        app.set_status(serde_json::from_value(fixture("status.json")).unwrap());
        let used = serde_json::from_value(fixture("usage.json")).unwrap();
        app.set_usage(used, NOW - 20).unwrap();
        app.board().set_activity(vec![Act {
            seq: 1,
            at: NOW - 90,
            factory: FACTORY.to_owned(),
            issue: 9,
            verb: "start".to_owned(),
            detail: "It was next.".to_owned(),
        }]);
        // Two in flight now, where the answer above has its own count.
        let live = json!({"at": "2026-11-01T12:00:35Z", "live_at": "2026-11-01T12:00:35Z",
            "in_flight": [{"factory": FACTORY, "person": "-", "pool": "main",
                "model": "m", "requests": 2}],
            "seconds": null});
        let live = serde_json::from_value(live).unwrap();
        app.board().set_live(live, net::now());
        let closed = closed_items(&[json!({"__typename": "Issue", "number": 7,
            "title": "Draw the map", "state": "CLOSED", "stateReason": "COMPLETED",
            "closedAt": "2026-10-31T12:00:00Z", "body": "The map is drawn.",
            "labels": {"nodes": []}, "subIssues": {"nodes": []},
            "closedByPullRequestsReferences": {"nodes": []}})]);
        app.board()
            .closed_read(FACTORY, Closed::read(closed, NOW - 86_400 * 8), NOW - 60);
        let person = Person::new(PERSON.into(), "made-up".into());
        let id = auth.session_for(person, net::now()).unwrap();
        let cookie = format!("{}={id}", auth.names(&origin).0);
        (w, cookie)
    }

    /// One call on the socket: the status and the body.
    async fn call(&self, method: &str, path: &str) -> (u16, Bytes) {
        let stream = UnixStream::connect(&self.socket).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "ui.sock")
            .body(Full::new(Bytes::new()))
            .unwrap();
        let got = tx.send_request(req).await.unwrap();
        let status = got.status().as_u16();
        (status, got.into_body().collect().await.unwrap().to_bytes())
    }

    /// The answer of a call, as the program reads it.
    async fn model<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        let (status, body) = self.call("GET", path).await;
        assert_eq!(status, 200, "{path}");
        serde_json::from_slice(&body).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}

fn own_uid() -> u32 {
    nix::unistd::getuid().as_raw()
}

// --- the socket ----------------------------------------------------------------

/// A peer of another uid is closed on with no byte sent, whatever it asks.
/// The test is one user, so the socket is for the next one.
#[tokio::test]
async fn a_foreign_uid_is_refused_before_any_answer() {
    let w = Workshop::bare(own_uid() + 1).await;
    for ask in ["GET /v1/hello HTTP/1.1\r\nHost: ui.sock\r\n\r\n", ""] {
        let mut stream = UnixStream::connect(&w.socket).await.unwrap();
        // The other end may be gone already.
        let _ = stream.write_all(ask.as_bytes()).await;
        let mut got = Vec::new();
        let end = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut got));
        // An end or a reset, by whether the ask lay there unread.
        let _ = end.await.expect("the connection is closed");
        assert_eq!(got, b"", "{ask:?}");
    }
}

#[tokio::test]
async fn each_call_answers_its_model() {
    let (w, _) = Workshop::read().await;
    let want: status::View = serde_json::from_value(fixture("status.json")).unwrap();
    assert_eq!(w.model::<status::View>("/v1/status").await, want);

    let want: usage::Answer = serde_json::from_value(fixture("usage.json")).unwrap();
    assert_eq!(*w.model::<usage::Usage>("/v1/usage").await, want);

    let known: KnownModel = w.model("/v1/known").await;
    assert_eq!(known.factories, [OFF, FACTORY].map(str::to_owned).into());
    assert_eq!(known.repos[FACTORY], REPO);
    assert_eq!(known.endpoints[0].models, ["small"]);

    let acts: Vec<activity::Act> = w.model("/v1/activity").await;
    let act = |a: &activity::Act| (a.factory.clone(), a.issue, a.verb.clone());
    let got: Vec<_> = acts.iter().map(act).collect();
    assert_eq!(got, [(FACTORY.to_owned(), 9, "start".to_owned())]);

    let line: LineRows = w.model("/v1/line").await;
    let status = w.app.board().status().unwrap();
    let factories: Vec<&str> = status.lines.iter().map(|l| l.factory.as_str()).collect();
    assert_eq!(line.columns, factories);

    let hello: Hello = w.model("/v1/hello").await;
    assert_eq!(hello.listen, w.listen.to_string());
    assert_eq!(hello.factories, [FACTORY]);
    // Five files of 20 MiB together, in base64, and the message's text.
    assert!(hello.limits.say_body_max > (20 << 20) / 3 * 4);
    let factory = FACTORY.to_owned();
    let sites: Vec<_> = hello
        .origins
        .iter()
        .map(|o| (o.host.as_str(), o.site.clone()))
        .collect();
    assert_eq!(
        sites,
        [
            (LANDING, OriginSite::Landing),
            ("chat.example.org", OriginSite::Chat),
            ("acme-web-host.example.org", OriginSite::Host { factory }),
        ]
    );
}

/// The program stops on any tag but its own, so the tag `hello` names, the
/// one every line of the root's `Cargo.toml` pins and the program's are one.
#[tokio::test]
async fn hello_names_the_pinned_tag_and_industrys_version() {
    let (w, _) = Workshop::read().await;
    let hello: Hello = w.model("/v1/hello").await;
    assert_eq!(hello.api, interface_program::API_VERSION);
    assert_eq!(hello.interface, interface_program::INTERFACE_TAG);
    let pins: Vec<&str> = include_str!("../../../../Cargo.toml")
        .lines()
        .filter(|l| l.contains("https://github.com/tehas-app/tehas-interface\""))
        .collect();
    assert!(!pins.is_empty());
    for pin in pins {
        let tag = format!("tag = \"{}\"", hello.interface);
        assert!(pin.contains(&tag), "{pin}");
    }
    let version = format!("\nversion = \"{}\"\n", hello.industry);
    assert!(include_str!("../../../industry/Cargo.toml").contains(&version));
}

/// Before the first reads a call says so, and what no call names is not
/// there, the achievements among it.
#[tokio::test]
async fn what_is_not_read_or_not_there_is_a_problem() {
    let w = Workshop::bare(own_uid()).await;
    for (method, path, want) in [
        ("GET", "/v1/hello", 503),
        ("GET", "/v1/status", 503),
        ("GET", "/v1/line", 503),
        ("GET", "/v1/usage", 503),
        ("GET", "/v1/activity", 503),
        ("GET", "/v1/achievements", 404),
        ("GET", "/", 404),
        ("POST", "/v1/status", 404),
    ] {
        let (status, body) = w.call(method, path).await;
        assert_eq!(status, want, "{method} {path}");
        let problem: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(problem["status"], json!(want), "{method} {path}");
    }
    assert_eq!(
        w.model::<KnownModel>("/v1/known").await,
        KnownModel::default()
    );
}

// --- the program ---------------------------------------------------------------

/// Signs [`PERSON`] in for the one code, with nobody outside asked.
struct Provider;

impl Exchange for Provider {
    fn link(&self, _: &str, state: &str) -> Result<String, String> {
        Ok(format!("https://provider.example/?state={state}"))
    }

    async fn person(&self, _: &str, code: &Secret) -> Result<interface_auth::Person, String> {
        match code.expose() {
            "good" => Ok(interface_auth::Person::new(PERSON.into(), "made-up".into())),
            _ => Err("no such code".to_owned()),
        }
    }
}

/// The program, started on a workshop's socket.
struct Program {
    addr: SocketAddr,
    stop: oneshot::Sender<()>,
    life: tokio::task::JoinHandle<Result<(), interface_program::Error>>,
}

impl Program {
    async fn start(w: &Workshop) -> Program {
        let (stop, stopped) = oneshot::channel::<()>();
        let mount = Mount {
            exchange: Provider,
            bar: default_bar(),
            clock: Arc::new(|| NOW),
            obeya: None,
        };
        let socket = w.socket.clone();
        let life = tokio::spawn(async move {
            let stopped = async move {
                let _ = stopped.await;
            };
            interface_program::run_with(&socket, stopped, mount).await
        });
        for _ in 0..200 {
            if TcpStream::connect(w.listen).await.is_ok() {
                return Program {
                    addr: w.listen,
                    stop,
                    life,
                };
            }
            assert!(!life.is_finished(), "the program ended: {:?}", life.await);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the program does not listen");
    }

    /// Signs in as a browser does, and gives back the session's cookie.
    async fn sign_in(&self) -> String {
        let back = "/auth/signin?back=%2F";
        let (status, headers, _) = raw(self.addr, "GET", LANDING, back, &[], None).await;
        assert_eq!(status, 303, "the button");
        let to = headers["location"].to_str().unwrap();
        let state = to.split_once("state=").unwrap().1;
        let path = format!("/auth/callback?code=good&state={state}");
        let nonce = cookie_of(&headers);
        let with = [("cookie", nonce.as_str())];
        let (status, headers, _) = raw(self.addr, "GET", LANDING, &path, &with, None).await;
        assert_eq!(status, 303, "the way back");
        cookie_of(&headers)
    }

    async fn stop(self) {
        self.stop.send(()).unwrap();
        self.life.await.unwrap().unwrap();
    }
}

/// The one cookie `headers` set and do not clear, as a browser sends it back.
fn cookie_of(headers: &HeaderMap) -> String {
    headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|c| c.to_str().unwrap().split(';').next())
        .find(|c| !c.ends_with('='))
        .expect("a cookie")
        .to_owned()
}

/// What one side answers a signed-in person.
#[derive(Debug)]
struct Side {
    html: String,
    /// Every header but the date, the length and the tag of the bytes, which
    /// only has to be there.
    headers: BTreeMap<String, String>,
    /// The status of a factory's own site, asked for the host bridge.
    factory_site: u16,
}

async fn side(addr: SocketAddr, cookie: &str) -> Side {
    let with = [("cookie", cookie)];
    let (status, headers, body) = raw(addr, "GET", LANDING, "/", &with, None).await;
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert_eq!(status, 200, "{html}");
    assert!(headers.contains_key("etag"));
    let headers = headers
        .iter()
        .filter(|(k, _)| !["date", "content-length", "etag"].contains(&k.as_str()))
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_owned()))
        .collect();
    let (factory_site, _, _) = raw(addr, "GET", FACTORY_SITE, "/host/bridge.json", &[], None).await;
    Side {
        html,
        headers,
        factory_site,
    }
}

impl Side {
    /// Takes the first piece of the page from `start` to the `end` after it
    /// out, and gives it back.
    fn cut(&mut self, [start, end]: [&str; 2]) -> Option<String> {
        let from = self.html.find(start)?;
        let len = self.html[from..].find(end)? + end.len();
        Some(self.html.drain(from..from + len).collect())
    }
}

/// One way the two sides differ, and why.
struct Known {
    name: &'static str,
    why: &'static str,
    /// Takes the difference out of both, and says whether there was one.
    undo: fn(&mut Side, &mut Side) -> bool,
}

/// How the program's landing page may differ from the workshop's own. The
/// list only gets shorter: a difference that is not here fails the test, and
/// so does one here that is gone.
const KNOWN: &[Known] = &[
    Known {
        name: "the achievements",
        why: "the workshop draws no such panel and has no menu item for it, \
              and the pinned program still draws both",
        undo: |ours, theirs| {
            let item = ["<a class=\"tab\" href=\"#achievements\"", "</a>"];
            let panel = ["<section class=\"panel achievements\"", "</section>\n"];
            let none_here = ours.cut(item).is_none() && ours.cut(panel).is_none();
            let both_there = theirs.cut(item).is_some() && theirs.cut(panel).is_some();
            none_here && both_there
        },
    },
    Known {
        name: "Obeya's links",
        why: "they belong to the sign-in inside a frame, which stays the \
              workshop's, so the program gives its page none",
        undo: |ours, theirs| {
            let link = ["<a href=\"http://obeya.tehas/f/acme-web/\"", "</a>"];
            ours.cut(link).is_some() && theirs.cut(link).is_none()
        },
    },
    Known {
        name: "a chat link for a factory with no chat",
        why: "the program links the chat of every known factory, the workshop \
              only of those in [workshop], which hello names",
        undo: |ours, theirs| {
            let link = ["<a href=\"//chat.example.org/#acme-api\"", "</a>"];
            ours.cut(link).is_none() && theirs.cut(link).is_some()
        },
    },
    Known {
        name: "a menu entry for a factory with no chat",
        why: "the same list: the workshop's menu holds the factories of \
              [workshop], the program's every known one",
        undo: |ours, theirs| {
            let entry = [
                "    <a class=\"shell-nav-btn\" href=\"/factory/acme-api\"",
                "</a>\n",
            ];
            ours.cut(entry).is_none() && theirs.cut(entry).is_some()
        },
    },
    Known {
        name: "Releases in the menu",
        why: "no call says yet which factories have milestones",
        undo: |ours, theirs| {
            let entry = [
                "    <a class=\"shell-nav-btn\" href=\"/factory/acme-web/releases\"",
                "</a>\n",
            ];
            ours.cut(entry).is_some() && theirs.cut(entry).is_none()
        },
    },
    Known {
        name: "the age of the token use",
        why: "the gate's answer goes over as it is, with no word of when the \
              workshop read it, so the program calls it new",
        undo: |ours, theirs| {
            let age = [" Read ", " ago."];
            ours.cut(age).as_deref() == Some(" Read 20 s ago.")
                && theirs.cut(age).as_deref() == Some(" Read 0 s ago.")
        },
    },
    Known {
        name: "what is in flight this second",
        why: "the workshop draws it from the gate's live stream, which the \
              socket does not carry yet; the program has the count of the \
              last answer",
        undo: |ours, theirs| {
            let split = ["id=\"usage-flight\"", "</ul>"];
            let now = ["<p class=\"usage-sub\">now, ", "</p>"];
            let differ = ours.cut(split) != theirs.cut(split);
            (ours.cut(now) != theirs.cut(now)) && differ
        },
    },
    Known {
        name: "a factory's own site",
        why: "the model of hello has no such site, so the program knows no \
              host acme-web.example.org, where the workshop answers the \
              factory's host bridge",
        undo: |ours, theirs| {
            let was = (ours.factory_site, theirs.factory_site);
            theirs.factory_site = ours.factory_site;
            was == (200, 404)
        },
    },
];

#[tokio::test]
async fn the_landing_page_is_the_same_from_both_but_for_the_list() {
    let (w, cookie) = Workshop::read().await;
    let program = Program::start(&w).await;
    let mut ours = side(w.addr, &cookie).await;
    let mut theirs = side(program.addr, &program.sign_in().await).await;
    program.stop().await;
    for k in KNOWN {
        assert!(
            (k.undo)(&mut ours, &mut theirs),
            "{:?} is gone: take it off the list ({})",
            k.name,
            k.why
        );
    }
    assert_eq!(ours.headers, theirs.headers);
    assert_eq!(ours.factory_site, theirs.factory_site);
    let (a, b) = (ours.html.lines(), theirs.html.lines());
    for (at, (a, b)) in a.zip(b).enumerate() {
        assert_eq!(a, b, "line {} of the page", at + 1);
    }
    assert_eq!(ours.html, theirs.html);
}
