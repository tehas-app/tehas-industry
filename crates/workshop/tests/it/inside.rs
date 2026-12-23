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
use std::sync::{Arc, Mutex};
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
use workshop_sync::{Act, Known as Settings, Store};

use crate::route_snapshots::raw;
use crate::support::{FACTORY, LANDING, OBEYA, OBEYA_KEY, OFF, Quiet, REPO, item};

/// Half a minute after the fixture of the token use was made.
const NOW: i64 = 1_793_534_437;
pub(crate) const PERSON: &str = "person-1";
const FACTORY_SITE: &str = "acme-web.example.org";

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    serde_json::from_str(&std::fs::read_to_string(path.join(name)).unwrap()).unwrap()
}

/// The status, with the line's records of the published sample in it, as if
/// they were made now: one factory's 100 s ago, and no record of the other.
fn status() -> Value {
    let sample = include_str!("../../../../api/status.sample.json");
    let sample: Value = serde_json::from_str(sample).unwrap();
    let later = NOW - sample["at"].as_i64().unwrap();
    let mut lines = sample["lines"].clone();
    for at in ["/0/record/at", "/0/record/queue/read_at"] {
        let at = lines.pointer_mut(at).unwrap();
        *at = json!(at.as_i64().unwrap() + later);
    }
    let mut status = fixture("status.json");
    status["lines"] = lines;
    status
}

/// What the workshop has read when the two pages are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Everything, just now.
    Read,
    /// The gate was not asked for the token use yet.
    UsageUnread,
    /// The gate answered ten minutes ago and not since.
    GateDown,
    /// Millwright's memory was not read yet.
    ActivityUnread,
    /// Millwright's memory read once, and the last time it did not.
    ActivityFailed,
    /// Millwright's memory never read, and the last time it failed.
    ActivityNeverRead,
}

impl State {
    const ALL: &[State] = &[
        State::Read,
        State::UsageUnread,
        State::GateDown,
        State::ActivityUnread,
        State::ActivityFailed,
        State::ActivityNeverRead,
    ];
    /// Those with an answer of the token use that is new.
    const USAGE_NEW: &[State] = &[
        State::Read,
        State::ActivityUnread,
        State::ActivityFailed,
        State::ActivityNeverRead,
    ];
}

/// A workshop with its people's address and the program's socket.
pub(crate) struct Workshop {
    _dir: TestDir,
    pub(crate) app: Arc<App>,
    pub(crate) store: Arc<Store>,
    pub(crate) addr: SocketAddr,
    pub(crate) socket: PathBuf,
    /// What `hello` names as the people's address: free, for the program.
    listen: SocketAddr,
    /// The people a handle on the socket names: nobody, until a test says.
    pub(crate) people: Arc<Mutex<BTreeMap<String, Person>>>,
    /// Who the session cookie of [`Workshop::at`] is of.
    pub(crate) person: Option<Person>,
}

impl Workshop {
    /// One with nothing set or read, whose socket answers `uid`.
    async fn bare(uid: u32) -> Workshop {
        Workshop::bare_of(uid, &[FACTORY]).await
    }

