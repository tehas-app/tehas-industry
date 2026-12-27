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
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::header::HeaderMap;
use hyper::{Request, StatusCode};
use hyper_util::rt::TokioIo;
use interface_auth::{Exchange, Framed, Secret, Told};
use interface_inside::{Call, Inside, READ_FAILED};
use interface_model::hello::{Hello, OriginSite, Proxied};
use interface_model::{Known as KnownModel, LineRows, activity, reading, status, usage};
use interface_program::sessions::{Mount, default_bar};
use serde_json::{Value, json};
use testing::{Port, TestDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio::sync::{broadcast, oneshot};
use workshop::web::{App, ViewListAnnexes};
use workshop::{AnnexSocket, ProgramSocket, serve_annexes_for, serve_program};
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::Sink;
use workshop_sync::obeya::ObeyaAccess;
use workshop_sync::{
    Act, Failure, FailureKind, Known as Settings, ReadError, Store, keep_activity, keep_usage,
};

use crate::inside_reads::{Rig, rig_of};
use crate::ports_fake;
use crate::route_snapshots::raw;
use crate::support::{Double, FACTORY, LANDING, OBEYA, OBEYA_KEY, OFF, REPO, item};

/// Half a minute after the fixture of the token use was made.
pub(crate) const NOW: i64 = 1_793_534_437;
pub(crate) const PERSON: &str = "person-1";
/// The number of their account, which both sides know.
pub(crate) const ACCOUNT: &str = "7";
/// The handle of [`PERSON`] in [`Workshop::open`].
const HANDLE: &str = "handle-of-person-1";
pub(crate) const FACTORY_SITE: &str = "acme-web.example.org";

pub(crate) fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    serde_json::from_str(&std::fs::read_to_string(path.join(name)).unwrap()).unwrap()
}

/// `usage` with no name in a row that is no factory's.
fn of_factories(mut usage: Value) -> Value {
    for rows in usage.as_object_mut().unwrap().values_mut() {
        for row in rows.as_array_mut().into_iter().flatten() {
            if row["factory"] == "millwright" {
                row["factory"] = json!("");
            }
        }
    }
    usage
}