    /// [`Workshop::bare`] with these factories.
    async fn bare_of(uid: u32, factories: &[&str]) -> Workshop {
        let dir = TestDir::new("inside");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(64);
        let tab = |f: &&str| -> (String, Arc<dyn Sink>) { ((*f).to_owned(), Arc::new(Quiet)) };
        let app = App::new(
            Arc::clone(&store),
            notify,
            factories.iter().map(tab).collect(),
        );
        app.draw_at(NOW);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(Arc::clone(&app).serve(listener));
        let socket = dir.path().join("ui.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let listen = SocketAddr::from(([127, 0, 0, 1], free_port()));
        let people: Arc<Mutex<BTreeMap<String, Person>>> = Arc::default();
        let named = Arc::clone(&people);
        tokio::spawn(serve_program(
            Arc::clone(&app),
            ProgramSocket { listener, uid },
            listen,
            Arc::new(move |handle| named.lock().unwrap().get(handle).cloned()),
        ));
        Workshop {
            _dir: dir,
            app,
            store,
            addr,
            socket,
            listen,
            people,
            person: None,
        }
    }

    /// One whose reads all came.
    pub(crate) async fn read() -> (Workshop, String) {
        Workshop::at(State::Read).await
    }

    /// One in `state`, else as the route snapshots build it, with the
    /// session cookie of [`PERSON`].
    async fn at(state: State) -> (Workshop, String) {
        let mut w = Workshop::bare(own_uid()).await;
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
        keep_milestones(app);
        app.set_status(serde_json::from_value(status()).unwrap());
        let used = || serde_json::from_value(fixture("usage.json")).unwrap();
        match state {
            State::UsageUnread => {}
            State::GateDown => {
                app.set_usage(used(), NOW - 600).unwrap();
                app.board().usage_failed();
            }
            _ => app.set_usage(used(), NOW - 20).unwrap(),
        }
        if !matches!(state, State::ActivityUnread | State::ActivityNeverRead) {
            app.board().set_activity(vec![Act {
                seq: 1,
                at: NOW - 90,
                factory: FACTORY.to_owned(),
                issue: 9,
                verb: "start".to_owned(),
                detail: "It was next.".to_owned(),
            }]);
        }
        if matches!(state, State::ActivityFailed | State::ActivityNeverRead) {
            app.board().activity_failed("it is locked".to_owned());
        }
        // Two in flight now, where the answer above has its own count.
        let live = json!({"at": "2026-11-01T12:00:35Z", "live_at": "2026-11-01T12:00:35Z",
            "in_flight": [{"factory": FACTORY, "person": "-", "pool": "main",
                "model": "m", "requests": 2}],
            "seconds": null});
        let live = serde_json::from_value(live).unwrap();
        // A gate that is down sends no seconds either.
        if state != State::GateDown {
            app.board().set_live(live, net::now());
        }
        let person = Person::new(PERSON.into(), "made-up".into());
        let id = auth.session_for(person.clone(), net::now()).unwrap();
        let cookie = format!("{}={id}", auth.names(&origin).0);
        w.person = Some(person);
        (w, cookie)
    }

    /// One call on the socket: the status and the body.
    pub(crate) async fn call(&self, method: &str, path: &str) -> (u16, Bytes) {
        let (status, _, body) = self.call_with_headers(method, path).await;
        (status, body)
    }

    pub(crate) async fn call_with_headers(
        &self,
        method: &str,
        path: &str,
    ) -> (u16, HeaderMap, Bytes) {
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
        let headers = got.headers().clone();
        let body = got.into_body().collect().await.unwrap().to_bytes();
        (status, headers, body)
    }

    /// The answer of a call, as the program reads it.
    async fn model<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        let (status, body) = self.call("GET", path).await;
        assert_eq!(status, 200, "{path}");
        serde_json::from_slice(&body).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}

/// Gives [`FACTORY`] a Milestones view, and no other factory.
fn keep_milestones(app: &App) {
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
    let want: status::View = serde_json::from_value(status()).unwrap();
    assert_eq!(w.model::<status::View>("/v1/status").await, want);

    let want: usage::Answer = serde_json::from_value(fixture("usage.json")).unwrap();
    assert_eq!(*w.model::<usage::Usage>("/v1/usage").await, want);
    // How long ago it was read stands beside it: 20 seconds here.
    let (_, headers, _) = w.call_with_headers("GET", "/v1/usage").await;
    assert_eq!(headers["age"], "20");

    let known: KnownModel = w.model("/v1/known").await;
    assert_eq!(known.factories, [OFF, FACTORY].map(str::to_owned).into());
    assert_eq!(known.repos[FACTORY], REPO);
    assert_eq!(known.endpoints[0].models, ["small"]);

    let acts: Vec<activity::Act> = w.model("/v1/activity").await;
    let act = |a: &activity::Act| (a.factory.clone(), a.issue, a.verb.clone());
    let got: Vec<_> = acts.iter().map(act).collect();
    assert_eq!(got, [(FACTORY.to_owned(), 9, "start".to_owned())]);

    let hello: Hello = w.model("/v1/hello").await;
    assert_eq!(hello.listen, w.listen.to_string());
    assert_eq!(hello.factories, [FACTORY]);
    assert_eq!(hello.milestones, [FACTORY]);
    let host = (
        hello.adapter.label.as_str(),
        hello.adapter.web_host.as_str(),
    );
    let shipped = (port_site::entry::label(), port_site::entry::web_host());
    assert_eq!(host, shipped);
    let factory = || FACTORY.to_owned();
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
            (
                "acme-web-host.example.org",
                OriginSite::Host { factory: factory() },
            ),
            (FACTORY_SITE, OriginSite::Factory { factory: factory() }),
        ]
    );
    for o in &hello.origins {
        assert_eq!(o.origin, format!("https://{}", o.host));
    }
}

/// The program links a Milestones view for the factories named here, so one
/// without the view is among the factories alone.
#[tokio::test]
async fn hello_names_a_milestones_view_only_where_there_is_one() {
    let w = Workshop::bare_of(own_uid(), &[FACTORY, "acme-api"]).await;
    let origin = format!("https://{LANDING}");
    w.app
        .sign_in_with(Arc::new(Auth::new(Sites { origin }).with_host_sites(true)));
    keep_milestones(&w.app);
    let hello: Hello = w.model("/v1/hello").await;
    assert_eq!(hello.factories, ["acme-api", FACTORY]);
    assert_eq!(hello.milestones, [FACTORY]);
}

/// The line's table is drawn at the page's moment, not at the status's or
/// the machine's: each age in it is counted from there, and what is stale.
#[tokio::test]
async fn the_line_s_rows_are_worked_out_at_the_page_s_moment() {
    let (w, _) = Workshop::read().await;
    let cell = |line: &LineRows, label: &str, at: usize| {
        let row = line.rows.iter().find(|(l, _)| l == label);
        row.unwrap_or_else(|| panic!("{label}: {line:?}")).1[at].clone()
    };
    let line: LineRows = w.model("/v1/line").await;
    assert_eq!(line.columns, [FACTORY, OFF]);
    assert_eq!(line.head, "0 stale, 1 missing");
    assert_eq!(cell(&line, "Recorded", 0), ("100 s ago".to_owned(), false));
    let queue = cell(&line, "Queue read", 0);
    assert_eq!(queue, ("2 min ago".to_owned(), false));
    assert_eq!(cell(&line, "Slots allowed", 0).0, "2 of 2");
    let missing = "no record: no line record read yet".to_owned();
    assert_eq!(cell(&line, "Recorded", 1), (missing, true));

    // Older than the half hour its record is good for.
    let mut old = status();
    old["lines"][0]["record"]["at"] = json!(NOW - 1801);
    w.app.set_status(serde_json::from_value(old).unwrap());
    let line: LineRows = w.model("/v1/line").await;
    assert_eq!(line.head, "1 stale, 1 missing");
    let stale = ("30 min ago, stale".to_owned(), true);
    assert_eq!(cell(&line, "Recorded", 0), stale);
}