/// The status, with the line's records of the published sample in it, as if
/// they were made now: one factory's 100 s ago, and no record of the other.
pub(crate) fn status() -> Value {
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
pub(crate) enum State {
    /// Everything, just now.
    Read,
    /// The gate was not asked for the token use yet.
    UsageUnread,
    /// The gate was asked for the token use and never gave it.
    UsageNeverRead,
    /// The gate answered ten minutes ago and not since.
    GateDown,
    /// Everything, and the gate sends the tokens of each second.
    Seconds,
    /// Millwright's memory was not read yet.
    ActivityUnread,
    /// Millwright's memory read once, and the last time it did not.
    ActivityFailed,
    /// Millwright's memory never read, and the last time it failed.
    ActivityNeverRead,
    /// All but the milestones.
    MilestonesUnread,
}

impl State {
    const ALL: &[State] = &[
        State::Read,
        State::UsageUnread,
        State::UsageNeverRead,
        State::GateDown,
        State::Seconds,
        State::ActivityUnread,
        State::ActivityFailed,
        State::ActivityNeverRead,
    ];
}

/// A read that failed ten seconds before the pages are drawn.
fn failed(kind: FailureKind) -> Failure {
    Failure { kind, at: NOW - 10 }
}

/// A workshop with its people's address and the program's socket.
pub(crate) struct Workshop {
    _dir: TestDir,
    pub(crate) app: Arc<App>,
    pub(crate) store: Arc<Store>,
    pub(crate) addr: SocketAddr,
    pub(crate) socket: PathBuf,
    /// The port for the annexes and the senders, where anybody may ask.
    pub(crate) annexes: SocketAddr,
    /// What `hello` names as the people's address: free, for the program.
    listen: SocketAddr,
    _port: Port,
    /// What the agents of the factories heard.
    pub(crate) agent: Arc<Double>,
    /// The people a handle on the socket names, beside those the workshop
    /// has signed in: nobody, until a test says.
    pub(crate) people: Arc<Mutex<BTreeMap<String, Person>>>,
    /// The web's sessions, of [`Workshop::at`].
    pub(crate) auth: Option<Arc<Auth>>,
    /// Whether the milestones were not read yet.
    pub(crate) milestones_unread: bool,
    /// Who the session cookie of [`Workshop::at`] is of.
    pub(crate) person: Option<Person>,
}

impl Workshop {
    /// One with nothing set or read, whose socket answers `uid`.
    pub(crate) async fn bare(uid: u32) -> Workshop {
        Workshop::bare_of(uid, &[FACTORY]).await
    }

    /// [`Workshop::read`] with no socket handed to it: its people's address is
    /// all there is of it.
    pub(crate) async fn unhanded() -> (Workshop, String) {
        let w = Workshop::made(None, &[FACTORY]).await;
        w.in_state(State::Read).await
    }

    /// [`Workshop::bare`] with these factories.
    pub(crate) async fn bare_of(uid: u32, factories: &[&str]) -> Workshop {
        Workshop::made(Some(uid), factories).await
    }

    async fn made(uid: Option<u32>, factories: &[&str]) -> Workshop {
        let dir = TestDir::new("inside");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(64);
        let agent = Arc::new(Double::default());
        let tab =
            |f: &&str| -> (String, Arc<dyn Sink>) { ((*f).to_owned(), Arc::clone(&agent) as _) };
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
        let held = Port::hold();
        let listen = held.at();
        let people: Arc<Mutex<BTreeMap<String, Person>>> = Arc::default();
        let named = Arc::clone(&people);
        let signed_in = workshop::handles_of(app.people());
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let annexes = port.local_addr().unwrap();
        if let Some(uid) = uid {
            let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
            let socket = AnnexSocket { listener: port };
            tokio::spawn(serve_annexes_for(Arc::clone(&app), socket, 1024, |_| true));
            tokio::spawn(serve_program(
                Arc::clone(&app),
                ProgramSocket { listener, uid },
                listen,
                Arc::new(move |handle| {
                    let named = named.lock().unwrap().get(handle).cloned();
                    named.or_else(|| signed_in(handle))
                }),
            ));
        }
        Workshop {
            _dir: dir,
            app,
            store,
            addr,
            socket,
            annexes,
            listen,
            _port: held,
            agent,
            people,
            auth: None,
            milestones_unread: false,
            person: None,
        }
    }

    /// One whose reads all came.
    pub(crate) async fn read() -> (Workshop, String) {
        Workshop::at(State::Read).await
    }

    /// One in `state`, else as the route snapshots build it, with Obeya in its
    /// registry and with the session cookie of [`PERSON`].
    pub(crate) async fn at(state: State) -> (Workshop, String) {
        let w = Workshop::bare(own_uid()).await;
        let dir = TestDir::new("inside-registry");
        let settings = crate::annex_door::settings_with(&dir, &[], None);
        let annexes = ViewListAnnexes::of(&settings, &dir.join("repo"));
        w.app.view_list_annexes(annexes);
        w.in_state(state).await
    }

    /// [`Workshop::read`] with a second factory of its own, `other`, which has a
    /// chat, a repository and a place in all that the board holds, and no ticket
    /// setup.
    pub(crate) async fn of_two(other: &str) -> (Workshop, String) {
        let w = Workshop::bare_of(own_uid(), &[FACTORY, other]).await;
        let dir = TestDir::new("inside-registry");
        let settings = crate::annex_door::settings_with(&dir, &[], None);
        let annexes = ViewListAnnexes::of(&settings, &dir.join("repo"));
        w.app.view_list_annexes(annexes);
        let (w, cookie) = w.in_state(State::Read).await;
        let app = &w.app;
        let known = app.board().known.lock().unwrap().clone();
        let repos = [(FACTORY, REPO), (other, "acme/another-repo")];
        app.set_known(Settings {
            factories: repos.map(|(f, _)| f.to_owned()).into(),
            repos: repos.map(|(f, r)| (f.to_owned(), r.to_owned())).into(),
            ..known
        });
        // In place of the factory without a chat.
        let named = |v: Value| v.to_string().replace(OFF, other);
        app.set_status(serde_json::from_str(&named(status())).unwrap());
        let used = serde_json::from_str(&named(fixture("usage.json"))).unwrap();
        app.set_usage(used, NOW - 20).unwrap();
        let live = serde_json::from_str(&named(live_line(true))).unwrap();
        app.board().set_live(live, net::now());
        let act = |seq: i64, factory: &str| Act {
            seq,
            at: NOW - 90,
            factory: factory.to_owned(),
            issue: 9,
            verb: "start".to_owned(),
            detail: format!("It was next in {factory}."),
        };
        let acts = vec![act(1, FACTORY), act(2, other)];
        app.board().set_activity(acts, NOW - 40);
        let mut view = queue::View::default();
        view.loose.insert(9, item(9, queue::State::CanStart));
        app.synced(other, view, vec![9]).await.unwrap();
        app.note(other, &format!("one of {other}"));
        (w, cookie)
    }

    /// [`Workshop::read`] of `factories` with the annexes of `annexes`, whose own
    /// lists are asked for at `door`.
    pub(crate) async fn read_with_lists(
        factories: &[&str],
        annexes: ViewListAnnexes,
        door: SocketAddr,
    ) -> (Workshop, String) {
        let w = Workshop::bare_of(own_uid(), factories).await;
        let access = ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into());
        w.app
            .obeya_with(access.with_factories([FACTORY.to_owned()]).with_door(door));
        w.app.view_list_annexes(annexes);
        w.in_state(State::Read).await
    }

    async fn in_state(mut self, state: State) -> (Workshop, String) {
        let w = &mut self;
        let app = &w.app;
        let mut view = queue::View::default();
        view.loose.insert(9, item(9, queue::State::CanStart));
        app.synced(FACTORY, view, vec![9]).await.unwrap();
        let origin = format!("https://{LANDING}");
        let auth = Arc::new(
            Auth::new(Sites {
                origin: origin.clone(),
            })
            .with_factories(app.board().tabs.keys().cloned())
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
            State::UsageNeverRead => app.board().usage_failed(failed(FailureKind::NoAnswer)),
            State::GateDown => {
                app.set_usage(used(), NOW - 600).unwrap();
                app.board().usage_failed(failed(FailureKind::NoAnswer));
            }
            _ => app.set_usage(used(), NOW - 20).unwrap(),
        }
        if !matches!(state, State::ActivityUnread | State::ActivityNeverRead) {
            app.board().set_activity(
                vec![Act {
                    seq: 1,
                    at: NOW - 90,
                    factory: FACTORY.to_owned(),
                    issue: 9,
                    verb: "start".to_owned(),
                    detail: "It was next.".to_owned(),
                }],
                NOW - 40,
            );
        }
        if matches!(state, State::ActivityFailed | State::ActivityNeverRead) {
            app.board().activity_failed(failed(FailureKind::Locked));
        }
        // Two in flight now, where the answer above has its own count.
        let live = serde_json::from_value(live_line(state == State::Seconds)).unwrap();
        // A gate that is down sends no line either.
        if !matches!(state, State::GateDown | State::UsageNeverRead) {
            app.board().set_live(live, net::now());
        }
        let person = Person::signed_in(PERSON.into(), ACCOUNT.into(), "made-up".into(), i64::MAX);
        let id = auth.session_for(person.clone(), net::now()).unwrap();
        let cookie = format!("{}={id}", workshop_auth::cookie_names(&origin).0);
        w.person = Some(person);
        w.milestones_unread = state == State::MilestonesUnread;
        w.auth = Some(auth);
        (self, cookie)
    }

    /// The same, whose factories have public repositories, and take work from
    /// [`PERSON`].
    pub(crate) async fn open(state: State) -> (Workshop, String) {
        let (w, cookie) = Workshop::at(state).await;
        let repos = [
            (FACTORY, REPO),
            (OFF, "acme/acme-api"),
            ("acme-docs", "acme/acme-docs"),
        ];
        let known = Settings {
            factories: repos.map(|(f, _)| f.to_owned()).into(),
            repos: repos.map(|(f, r)| (f.to_owned(), r.to_owned())).into(),
            ..w.app.board().known.lock().unwrap().clone()
        };
        w.app.set_known(known);
        ports_fake::all_public(&w.app, &repos, &[w.person.as_ref().unwrap()]).await;
        w.people
            .lock()
            .unwrap()
            .insert(HANDLE.to_owned(), w.person.clone().unwrap());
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
        self.call_as("", method, path).await
    }

    /// The same for the person of `handle`, or for nobody where it is empty.
    pub(crate) async fn call_as(
        &self,
        handle: &str,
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
            .header("host", "ui.sock");
        let req = match handle {
            "" => req,
            handle => req.header("x-industry-person", handle),
        };
        let req = req.body(Full::new(Bytes::new())).unwrap();
        let got = tx.send_request(req).await.unwrap();
        let status = got.status().as_u16();
        let headers = got.headers().clone();
        let body = got.into_body().collect().await.unwrap().to_bytes();
        (status, headers, body)
    }

    /// A `POST` on the socket with `body`: the status and the body.
    pub(crate) async fn post(&self, path: &str, body: String) -> (u16, Bytes) {
        let stream = UnixStream::connect(&self.socket).await.unwrap();
        let io = TokioIo::new(stream);
        let (mut tx, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(conn);
        let req = Request::post(path)
            .header("host", "ui.sock")
            .body(Full::new(Bytes::from(body)))
            .unwrap();
        let got = tx.send_request(req).await.unwrap();
        let status = got.status().as_u16();
        (status, got.into_body().collect().await.unwrap().to_bytes())
    }

    /// The answer of a call, as the program reads it, for [`HANDLE`] where it
    /// is somebody's.
    async fn model<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        let here = self.people.lock().unwrap().contains_key(HANDLE);
        let handle = if here { HANDLE } else { "" };
        let (status, _, body) = self.call_as(handle, "GET", path).await;
        assert_eq!(status, 200, "{path}");
        serde_json::from_slice(&body).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}

/// A line of the gate's `live --json`: two in flight, and with `seconds` the
/// tokens of each of the last ones, for this factory and for another.
pub(crate) fn live_line(seconds: bool) -> Value {
    let row = |factory: &str, each: usize| {
        let tokens: Vec<usize> = (0..wire::LIVE_SECONDS).map(|at| at % 7 * each).collect();
        json!({"factory": factory, "person": "-", "pool": "main", "model": "m",
            "tokens": tokens})
    };
    let end = "2026-11-01T12:00:35Z";
    json!({"at": end, "live_at": end,
        "in_flight": [{"factory": FACTORY, "person": "-", "pool": "main",
            "model": "m", "requests": 2}],
        "seconds": seconds.then(|| json!({"end": end, "rows": [row(FACTORY, 30), row(OFF, 5)]}))})
}

/// Gives [`FACTORY`] a Milestones view, and no other factory.
pub(crate) fn keep_milestones(app: &App) {
    app.keep_milestones(
        vec![workshop_sync::milestones::Setup {
            factory: FACTORY.to_owned(),
            repo: REPO.to_owned(),
            release: None,
            mode: settings::Milestones::Industry,
            control: None,
            allowed: Default::default(),
        }],
        BTreeMap::new(),
    );
}

pub(crate) fn own_uid() -> u32 {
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
    let (w, _) = Workshop::open(State::Read).await;
    let mut want: status::View = serde_json::from_value(status()).unwrap();
    // The whole pool's running cycles, which the pages draw beside its limit.
    for pool in &mut want.pools {
        pool.running = Some(pool.factories.iter().map(|f| u64::from(f.running)).sum());
    }
    assert_eq!(w.model::<status::View>("/v1/status").await, want);

    let want: usage::Answer = serde_json::from_value(of_factories(fixture("usage.json"))).unwrap();
    assert_eq!(*w.model::<usage::Usage>("/v1/usage").await, want);

    let known: KnownModel = w.model("/v1/known").await;
    let all = [OFF, "acme-docs", FACTORY].map(str::to_owned);
    assert_eq!(known.factories, all.into());
    assert_eq!(known.repos[FACTORY], REPO);
    assert_eq!(known.endpoints[0].models, ["small"]);

    let acts: Vec<activity::Act> = w.model("/v1/activity").await;
    let act = |a: &activity::Act| (a.factory.clone(), a.issue, a.verb.clone());
    let got: Vec<_> = acts.iter().map(act).collect();
    assert_eq!(got, [(FACTORY.to_owned(), 9, "start".to_owned())]);

    let hello: Hello = w.model("/v1/hello").await;
    assert_eq!(hello.proxy, Proxied::Unnamed);
    // A word that somebody wrote by hand is told apart from none, so that the
    // program's log can name the cure, and it goes no further.
    let (odd, _) = Workshop::open(State::Read).await;
    odd.app
        .behind([192, 0, 2, 1].into(), redact::Secret::new("n0t-hex"));
    let hello: Hello = odd.model("/v1/hello").await;
    assert_eq!(hello.proxy, Proxied::Odd);
    let said: serde_json::Value = odd.model("/v1/hello").await;
    assert!(!said.to_string().contains("n0t-hex"), "{said}");
    w.app
        .behind([192, 0, 2, 1].into(), redact::Secret::new("5ec2e7"));
    let hello: Hello = w.model("/v1/hello").await;
    let proxy = hello.proxy.proxy().expect("the proxy");
    assert_eq!(proxy.address.to_string(), "192.0.2.1");
    assert_eq!(proxy.word.expose(), "5ec2e7");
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
    let (w, _) = Workshop::open(State::Read).await;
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
    let (w, _) = Workshop::open(State::Read).await;
    let mut used = fixture("usage.json");
    used["unreadable"] = json!(3);
    used["first_error"] = json!("line 7: what somebody wrote");
    let kept = serde_json::from_value(used.clone()).unwrap();
    w.app.set_usage(kept, NOW).unwrap();
    let (status, _, body) = w.call_as(HANDLE, "GET", "/v1/usage").await;
    assert_eq!(status, 200);
    let got: usage::Answer = serde_json::from_slice(&body).unwrap();
    used["first_error"] = Value::Null;
    let want: usage::Answer = serde_json::from_value(of_factories(used)).unwrap();
    assert_eq!(got, want);
}

/// What the program's own client reads of a read the workshop repeats: the
/// seconds since the last good one, or that there is none, and beside either
/// that the last try failed, of which kind and when.
#[tokio::test]
async fn how_old_a_read_is_and_what_failed_since_go_over() {
    let none = (None, None, None);
    let failed = |kind| {
        let at = Some(NOW - 10);
        Some(reading::Failure { kind, at })
    };
    use reading::FailureKind::{Locked, NoAnswer};
    for (state, used, acted) in [
        (
            State::Read,
            (Some(()), Some(20), None),
            (Some(()), Some(40), None),
        ),
        (State::UsageUnread, none, (Some(()), Some(40), None)),
        (
            State::UsageNeverRead,
            (None, None, failed(NoAnswer)),
            (Some(()), Some(40), None),
        ),
        (
            State::GateDown,
            (Some(()), Some(600), failed(NoAnswer)),
            (Some(()), Some(40), None),
        ),
        (State::ActivityUnread, (Some(()), Some(20), None), none),
        (
            State::ActivityFailed,
            (Some(()), Some(20), None),
            (Some(()), Some(40), failed(Locked)),
        ),
        (
            State::ActivityNeverRead,
            (Some(()), Some(20), None),
            (None, None, failed(Locked)),
        ),
    ] {
        let (w, _) = Workshop::at(state).await;
        let inside = Inside::new(&w.socket);
        let got = inside.usage(&Call::none()).await.unwrap();
        let got = (got.0.last.map(|_| ()), got.0.age, got.0.failed);
        assert_eq!(got, used, "{state:?}: the token use");
        let got = inside.activity(&Call::none()).await.unwrap();
        let got = (got.0.last.map(|_| ()), got.0.age, got.0.failed);
        assert_eq!(got, acted, "{state:?}: the activity");
        // A read there is none of is refused by one type, tried or not.
        for (path, (last, _, failed)) in [("/v1/usage", used), ("/v1/activity", acted)] {
            let (status, headers, body) = w.call_with_headers("GET", path).await;
            assert_eq!(
                headers.contains_key(READ_FAILED),
                failed.is_some(),
                "{path}"
            );
            if last.is_some() {
                assert_eq!(status, 200, "{state:?} {path}");
                continue;
            }
            assert_eq!(status, 503, "{state:?} {path}");
            let problem: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(problem["type"], "urn:tehas:industry:not-read-yet", "{path}");
        }
    }
}

/// Before the first read each call that has one says so by one kind, and
/// nothing of an age or of a failure.
#[tokio::test]
async fn a_read_that_was_not_made_yet_has_one_kind() {
    let w = Workshop::bare(own_uid()).await;
    for (path, title) in [
        ("/v1/hello", "The sign-in has not been read yet."),
        ("/v1/status", "The status has not been read yet."),
        ("/v1/usage", "There is no good read of the token use yet."),
        (
            "/v1/activity",
            "There is no good read of millwright's activity yet.",
        ),
        ("/v1/line", "The status has not been read yet."),
    ] {
        let (status, headers, body) = w.call_with_headers("GET", path).await;
        let said: Value = serde_json::from_slice(&body).unwrap();
        let want = json!({
            "type": "urn:tehas:industry:not-read-yet", "title": title, "status": 503,
        });
        assert_eq!((status, said), (503, want), "{path}");
        assert!(!headers.contains_key("age"), "{path}");
        assert!(!headers.contains_key(READ_FAILED), "{path}");
    }
}

/// Of two failures in a row the last is the one that is said, with its time.
#[tokio::test]
async fn the_last_failure_is_the_one_that_is_said() {
    let (w, _) = Workshop::read().await;
    let board = w.app.board();
    let at = NOW - 3;
    for f in [
        failed(FailureKind::Other),
        Failure {
            kind: FailureKind::Unreadable,
            at,
        },
    ] {
        board.usage_failed(f);
        board.activity_failed(f);
    }
    let kind = reading::FailureKind::Unreadable;
    let last = Some(reading::Failure { kind, at: Some(at) });
    let inside = Inside::new(&w.socket);
    let used = inside.usage(&Call::none()).await.unwrap();
    assert_eq!(used.0.failed, last, "the token use");
    let acted = inside.activity(&Call::none()).await.unwrap();
    assert_eq!(acted.0.failed, last, "the activity");
}

/// A clock that went back since a read makes it no younger than now.
#[tokio::test]
async fn a_clock_that_goes_back_gives_no_age_below_zero() {
    let (w, _) = Workshop::read().await;
    let used = serde_json::from_value(fixture("usage.json")).unwrap();
    w.app.set_usage(used, NOW + 60).unwrap();
    w.app.board().set_activity(Vec::new(), NOW + 60);
    for path in ["/v1/usage", "/v1/activity"] {
        let (_, headers, _) = w.call_with_headers("GET", path).await;
        assert_eq!(headers["age"], "0", "{path}");
    }
}

/// A good read ends what was said of the failed one before it.
#[tokio::test]
async fn a_good_read_ends_the_word_of_a_failed_one() {
    let (w, _) = Workshop::at(State::ActivityFailed).await;
    let board = w.app.board();
    board.usage_failed(failed(FailureKind::NoAnswer));
    board.set_activity(Vec::new(), NOW - 5);
    let used = serde_json::from_value(fixture("usage.json")).unwrap();
    w.app.set_usage(used, NOW - 5).unwrap();
    for path in ["/v1/usage", "/v1/activity"] {
        let (status, headers, _) = w.call_with_headers("GET", path).await;
        assert_eq!(
            (status, &headers["age"]),
            (200, &"5".parse().unwrap()),
            "{path}"
        );
        assert!(!headers.contains_key(READ_FAILED), "{path}");
    }
}

/// The gate's last line of seconds goes over with the token use, whole, and
/// one too old to draw does not.
#[tokio::test]
async fn the_token_use_carries_the_last_line_of_seconds() {
    let (w, _) = Workshop::open(State::Seconds).await;
    let line = |v: &Value| v.get("live_line").cloned();
    let sent: Value = w.model("/v1/usage").await;
    assert_eq!(line(&sent), Some(live_line(true)));
    let old = serde_json::from_value(live_line(true)).unwrap();
    // Half a minute is as old as a page draws one.
    w.app.board().set_live(old, net::now() - 35);
    let sent: Value = w.model("/v1/usage").await;
    assert_eq!(line(&sent), None);
}

/// No text of an error reaches a page of either side, nor the socket: each
/// says of which kind the failure is. The reads are the workshop's own, and
/// each error's text has a word that nothing else here has.
#[tokio::test]
async fn no_text_of_an_error_reaches_either_page() {
    const WORD: &str = "zebra-crossing";
    let dir = TestDir::new(WORD);
    let text = dir.path().join("memory.db");
    std::fs::write(
        &text,
        format!("{WORD}, and no database at all. ").repeat(90),
    )
    .unwrap();
    let link = dir.path().join("link.db");
    std::os::unix::fs::symlink(&text, &link).unwrap();
    let gate = |script: String| {
        workshop_sync::Gate::new("/bin/sh", vec!["-c".into(), script, WORD.into()])
    };
    let mut used = fixture("usage.json");
    used["at"] = json!(WORD);
    let known = BTreeSet::from([FACTORY.to_owned()]);
    for (memory, gate, kinds, why) in [
        (
            &text,
            gate(format!("echo '{WORD}'")),
            [FailureKind::Unreadable; 2],
            "what is in it does not read",
        ),
        (
            &link,
            gate(format!("echo '{WORD}' >&2; exit 1")),
            [FailureKind::NoAnswer, FailureKind::Other],
            "the workshop&#39;s log says why",
        ),
        // An answer whose time is none: the error quotes it.
        (
            &text,
            gate(format!("cat <<'END'\n{used}\nEND")),
            [FailureKind::Unreadable; 2],
            "what is in it does not read",
        ),
    ] {
        // The gate's own text names the factory it was asked for.
        let of_gate = match gate_client::industry_usage(&gate, WORD).await {
            Err(e) => ReadError::from(e).to_string(),
            Ok(answer) => workshop_sync::Usage::read(answer).expect_err("it does not read"),
        };
        let of_memory = workshop_sync::read(memory, &known).unwrap_err();
        for said in [of_gate, of_memory.to_string()] {
            assert!(said.contains(WORD), "{said}: it shows nothing");
        }
        let (w, cookie) = Workshop::open(State::UsageUnread).await;
        let usage = keep_usage(Arc::clone(&w.app), gate, WORD.to_owned());
        let path = memory.clone();
        let activity = keep_activity(Arc::clone(&w.app), move |_| path.clone());
        let passes = [tokio::spawn(usage), tokio::spawn(activity)];
        let got = || -> Option<[FailureKind; 2]> {
            let usage = w.app.board().usage.lock().unwrap().failed;
            let activity = w.app.board().activity.lock().unwrap().failed;
            Some([usage?.kind, activity?.kind])
        };
        let mut found = None;
        for _ in 0..200 {
            found = got();
            if found.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        passes.iter().for_each(tokio::task::JoinHandle::abort);
        assert_eq!(found, Some(kinds));

        let program = Program::start(&w).await;
        let ours = side(w.addr, &cookie).await;
        let theirs = side(program.addr, &program.sign_in().await).await;
        program.stop().await;
        for (name, page) in [("the workshop", &ours.html), ("the program", &theirs.html)] {
            assert!(page.contains(why), "{name} does not say {why:?}: {page}");
            assert!(page.contains("Token use is not available."), "{name}");
            assert!(!page.contains(WORD), "{name}: {page}");
        }
        for path in ["/v1/usage", "/v1/activity"] {
            let (_, headers, body) = w.call_with_headers("GET", path).await;
            let all = format!("{headers:?} {}", String::from_utf8_lossy(&body));
            assert!(headers.contains_key(READ_FAILED), "{all}");
            assert!(!all.contains(WORD), "{path}: {all}");
        }
    }
}

/// The workshop goes with its socket, and another one stands at the same path:
/// the program that runs on asks the new one.
#[test]
fn the_program_finds_the_socket_of_a_workshop_started_again() {
    let runtime = || tokio::runtime::Runtime::new().unwrap();
    let (first, second, own) = (runtime(), runtime(), runtime());
    let (w, _) = first.block_on(Workshop::read());
    let program = own.block_on(Program::start(&w));
    let page = |cookie: &str| {
        own.block_on(async {
            let with = [("cookie", cookie)];
            raw(program.addr, "GET", LANDING, "/", &with, None).await
        })
    };
    let cookie = own.block_on(program.sign_in());
    let (status, _, before) = page(&cookie);
    assert_eq!(status, 200);

    first.shutdown_timeout(Duration::from_secs(5));
    std::fs::remove_file(&w.socket).unwrap();
    // Asked while nobody answers, whatever it says of that.
    page(&cookie);

    let (new, _) = second.block_on(Workshop::read());
    let person = new.person.clone().unwrap();
    let handle = "made-up".to_owned();
    new.people.lock().unwrap().insert(handle, person);
    std::fs::rename(&new.socket, &w.socket).unwrap();
    let cookie = own.block_on(program.sign_in());
    let (status, _, after) = page(&cookie);
    assert_eq!(status, 200);
    assert_eq!(before.len(), after.len());
    assert!(!program.life.is_finished());
    own.block_on(program.stop());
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
        ("POST", "/v1/status", 405),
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
    async fn link(&self, _: &str, state: &Secret) -> Result<String, String> {
        let state = state.expose();
        Ok(format!("https://provider.example/?state={state}"))
    }

    async fn person(&self, _: &str, code: &Secret) -> Result<interface_auth::Person, String> {
        match code.expose() {
            "good" => {
                let handle = Secret::new("made-up");
                let person = interface_auth::Person::new(PERSON.into(), handle, None);
                Ok(person.with_account(Some(ACCOUNT.to_owned())))
            }
            _ => Err("no such code".to_owned()),
        }
    }

    async fn sign_out(&self, _: &interface_auth::Person) -> Told {
        Told::Done
    }

    /// No annex is served here, so no origin has a page to take a code.
    async fn frame(&self, _: &interface_auth::Person, _: &str, _: &str) -> Framed {
        Framed::Refused {
            status: StatusCode::NOT_FOUND,
            why: "no annex is served here".to_owned(),
        }
    }
}

/// The program, started on a workshop's socket.
pub(crate) struct Program {
    pub(crate) addr: SocketAddr,
    /// What its clock says, which stands until a test moves it.
    pub(crate) clock: Arc<AtomicI64>,
    stop: oneshot::Sender<()>,
    life: tokio::task::JoinHandle<Result<(), interface_program::Error>>,
}

impl Program {
    pub(crate) async fn start(w: &Workshop) -> Program {
        Program::start_with(w, Path::new(interface_program::views::COPIES_FOLDER)).await
    }

    /// The same, with the copies of the annexes' views in `copies`.
    pub(crate) async fn start_with(w: &Workshop, copies: &Path) -> Program {
        // The handle of [`Provider`] names the person the workshop's page has.
        if let Some(person) = &w.person {
            let mut people = w.people.lock().unwrap();
            people.insert("made-up".to_owned(), person.clone());
        }
        Program::start_by(w, copies, Provider).await
    }

    /// The same, where `exchange` signs people in.
    pub(crate) async fn start_by<E: Exchange>(w: &Workshop, copies: &Path, exchange: E) -> Program {
        let (stop, stopped) = oneshot::channel::<()>();
        let clock = Arc::new(AtomicI64::new(NOW));
        let told = Arc::clone(&clock);
        let mount = Mount {
            exchange: Box::new(|_| exchange),
            bar: default_bar(),
            clock: Arc::new(move || told.load(Ordering::SeqCst)),
        };
        let (socket, copies) = (w.socket.clone(), copies.to_owned());
        let life = tokio::spawn(async move {
            let stopped = async move {
                let _ = stopped.await;
            };
            let listener = interface_program::Listener::BindsItself;
            interface_program::run_with_copies(&socket, &listener, stopped, mount, &copies).await
        });
        for _ in 0..200 {
            if TcpStream::connect(w.listen).await.is_ok() {
                return Program {
                    addr: w.listen,
                    clock,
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
        let state = state.split('&').next().unwrap();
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
pub(crate) fn cookie_of(headers: &HeaderMap) -> String {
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
    /// Every header but the date and the length.
    headers: BTreeMap<String, String>,
    /// The status of a factory's own site, asked for the host bridge.
    factory_site: u16,
}

async fn side(addr: SocketAddr, cookie: &str) -> Side {
    let with = [("cookie", cookie)];
    let (status, headers, body) = raw(addr, "GET", LANDING, "/", &with, None).await;
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert_eq!(status, 200, "{html}");
    // A person's page is kept by nobody, so it has no tag to be asked by.
    assert_eq!(headers["cache-control"], "private, no-store");
    assert_eq!(headers.get("etag"), None);
    let headers = headers
        .iter()
        .filter(|(k, _)| !["date", "content-length"].contains(&k.as_str()))
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_owned()))
        .collect();
    let (factory_site, _, _) = raw(addr, "GET", FACTORY_SITE, "/host/bridge.json", &[], None).await;
    Side {
        html,
        headers,
        factory_site,
    }
}

/// Takes the name of the program's run out of a page of its own, and says
/// whether one was there. Its pages' presses go by it.
pub(crate) fn cut_run(html: &mut String) -> bool {
    let marked = |html: &str| {
        let from = html.find("<html data-run=\"")? + "<html".len();
        let id = &html[from + " data-run=\"".len()..];
        let id = &id[..id.find('"')?];
        let hex = id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit());
        hex.then(|| from..from + " data-run=\"\"".len() + id.len())
    };
    marked(html).map(|at| html.drain(at)).is_some()
}

/// Takes the mark of the rights that the program's page is drawn by off its bar,
/// and says whether there was one.
pub(crate) fn cut_seen(html: &mut String) -> bool {
    let marked = |html: &str| {
        let bar = html.find("<header class=\"shell-bar\"")?;
        let tag = &html[bar..bar + html[bar..].find('>')?];
        let start = " data-seen=\"";
        let from = tag.find(start)?;
        let value = &tag[from + start.len()..];
        let value = &value[..value.find('"')?];
        let (says, hex) = value.split_once(' ')?;
        let is = ["whole", "waiting"].contains(&says);
        let is = is && hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        let from = bar + from;
        is.then(|| from..from + start.len() + value.len() + 1)
    };
    marked(html).map(|at| html.drain(at)).is_some()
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

/// How the program's landing page may differ from the workshop's own, by
/// what the workshop has read. Each names the issue that mends it. A
/// difference that is not here fails the test, and so does one here that is
/// gone.
const KNOWN: &[Known] = &[
    Known {
        name: "the program's run",
        why: "the program makes one call of a press that a browser sends \
              twice, and knows by its run, which its pages name, whether it \
              still has the first; the workshop's own pages have no such name",
        mends: "tehas-app/tehas-interface#116",
        states: State::ALL,
        undo: |ours, theirs| !cut_run(&mut ours.html) && cut_run(&mut theirs.html),
    },
    Known {
        name: "the mark of the rights",
        why: "the program's page asks by it whether something changed that \
              it was drawn by; the workshop's own pages do not ask",
        mends: "tehas-app/tehas-interface#115",
        states: State::ALL,
        undo: |ours, theirs| !cut_seen(&mut ours.html) && cut_seen(&mut theirs.html),
    },
];

#[tokio::test]
async fn the_landing_page_is_the_same_from_both_but_for_the_list() {
    for state in State::ALL {
        the_same_but_for_the_list(*state).await;
    }
}

async fn the_same_but_for_the_list(state: State) {
    // Its repository says who may read it, for the menu.
    let Rig { w, cookie, .. } = &rig_of(Workshop::at(state).await, false).await;
    let program = Program::start(w).await;
    let mut ours = side(w.addr, cookie).await;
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

/// The units `industry workshop create` can make name the sockets, users and
/// folders that the workshop and the Interface's program go by.
#[test]
fn the_program_s_units_name_what_both_programs_go_by() {
    use service_containers::workshop::{ANNEX_VIEWS, Mill, PROGRAM_USER, program_units};

    assert_eq!(PROGRAM_USER, workshop::PROGRAM_USER);
    let listen = "0.0.0.0:8490".parse().unwrap();
    let units = program_units(listen, &[Mill::of(FACTORY)]);
    let mill = workshop::mill_socket(FACTORY);
    let mill_path = workshop::mill_path(FACTORY);
    let mill_path = mill_path.to_str().unwrap();
    let (_, people) = units
        .iter()
        .find(|(n, _)| n == "industry-interface.socket")
        .unwrap();
    for line in ["ListenStream=0.0.0.0:8490", "FileDescriptorName=people"] {
        assert!(people.lines().any(|l| l == line), "{line}: {people}");
    }
    let port = format!("ListenStream=0.0.0.0:{}", settings::bridge::ANNEXES_PORT);
    let name = format!("FileDescriptorName={}", workshop::ANNEX_SOCKET);
    let annex = units.iter().filter(|(_, text)| {
        let has = |line: &str| text.lines().any(|l| l == line);
        has(&port) && has(&name)
    });
    assert_eq!(annex.count(), 1, "{units:#?}");
    for (path, name, user) in [
        (
            interface_program::UI_SOCK,
            workshop::PROGRAM_SOCKET,
            workshop::PROGRAM_USER,
        ),
        (mill_path, mill.as_str(), mill.as_str()),
    ] {
        let of_it = |text: &str| {
            [
                format!("ListenStream={path}"),
                format!("FileDescriptorName={name}"),
                format!("SocketGroup={user}"),
            ]
            .iter()
            .all(|line| text.lines().any(|l| l == line))
        };
        let found = units.iter().filter(|(_, text)| of_it(text)).count();
        assert_eq!(found, 1, "{path}: {units:#?}");
    }
    assert_eq!(ANNEX_VIEWS, interface_program::views::COPIES_FOLDER);

    // The shares of the annexes' port are reckoned for so many open files, and
    // the program's own limits for as many.
    let limits: Vec<(&str, &str)> = units
        .iter()
        .flat_map(|(name, text)| text.lines().map(move |l| (name.as_str(), l)))
        .filter(|(_, line)| line.starts_with("LimitNOFILE"))
        .collect();
    let line = format!("LimitNOFILE={}", workshop::DESCRIPTORS);
    let hands_over = "industry-workshop.service.d/interface.conf";
    let both = [hands_over, "industry-interface.service"].map(|unit| (unit, line.as_str()));
    assert_eq!(limits, both);
}