/// The gate's error text can hold any line of the records, so it stays
/// here. The count beside it, which the pages draw, and the rows go over.
#[tokio::test]
async fn the_token_use_goes_over_without_the_text_of_a_record() {
    let (w, _) = Workshop::read().await;
    let mut used = fixture("usage.json");
    used["unreadable"] = json!(3);
    used["first_error"] = json!("line 7: what somebody wrote");
    let kept = serde_json::from_value(used.clone()).unwrap();
    w.app.set_usage(kept, NOW).unwrap();
    let (status, body) = w.call("GET", "/v1/usage").await;
    assert_eq!(status, 200);
    let got: usage::Answer = serde_json::from_slice(&body).unwrap();
    used["first_error"] = Value::Null;
    let want: usage::Answer = serde_json::from_value(used).unwrap();
    assert_eq!(got, want);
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
pub(crate) struct Program {
    pub(crate) addr: SocketAddr,
    stop: oneshot::Sender<()>,
    life: tokio::task::JoinHandle<Result<(), interface_program::Error>>,
}

impl Program {
    pub(crate) async fn start(w: &Workshop) -> Program {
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
    pub(crate) async fn sign_in(&self) -> String {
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

    pub(crate) async fn stop(self) {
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
    /// The issue that mends it.
    mends: &'static str,
    /// The states it shows in. In any other it is no known difference.
    states: &'static [State],
    /// Takes the difference out of both, and says whether there was one.
    undo: fn(&mut Side, &mut Side) -> bool,
}

/// The line of the activity panel that says a read failed, with why.
const MEMORY_FAILED: [&str; 2] = [
    "<p class=\"usage-note\">Millwright's memory did not read: ",
    "</p>\n",
];

/// How the program's landing page may differ from the workshop's own, by
/// what the workshop has read. Each names the issue that mends it. A
/// difference that is not here fails the test, and so does one here that is
/// gone.
const KNOWN: &[Known] = &[
    Known {
        name: "Obeya's links",
        why: "they go with the sign-in inside a frame, which the program does \
              not serve yet, so it gives its page none",
        mends: "tehas-app/tehas-interface#112",
        states: State::ALL,
        undo: |ours, theirs| {
            let link = ["<a href=\"http://obeya.tehas/f/acme-web/\"", "</a>"];
            ours.cut(link).is_some() && theirs.cut(link).is_none()
        },
    },
    Known {
        name: "the token use was not read yet",
        why: "the call refuses it as it refuses all that is not read, so the \
              program says that the gate gave no answer and to upgrade it",
        mends: "tehas-app/tehas-interface#151",
        states: &[State::UsageUnread],
        undo: |ours, theirs| {
            let said = ["<p class=\"lede pad\">Token use ", "</p>"];
            let (ours, theirs) = (ours.cut(said), theirs.cut(said));
            ours.is_some_and(|s| s.contains("has not been read yet"))
                && theirs.is_some_and(|s| s.contains("The gate gave no usable"))
        },
    },
    Known {
        name: "the gate is down",
        why: "the call gives the last answer with its age, and no word that \
              the gate gave none since, so the program's note says how old \
              the numbers are and not that the token use is not available",
        mends: "tehas-app/tehas-interface#151",
        states: &[State::GateDown],
        undo: |ours, theirs| {
            let note = ["<p class=\"usage-note\">", "</p>\n"];
            let (ours, theirs) = (ours.cut(note), theirs.cut(note));
            ours.is_some_and(|s| {
                s.contains("Token use is not available. ") && s.contains("read 10 min ago")
            }) && theirs.is_some_and(|s| s.contains(">The last numbers, read 10 min ago.<"))
        },
    },
    Known {
        name: "millwright's memory was not read yet",
        why: "the call refuses it as not read (503), which the program draws \
              as a read that failed, since industry is not answering",
        mends: "tehas-app/tehas-interface#151",
        states: &[State::ActivityUnread],
        undo: |ours, theirs| {
            ours.cut(MEMORY_FAILED).is_none()
                && theirs
                    .cut(MEMORY_FAILED)
                    .is_some_and(|s| s.contains("industry is not answering"))
        },
    },
    Known {
        name: "millwright's memory failed after a good read",
        why: "the call gives the last good read alone, so the program does \
              not say that the last one failed, nor why",
        mends: "tehas-app/tehas-interface#151",
        states: &[State::ActivityFailed],
        undo: |ours, theirs| {
            ours.cut(MEMORY_FAILED)
                .is_some_and(|s| s.contains("it is locked"))
                && theirs.cut(MEMORY_FAILED).is_none()
        },
    },
    Known {
        name: "why millwright's memory never read",
        why: "the call says that it was not read, and not why, so both pages \
              say that it failed and the program's blames industry",
        mends: "tehas-app/tehas-interface#151",
        states: &[State::ActivityNeverRead],
        undo: |ours, theirs| {
            let (ours, theirs) = (ours.cut(MEMORY_FAILED), theirs.cut(MEMORY_FAILED));
            ours.is_some_and(|s| s.contains("it is locked"))
                && theirs.is_some_and(|s| s.contains("industry is not answering"))
        },
    },
    Known {
        name: "what is in flight this second",
        why: "the workshop draws it from the gate's live line; the program \
              draws its page from the last answer alone, and has the line \
              with the second event of the page's stream",
        mends: "tehas-app/tehas-interface#151",
        states: State::USAGE_NEW,
        undo: |ours, theirs| {
            let split = ["id=\"usage-flight\"", "</ul>"];
            let now = ["<p class=\"usage-sub\">now, ", "</p>"];
            let differ = ours.cut(split) != theirs.cut(split);
            (ours.cut(now) != theirs.cut(now)) && differ
        },
    },
    Known {
        name: "a factory's own site",
        why: "the program hands the host bridge's request on to the \
              workshop, whose socket has no call for it yet",
        mends: "tehas-app/tehas-interface#115",
        states: State::ALL,
        undo: |ours, theirs| {
            let was = (ours.factory_site, theirs.factory_site);
            theirs.factory_site = ours.factory_site;
            was == (200, 404)
        },
    },
];

#[tokio::test]
async fn the_landing_page_is_the_same_from_both_but_for_the_list() {
    for state in State::ALL {
        the_same_but_for_the_list(*state).await;
    }
}

async fn the_same_but_for_the_list(state: State) {
    let (w, cookie) = Workshop::at(state).await;
    let program = Program::start(&w).await;
    let mut ours = side(w.addr, &cookie).await;
    let mut theirs = side(program.addr, &program.sign_in().await).await;
    program.stop().await;
    for k in KNOWN.iter().filter(|k| k.states.contains(&state)) {
        assert!(
            (k.undo)(&mut ours, &mut theirs),
            "{state:?}: {:?} is gone: take it off the list ({}; {})",
            k.name,
            k.why,
            k.mends
        );
    }
    assert_eq!(ours.headers, theirs.headers);
    assert_eq!(ours.factory_site, theirs.factory_site);
    let (a, b) = (ours.html.lines(), theirs.html.lines());
    for (at, (a, b)) in a.zip(b).enumerate() {
        assert_eq!(a, b, "{state:?}: line {} of the page", at + 1);
    }
    assert_eq!(ours.html, theirs.html, "{state:?}");
}
