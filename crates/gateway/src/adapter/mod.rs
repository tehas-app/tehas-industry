//! The adapter listener (issue #1773, building): the factories' route to
//! their suppliers, "What an upstream must do, version 1" of tehas-factory's
//! operator spec (revision 14, part 10.4). It is a listener of its own, on
//! `[gateway] adapter_listen`, apart from the pool listener, whose routes
//! and answers it does not touch. It takes mutual TLS alone ([`tls`]): a
//! connection is bound to the one factory whose `adapter_spki` holds its
//! client certificate's key, and to that factory's one repository.
//!
//! A connection carries one request: keep alive is off. Its first line is
//! read before hyper reads it ([`first_line`]), so the gate sees a raw `#`
//! in the target that hyper's parser drops; a line too long or too slow is
//! refused with `400` and `Tehas-Upstream-Error: protocol`, and recorded.
//!
//! Each request goes through the whole version 1 gate ([`gate`]), and one
//! that fails is answered with the status the gate gives. An origin
//! request that passes goes to its destination check ([`destination`]):
//! the factory's own list, `adapter_origins`, interim until the signed
//! list takes over. `person` and `adapter` reach only an origin whose
//! `credential` is true, `none` only one whose `credential` is false, and
//! any other host, in every class, is refused with `403` and
//! `Tehas-Upstream-Error: destination`; an empty list refuses everything.
//! A `none` or `person` request that passes is forwarded ([`forward`]),
//! and the supplier's answer, or the upstream's own failure, goes back.
//!
//! `adapter` and `mint/cycle` take a token the listener mints as industry's
//! App ([`mint`]): narrowed to the factory's one repository and to exactly
//! the permissions `Tehas-Permissions` names, after the installation's own
//! grant is read. An `adapter` request goes to GitHub's API alone, with
//! that token as its `Authorization` (the factory's own is refused by the
//! gate), and only on a path of the factory's own repository, read percent
//! decoded and in any case ([`own_repository`]), or on one of two routes
//! off a repository ([`adapter_reaches`]). `POST /graphql`, written exactly
//! so and with no query string, is forwarded with the minted token,
//! narrowed to the one repository and the named permissions: GitHub
//! refuses a write outside the one repository or beyond the named
//! permissions, and a read of any private repository other than the
//! factory's own, while a write inside them goes through. A GraphQL
//! document can still read public repositories, public organisation, user
//! and account data, and GraphQL's own search across them, as industry's
//! App, on its rate limit, which the REST fence refuses; nothing parses
//! the document. `GET` of GitHub's issue search is forwarded only when its
//! query holds no raw `;` and its `q` starts with the factory's own
//! `repo:<owner>/<repo>`, `repo:` in lower case, and holds nothing but
//! `is:` and `in:` qualifiers and quoted words of one class of characters
//! ([`own_search`]). Every other path, method and search is refused with
//! `403` and `repository` before any mint; a token is kept per
//! factory and exact permission set until ten minutes before it expires.
//! `mint/cycle` answers exactly four keys, as JSON: the token and its
//! expiry, the token's permissions as GitHub answered them (its
//! `metadata: read` among them), and the factory's repository with its
//! id, name and full name, within the cycle's bound, and never keeps
//! the token; a GitHub answer that cannot be read into those four is
//! `502` with `mint`, as a mint refused for width is. A name that is
//! not one of GitHub's
//! repository permissions, a permission the installation does not grant,
//! or a level above its own, is `403` with `permissions`, and GitHub's
//! refusal or failure of a mint, an answer that does not say it is narrow
//! among them, is `502` with `mint`: nothing is forwarded without a token.
//!
//! `signin/exchange` ([`signin`]) checks its body's form, then makes the
//! person's code exchange with the App's sign-in client, whose id and
//! secret the listener reads from industry's secrets beside the App's key,
//! at GitHub's web root alone, and answers the person's token and its
//! expiry; a code GitHub refuses (`bad_verification_code`) is `502` with
//! `code`, and every other failure of the exchange, GitHub's refusal of the
//! gateway's own client among them, `502` with `signin`. The fetch route
//! is not served yet. With no App in
//! the settings, or to a host that is not GitHub's API, a request that
//! needs a mint is answered `503` and `not-served`, and so is a sign-in
//! with no sign-in client; a factory that acts as an App of its own
//! (`[github]` in its factory.toml), whose key the listener does not read,
//! is answered `503` and `own-app` on all three routes.
//!
//! Each request is one line of `adapter.jsonl` beside the records file:
//! the time, the factory, the class, the host, the path without its query,
//! `Tehas-Request-Id`, the supplier's request id when it answered with
//! one (GitHub's answer to the mint, for `mint/cycle`, and to a mint that
//! failed or was refused; GitHub's answer to the sign-in's code exchange,
//! good, refused or failed, for `signin/exchange`), and the status. Never another header's value, a
//! credential, a token or a body. The records file and its lines are not
//! touched. A forwarded request whose factory closes its connection before
//! the answer is known still leaves its line, with the status
//! [`FACTORY_GONE`], since the supplier may have had it.
//!
//! The listener caps its connections (#2487): [`CONNECTIONS_MAX`] open at
//! once, of which one factory holds [`CONNECTIONS_PER_FACTORY_MAX`] at
//! most. Past the whole cap a connection is closed at the door, before its
//! bytes are read; past a factory's cap, after its handshake and before
//! its first line, without an answer. The record queue holds
//! [`RECORDS_QUEUE`] lines: a request whose line finds no room is refused
//! with a `503` and `Tehas-Upstream-Error: busy` rather than answered with
//! its line lost, so a refused request of that kind leaves no line of its
//! own. A request's room in the queue is taken before it is forwarded, and
//! its line fills it once the answer is known.
//!
//! The module is the binary's, not the library's: the library's public
//! modules, and so its surface, stay as they are while the feature is
//! building.

mod addr;
mod first_line;
mod forward;
mod gate;
mod mint;
mod paths;
mod signin;
mod tls;

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use chrono::{DateTime, SecondsFormat, Utc};
use http_body_util::Full;
use hyper::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::Serialize;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio_rustls::TlsAcceptor;

use forward::{Failure, Outgoing, Supplier};
use gate::{Class, Permissions, Route};
use mint::{Minted, Minter};
use paths::{GRAPHQL_PATH, ISSUE_SEARCH_PATH};
use tls::{Bound, Pins};

/// The answer header naming an error of the gateway's own.
const UPSTREAM_ERROR: &str = "tehas-upstream-error";
/// The records of the adapter listener, beside the records file.
const RECORDS: &str = "adapter.jsonl";
/// How long a client has for its TLS handshake.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long a client has for a request's head.
const HEAD: Duration = Duration::from_secs(10);
/// The most connections the listener has open at once, whole: past it a
/// connection is closed at the door, so a flood cannot eat the host.
const CONNECTIONS_MAX: usize = 48;
/// The most connections of one factory at once, so no single factory can
/// fill the listener's whole cap.
const CONNECTIONS_PER_FACTORY_MAX: usize = 16;
/// The most record lines waiting for the writer: past it a new request is
/// refused, so a slow disk never answers a request whose line would be
/// lost.
const RECORDS_QUEUE: usize = 256;
/// The word of the `503` a request is refused with when the record queue
/// is full.
const BUSY: &str = "busy";

/// What the settings say of the adapter listener.
pub(crate) struct Setup {
    listen: SocketAddr,
    cert: PathBuf,
    key: PathBuf,
    pins: Pins,
    app: Option<github_client::App>,
    client: Option<signin::Client>,
}

impl Setup {
    /// The adapter listener `settings` set up, with industry's App when
    /// `[github]` names it and `secret`, industry's secrets, holds its key
    /// ([`settings::GITHUB_APP_KEY`]), and the App's sign-in client when
    /// they hold its id and secret ([`client_of`]); or None without
    /// `[gateway] adapter_listen`. The settings check has refused an
    /// address without its certificate and key, and a pin two factories
    /// share. A key that is there and is not an App's key is an error, and
    /// so is a client's id without its secret or a secret without its id;
    /// with no key, or no `[github]`, nothing is minted, and with no client
    /// no sign-in is made.
    pub(crate) fn of(
        settings: &settings::Settings,
        secret: impl Fn(&str) -> Option<String>,
    ) -> Option<Result<Setup, String>> {
        let g = settings.gateway.as_ref()?;
        let listen = g.adapter_listen?;
        let (cert, key) = (g.adapter_cert.clone()?, g.adapter_cert_key.clone()?);
        let app = match app_of(settings.github, &secret) {
            Ok(app) => app,
            Err(e) => return Some(Err(e)),
        };
        let client = match client_of(settings.github, &secret) {
            Ok(client) => client,
            Err(e) => return Some(Err(e)),
        };
        let mut pins = Pins::new();
        for f in settings.factories.values() {
            for pin in &f.adapter_spki {
                pins.insert(
                    *pin,
                    Bound {
                        factory: f.name.clone(),
                        repo: f.repo.clone(),
                        origins: f.adapter_origins.clone(),
                        own_app: f.app.is_some(),
                    },
                );
            }
        }
        Some(Ok(Setup {
            listen,
            cert,
            key,
            pins,
            app,
            client,
        }))
    }

    /// Ready to serve: the certificate and key read, the TLS config made
    /// and the adapter records opened beside `records`. Each failure is a
    /// setting's, said with its path.
    pub(crate) fn ready(self, records: &Path) -> Result<Ready, String> {
        let (chain, key) = tls::read_identity(&self.cert, &self.key)?;
        let pins = Arc::new(self.pins);
        let config = tls::server_config(chain, key, Arc::clone(&pins))?;
        if records.file_name().is_some_and(|n| n == RECORDS) {
            return Err(format!(
                "records: {} is the adapter listener's own records file; name the records file otherwise",
                records.display()
            ));
        }
        let records = records.with_file_name(RECORDS);
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&records)
            .map_err(|e| format!("records: cannot open {}: {e}", records.display()))?;
        let supplier = Supplier::new()?;
        Ok(Ready {
            listen: self.listen,
            tls: Arc::new(config),
            pins,
            records,
            supplier: Arc::new(supplier),
            minter: Arc::new(Minter::new(self.app, api_host())),
            signin: Arc::new(signin::Exchanger::new(self.client, GITHUB_WEB)),
        })
    }
}

/// Industry's App, `github` with its key in `secret`
/// ([`settings::GITHUB_APP_KEY`]): None without either, an error for a key
/// that is not an App's, said by the secret's name and never its value.
fn app_of(
    github: Option<settings::Github>,
    secret: impl Fn(&str) -> Option<String>,
) -> Result<Option<github_client::App>, String> {
    let key = secret(settings::GITHUB_APP_KEY).filter(|k| !k.trim().is_empty());
    match (github, key) {
        (Some(github), Some(b64)) => github_client::App::from(github.app_id, &b64)
            .map(Some)
            .map_err(|e| format!("{}: {e}", settings::GITHUB_APP_KEY)),
        _ => Ok(None),
    }
}

/// The App's sign-in client, its id and its secret, from `secret`,
/// industry's secrets, beside the App's key and read the same way
/// ([`settings::GITHUB_CLIENT_ID`], [`settings::GITHUB_CLIENT_SECRET`]), when
/// `[github]` names the App: None without `[github]` or without either; an
/// error, said by the missing secret's name and never a value, with one and
/// not the other.
fn client_of(
    github: Option<settings::Github>,
    secret: impl Fn(&str) -> Option<String>,
) -> Result<Option<signin::Client>, String> {
    let read = |name: &str| secret(name).filter(|v| !v.trim().is_empty());
    let id = read(settings::GITHUB_CLIENT_ID);
    let client_secret = read(settings::GITHUB_CLIENT_SECRET);
    match (github, id, client_secret) {
        (None, ..) | (_, None, None) => Ok(None),
        (Some(_), Some(id), Some(client_secret)) => Ok(Some(signin::Client::new(
            id.trim().to_owned(),
            client_secret.trim().to_owned(),
        ))),
        (Some(_), None, Some(_)) => Err(format!(
            "{}: missing, beside {}",
            settings::GITHUB_CLIENT_ID,
            settings::GITHUB_CLIENT_SECRET
        )),
        (Some(_), Some(_), None) => Err(format!(
            "{}: missing, beside {}",
            settings::GITHUB_CLIENT_SECRET,
            settings::GITHUB_CLIENT_ID
        )),
    }
}

/// GitHub's web root, where its web flow trades a sign-in's code: the one
/// host `signin/exchange` reaches.
const GITHUB_WEB: &str = "https://github.com";

/// The host of GitHub's API, as github-client names its root.
fn api_host() -> &'static str {
    github_client::API
        .strip_prefix("https://")
        .unwrap_or(github_client::API)
}

/// An adapter listener ready to serve.
pub(crate) struct Ready {
    pub(crate) listen: SocketAddr,
    tls: Arc<rustls::ServerConfig>,
    pins: Arc<Pins>,
    records: PathBuf,
    supplier: Arc<Supplier>,
    minter: Arc<Minter>,
    signin: Arc<signin::Exchanger>,
}

/// Serve the adapter listener on `listener` for ever. A failed accept is
/// said and the loop goes on, as the pool listener's does; it returns only
/// if the records writer is gone.
pub(crate) async fn serve(ready: Ready, listener: TcpListener) -> Result<(), String> {
    let (queue, rx) = Queue::channel();
    let writer = tokio::spawn(write(ready.records.clone(), rx));
    serve_with(ready, listener, queue, Some(writer)).await
}

/// The accept loop, over a queue whose receiver the caller holds: None
/// for no writer, which only the tests give.
async fn serve_with(
    ready: Ready,
    listener: TcpListener,
    queue: Queue,
    writer: Option<tokio::task::JoinHandle<()>>,
) -> Result<(), String> {
    let acceptor = TlsAcceptor::from(Arc::clone(&ready.tls));
    let limits = Arc::new(Limits::new());
    loop {
        if writer.as_ref().is_some_and(|w| w.is_finished()) {
            return Err("adapter records writer stopped".to_owned());
        }
        let tcp = match listener.accept().await {
            Ok((tcp, _)) => tcp,
            Err(e) => {
                eprintln!("adapter listener: accept: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        // The whole cap is looked at at the door: past it the connection
        // is closed before any of its bytes are read.
        let Some(all) = limits.acquire_all() else {
            drop(tcp);
            continue;
        };
        let (acceptor, pins, limits, queue) = (
            acceptor.clone(),
            Arc::clone(&ready.pins),
            Arc::clone(&limits),
            queue.clone(),
        );
        let reach = Reach {
            supplier: Arc::clone(&ready.supplier),
            minter: Arc::clone(&ready.minter),
            signin: Arc::clone(&ready.signin),
        };
        tokio::spawn(
            async move { connection(acceptor, &pins, &limits, all, queue, reach, tcp).await },
        );
    }
}

/// How a request reaches beyond the listener: the suppliers, GitHub's API
/// through the minter, and GitHub's web flow through the sign-in.
#[derive(Clone)]
struct Reach {
    supplier: Arc<Supplier>,
    minter: Arc<Minter>,
    signin: Arc<signin::Exchanger>,
}

/// The listener's caps on open connections (#2487): the whole and one
/// factory's share. A permit lives as long as its connection task, so the
/// caps count open connections, not answered requests.
struct Limits {
    all: Arc<Semaphore>,
    factories: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl Limits {
    fn new() -> Limits {
        Limits {
            all: Arc::new(Semaphore::new(CONNECTIONS_MAX)),
            factories: Mutex::new(HashMap::new()),
        }
    }

    /// A permit of the whole listener, or None when it is full.
    fn acquire_all(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.all).try_acquire_owned().ok()
    }

    /// A permit of one factory, or None when that factory is at its cap.
    /// The map grows with the factories the pins name, and no further.
    fn acquire_factory(&self, factory: &str) -> Option<OwnedSemaphorePermit> {
        let sem = {
            let mut map = self.factories.lock().unwrap();
            Arc::clone(
                map.entry(factory.to_owned())
                    .or_insert_with(|| Arc::new(Semaphore::new(CONNECTIONS_PER_FACTORY_MAX))),
            )
        };
        Arc::clone(&sem).try_acquire_owned().ok()
    }
}

/// The record queue (#2487): bounded, so a writer that falls behind backs
/// the listener up to refusals rather than to lost lines. A request whose
/// line finds no room is refused with [`queue_full`] before it is
/// answered, so a line is only ever held by a request that was answered.
#[derive(Clone)]
struct Queue {
    tx: mpsc::Sender<Line>,
}

impl Queue {
    /// The queue with its bound, and the receiver for the writer.
    fn channel() -> (Queue, mpsc::Receiver<Line>) {
        let (tx, rx) = mpsc::channel(RECORDS_QUEUE);
        (Queue { tx }, rx)
    }

    /// Take `line`, or say it found no room.
    fn admit(&self, line: Line) -> bool {
        self.tx.try_send(line).is_ok()
    }

    /// Room for one line, held until the line is known, or None when the
    /// queue is full.
    fn reserve(&self) -> Option<mpsc::OwnedPermit<Line>> {
        self.tx.clone().try_reserve_owned().ok()
    }
}

/// One connection: the handshake, the binding to its factory, its first
/// line, then its one request over HTTP/1.1. A handshake that fails or
/// takes too long ends it with nothing answered, and so does a client gone
/// before its first line ends. A first line too long or too slow is
/// answered `400` and recorded, without a request.
async fn connection(
    acceptor: TlsAcceptor,
    pins: &Pins,
    limits: &Limits,
    all: OwnedSemaphorePermit,
    records: Queue,
    reach: Reach,
    tcp: tokio::net::TcpStream,
) {
    // The whole permit is held until this function ends: the caps count
    // open connections, so closing frees the room.
    let _all = all;
    let Ok(Ok(stream)) = tokio::time::timeout(HANDSHAKE, acceptor.accept(tcp)).await else {
        return;
    };
    // The verifier took the certificate by its pin, so it is bound; one
    // that is not is closed, never served.
    let Some(bound) = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .and_then(tls::spki_sha256)
        .and_then(|pin| pins.get(&pin).cloned())
    else {
        return;
    };
    // Past its cap a factory is closed after the handshake and before its
    // first line, without an answer; it reconnects when one of its own
    // connections ends.
    let Some(_factory) = limits.acquire_factory(&bound.factory) else {
        return;
    };
    let mut stream = stream;
    let first = match first_line::read(&mut stream, first_line::MAX, first_line::TIME).await {
        Ok(first) => first,
        Err(stop) => {
            let why = match stop {
                first_line::Stop::OverLong => "the request line is too long",
                first_line::Stop::Late => "the request line did not come in time",
                first_line::Stop::Gone => return,
            };
            first_line::refuse(&mut stream, why).await;
            // A refusal of the first line the queue cannot hold is said
            // to the client all the same; its line waits nowhere.
            records.admit(Line {
                time: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
                factory: bound.factory.clone(),
                class: None,
                host: None,
                path: None,
                request_id: None,
                supplier_request_id: None,
                status: StatusCode::BAD_REQUEST.as_u16(),
            });
            return;
        }
    };
    let raw_hash = first.raw_hash;
    let bound = Arc::new(bound);
    let service = service_fn(move |req: Request<hyper::body::Incoming>| {
        let (bound, reach, records) = (Arc::clone(&bound), reach.clone(), records.clone());
        async move { Ok::<_, Infallible>(handle(&bound, &reach, &records, req, raw_hash).await) }
    });
    let _ = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEAD)
        .keep_alive(false)
        .max_buf_size(first_line::MAX)
        .serve_connection(
            TokioIo::new(first_line::Replay::new(first.bytes, stream)),
            service,
        )
        .await;
}

/// One record line of the adapter listener.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Line {
    time: String,
    factory: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    class: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    /// The path without its query.
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    /// The supplier's request id, `X-GitHub-Request-Id`, when it answered
    /// with one.
    #[serde(skip_serializing_if = "Option::is_none")]
    supplier_request_id: Option<String>,
    status: u16,
}

/// One request: its room in the record queue first, then its answer, its
/// own or the supplier's, then its line in that room. A request that finds
/// no room is refused, not answered with its line lost; a line the writer
/// cannot keep is lost with the writer, which the accept loop sees.
async fn handle(
    bound: &Bound,
    reach: &Reach,
    records: &Queue,
    req: Request<hyper::body::Incoming>,
    raw_hash: bool,
) -> Response<Full<Bytes>> {
    let Some(room) = records.reserve() else {
        return queue_full();
    };
    let now = Utc::now();
    let (work, line) = match answer(bound, &reach.minter, &req, raw_hash, now) {
        Answer::Done(reply, line) => {
            room.send(line);
            return reply;
        }
        Answer::Work(work, line) => (work, line),
    };
    let mut held = Held {
        room: Some(room),
        line: Some(line),
    };
    let supplier = reach.supplier.as_ref();
    let reply = match work {
        Work::Forward(out) => forwarded(&mut held, supplier, out, req.into_body(), now).await,
        Work::Adapter(mut out, permissions) => {
            let credential = reach
                .minter
                .adapter(
                    supplier,
                    (&bound.factory, &bound.repo),
                    &permissions,
                    out.deadline,
                )
                .await;
            match credential {
                Ok(credential) => {
                    out.credential = Some(credential);
                    // The mint took its time: the forward's bound starts now.
                    forwarded(&mut held, supplier, out, req.into_body(), Utc::now()).await
                }
                Err(refused) => {
                    held.supplier_request_id(refused.supplier_request_id);
                    refused.failure.response()
                }
            }
        }
        Work::Cycle(permissions, deadline) => {
            match reach
                .minter
                .cycle(supplier, &bound.repo, &permissions, deadline)
                .await
            {
                Ok(minted) => {
                    held.supplier_request_id(minted.supplier_request_id.clone());
                    cycle_answer(&minted)
                }
                Err(refused) => {
                    held.supplier_request_id(refused.supplier_request_id);
                    refused.failure.response()
                }
            }
        }
        Work::Signin(deadline) => {
            let (head, body) = req.into_parts();
            let (reply, id) = reach
                .signin
                .exchange(&head.headers, body, deadline, now)
                .await;
            held.supplier_request_id(id);
            reply
        }
    };
    held.send(reply.status().as_u16());
    reply
}

/// The supplier's answer to `out`, or the upstream's failure, with the
/// supplier's request id put on its line.
async fn forwarded(
    held: &mut Held,
    supplier: &Supplier,
    out: Outgoing,
    body: hyper::body::Incoming,
    now: DateTime<Utc>,
) -> Response<Full<Bytes>> {
    match forward::forward(supplier, out, body, now).await {
        Ok(answered) => {
            held.supplier_request_id(answered.supplier_request_id);
            answered.response
        }
        Err(failure) => failure.response(),
    }
}

/// The answer of `mint/cycle`: exactly four keys, in this order, built
/// field by field and never GitHub's answer passed through (it carries
/// `repository_selection`, `installation` and more): `token` and
/// `expires_at` as GitHub wrote them, `permissions` as GitHub answered
/// them for the token (its `metadata: read` among them), and
/// `repositories` as one object of `id`, `name` and `full_name`, the
/// factory's repository as GitHub named it. As JSON, never to be kept by
/// a cache, with GitHub's request id.
fn cycle_answer(minted: &Minted) -> Response<Full<Bytes>> {
    let (id, name, full_name) = minted.repository();
    let mut repository = serde_json::Map::new();
    repository.insert("id".to_owned(), serde_json::json!(id));
    repository.insert("name".to_owned(), serde_json::json!(name));
    repository.insert("full_name".to_owned(), serde_json::json!(full_name));
    let mut body = serde_json::Map::new();
    body.insert("token".to_owned(), serde_json::json!(minted.token.value));
    body.insert(
        "expires_at".to_owned(),
        serde_json::json!(minted.token.expires_at),
    );
    body.insert(
        "permissions".to_owned(),
        serde_json::Value::Object(minted.permissions.clone()),
    );
    body.insert(
        "repositories".to_owned(),
        serde_json::Value::Array(vec![serde_json::Value::Object(repository)]),
    );
    let body = serde_json::Value::Object(body);
    let mut response = Response::new(Full::new(Bytes::from(body.to_string())));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(id) = minted
        .supplier_request_id
        .as_deref()
        .and_then(|id| HeaderValue::from_str(id).ok())
    {
        headers.insert(forward::SUPPLIER_REQUEST_ID, id);
    }
    response
}

/// The status a line holds when the factory closed its connection before
/// the answer was known: the request may have reached the supplier, and
/// nothing went back.
const FACTORY_GONE: u16 = 499;

/// A forwarded request's line in its room. Sent with the answer's status,
/// or, when the request is dropped before that, the factory having closed
/// its connection, with [`FACTORY_GONE`]: a request that reached the
/// forward always leaves its one line.
struct Held {
    room: Option<mpsc::OwnedPermit<Line>>,
    line: Option<Line>,
}

impl Held {
    fn supplier_request_id(&mut self, id: Option<String>) {
        if let Some(line) = self.line.as_mut() {
            line.supplier_request_id = id;
        }
    }

    fn send(&mut self, status: u16) {
        if let (Some(room), Some(mut line)) = (self.room.take(), self.line.take()) {
            line.status = status;
            room.send(line);
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.send(FACTORY_GONE);
    }
}

/// What a request comes to before any supplier is reached: answered here,
/// with its line, or work beyond the listener, with its line still to take
/// the status.
enum Answer {
    Done(Response<Full<Bytes>>, Line),
    Work(Work, Line),
}

/// The work of a request beyond the listener.
enum Work {
    /// `none` or `person`: forward as it is.
    Forward(Outgoing),
    /// `adapter` to GitHub's API: mint, or take a kept token, then forward.
    Adapter(Outgoing, Permissions),
    /// `mint/cycle`: mint, and answer the token.
    Cycle(Permissions, DateTime<Utc>),
    /// `signin/exchange`: check the body's form, then make the exchange.
    Signin(DateTime<Utc>),
}

impl Answer {
    /// The answer here, for the tests: None when it has work beyond.
    #[cfg(test)]
    fn done(self) -> Option<(Response<Full<Bytes>>, Line)> {
        match self {
            Answer::Done(reply, line) => Some((reply, line)),
            Answer::Work(..) => None,
        }
    }
}

/// The word of the `403` a host outside the factory's list gets.
const DESTINATION: &str = "destination";

/// A host outside the factory's list for its class.
const OUTSIDE: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    DESTINATION,
    "the host is not one of the factory's origins for this class",
);
/// A route the listener does not serve, or cannot without an App.
const NOT_SERVED: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    gate::NOT_SERVED,
    "not served: this route forwards nothing yet",
);
/// A factory that acts as an App of its own: the listener holds no key of
/// it, so it mints nothing for it and makes no sign-in for it.
const OWN_APP: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    "own-app",
    "the factory acts as an App of its own, whose key the gateway does not hold",
);
/// An `adapter` request [`adapter_reaches`] refuses: a path of another
/// repository or of none, a search that is not of the factory's own
/// repository alone, or GraphQL's endpoint not written exactly so. One
/// text, true of each.
const REPOSITORY: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "repository",
    "the request is not a path of the factory's own repository, a search of it alone or the GraphQL endpoint written exactly so",
);

/// 10.4's destinations, by the factory's list: `person` and `adapter`
/// reach a host whose `credential` is true, `none` one whose `credential`
/// is false; any other host, and every host of an empty list, is refused.
fn destination(origins: &BTreeMap<String, bool>, class: Class, host: &str) -> bool {
    matches!(
        (class, origins.get(host)),
        (Class::Person | Class::Adapter, Some(true)) | (Class::None, Some(false))
    )
}

/// Whether an `adapter` request on GitHub's API, `method` on `path` with
/// `query`, may be forwarded: a path of `repo`, the factory's own
/// ([`own_repository`]), or one of the routes off a repository the adapter
/// must reach. This is the one place that forwards on them, and the list
/// is two routes, [`GRAPHQL_PATH`] and [`ISSUE_SEARCH_PATH`], written in
/// the `paths` module.
///
/// GitHub's GraphQL endpoint, `POST` alone, its path written exactly as
/// [`GRAPHQL_PATH`] holds it, never escaped, with no word after it, under
/// no other prefix and with no query string. The operator
/// spec (revision 14, part 10.3) names it: "The built-in adapter uses `gh
/// api graphql` widely (`ticket.rs`, `port/board.rs`,
/// `port/blueprints/edits.rs`, `port/code_host.rs`, `releases.rs`,
/// `port/identity.rs`), so `POST /graphql` is fenced like the routes", and
/// its reach is bounded by the token, not by the path: "Every token the
/// host attaches is narrowed to the instance's one repository (10.4), so
/// GitHub itself refuses an ID of another private repository." The token
/// minted here is narrowed to the factory's one repository and to the
/// permissions named, so GitHub refuses a write outside the one
/// repository or beyond the named permissions, and a read of any private
/// repository but the factory's own, while a write inside them goes
/// through. Nothing here parses the document: a GraphQL document can
/// still read public repositories, public organisation, user and account
/// data, and GraphQL's own search across them, as industry's App, on its
/// rate limit, which the paths of the REST routes refuse.
///
/// GitHub's issue search, `GET` alone, its path written exactly as
/// [`ISSUE_SEARCH_PATH`] holds it, and its query held to the factory's own
/// repository ([`own_search`]). The spec's
/// `search` composite (10.1) has the host write `repo:<owner>/<repo>`
/// first, and the factory's built in adapter searches its blueprints so.
/// Every other path, and every other search, is refused with `repository`.
fn adapter_reaches(repo: &str, method: &hyper::Method, path: &str, query: Option<&str>) -> bool {
    own_repository(repo, path)
        || (method == hyper::Method::POST && query.is_none() && path == GRAPHQL_PATH)
        || (method == hyper::Method::GET && path == ISSUE_SEARCH_PATH && own_search(repo, query))
}

/// Whether an issue search's `query` stays in `repo`, the factory's own,
/// failing closed: any query this cannot read is refused.
///
/// A raw `;` anywhere in it is refused, since some parsers split pairs on
/// it as well as on `&`. Its keys are then `q` once, and `page`,
/// `per_page`, `sort` and `order` with ASCII letters and digits alone; any
/// other key, an escaped key or a second `q`, before or after the first,
/// is refused. The `q`, with `+` as a space and percent decoded once, is
/// UTF-8 with no escape left in it, and its words, each after one space,
/// are these alone: `repo:<owner>/<repo>` first, `repo:` in lower case and
/// the owner and name compared as [`own_repository`] compares them, then
/// the qualifiers the factory sends, `is:` and `in:` with lower case
/// letters and commas, and words in quotes of [`quoted`] characters. So no
/// other `repo`, `org`, `user` or `owner` qualifier, in any case, quoted,
/// negated, in a group or after other white space, no boolean word or
/// group that could widen the search, and no separator a parser could
/// read as a second `q`, gets through.
fn own_search(repo: &str, query: Option<&str>) -> bool {
    let Some((_, owner, name)) = own_words(repo) else {
        return false;
    };
    let Some(query) = query.filter(|q| !q.contains(';')) else {
        return false;
    };
    let mut q = None;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            return false;
        };
        match key {
            "q" if q.is_none() => q = Some(value),
            "page" | "per_page" | "sort" | "order"
                if !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric()) => {}
            _ => return false,
        }
    }
    let Some(text) = q.and_then(|q| {
        let decoded = gate::percent_decoded(q.replace('+', " ").as_bytes())?;
        String::from_utf8(decoded).ok().filter(|t| !t.contains('%'))
    }) else {
        return false;
    };
    let mut words = text.split(' ');
    let first = words.next().and_then(|w| w.strip_prefix("repo:"));
    let Some((o, n)) = first.and_then(|f| f.split_once('/')) else {
        return false;
    };
    o.eq_ignore_ascii_case(&owner)
        && n.eq_ignore_ascii_case(&name)
        && words.all(|w| search_qualifier(w) || quoted_word(w))
}

/// A qualifier the factory's search sends: `is:` or `in:`, then lower
/// case letters and commas.
fn search_qualifier(word: &str) -> bool {
    word.split_once(':').is_some_and(|(key, value)| {
        matches!(key, "is" | "in")
            && !value.is_empty()
            && value.bytes().all(|b| b.is_ascii_lowercase() || b == b',')
    })
}

/// A word in quotes, as the factory quotes one: one or more [`quoted`]
/// characters between two quotes.
fn quoted_word(word: &str) -> bool {
    word.strip_prefix('"')
        .and_then(|w| w.strip_suffix('"'))
        .is_some_and(|inner| !inner.is_empty() && inner.chars().all(quoted))
}

/// The one class of a character inside a quoted search word: what the
/// factory's blueprint search sends inside quotes, visible ASCII and non
/// ASCII letters and digits, less a quote and a backslash, which it splits
/// on, a colon, which would make a qualifier, and `;`, `=` and `&`, which
/// a parser could read as a second `q`. So no white space, no control
/// character and no non ASCII character but a letter or a digit is in it.
fn quoted(c: char) -> bool {
    !matches!(c, '"' | '\\' | ':' | ';' | '=' | '&')
        && (c.is_ascii_graphic() || (!c.is_ascii() && c.is_alphanumeric()))
}

/// The words of `repo`'s own path as github-client writes it: its first
/// word, the owner and the name.
fn own_words(repo: &str) -> Option<(String, String, String)> {
    let own = github_client::app::installation_path(repo).ok()?;
    let own = own.strip_suffix("/installation")?;
    let mut words = own.split('/').skip(1).map(str::to_owned);
    Some((words.next()?, words.next()?, words.next()?))
}

/// Whether an `adapter` path on GitHub's API stays in `repo`, the
/// factory's own, failing closed. 10.4 asks it: "The credential attached
/// in `adapter` is no wider than `Tehas-Permissions`, and never wider than
/// the certificate's repository".
///
/// The path, percent decoded once, is the repository's own path
/// (github-client's first word of a repository path, then its owner and
/// name, each compared in any case, as GitHub compares them) or a path
/// under it, with no dot segment and no empty word but a last one. Every
/// other path is refused: GitHub's other forms of a repository (by its
/// id), an organisation's, a person's, GitHub's own, and a path that still
/// holds an escape once decoded, so a double encoding is never read one
/// way here and another way at GitHub.
fn own_repository(repo: &str, path: &str) -> bool {
    let Some((word, owner, name)) = own_words(repo) else {
        return false;
    };
    let Some(decoded) = gate::percent_decoded(path.as_bytes()) else {
        return false;
    };
    let Ok(decoded) = String::from_utf8(decoded) else {
        return false;
    };
    if decoded.contains(['%', '\\']) {
        return false;
    }
    let Some(rest) = decoded.strip_prefix('/') else {
        return false;
    };
    let words: Vec<&str> = rest.split('/').collect();
    let [w, o, n, under @ ..] = words.as_slice() else {
        return false;
    };
    let last = under.len().saturating_sub(1);
    w.eq_ignore_ascii_case(&word)
        && o.eq_ignore_ascii_case(&owner)
        && n.eq_ignore_ascii_case(&name)
        && under
            .iter()
            .enumerate()
            .all(|(i, u)| !matches!(*u, "." | "..") && (!u.is_empty() || i == last))
}

/// The line of a request of `bound` at `now`: its route, as far as it was
/// read, and its request id.
fn line_of(
    bound: &Bound,
    now: DateTime<Utc>,
    route: Option<&Route>,
    request_id: Option<String>,
    status: u16,
) -> Line {
    let (class, host, path) = match route {
        Some(r @ Route::Origin { host, path, .. }) => {
            (Some(r.class_word()), Some(host.clone()), Some(path.clone()))
        }
        Some(r @ Route::Core(_)) => (Some(r.class_word()), None, None),
        None => (None, None, None),
    };
    Line {
        time: now.to_rfc3339_opts(SecondsFormat::Millis, true),
        factory: bound.factory.clone(),
        class,
        host,
        path,
        request_id,
        supplier_request_id: None,
        status,
    }
}

/// The answer to `req` from the factory `bound`, at `now`, and its record:
/// its own, or the work beyond the listener. `raw_hash`: the request line
/// as sent held a `#`.
fn answer<B>(
    bound: &Bound,
    minter: &Minter,
    req: &Request<B>,
    raw_hash: bool,
    now: DateTime<Utc>,
) -> Answer {
    let p = match gate::gate(req.method(), req.uri(), raw_hash, req.headers(), now) {
        Ok(p) => p,
        Err(r) => {
            let failure = Failure {
                status: r.status,
                word: r.upstream_error,
                why: r.why,
            };
            let line = line_of(
                bound,
                now,
                r.route.as_deref(),
                r.request_id,
                r.status.as_u16(),
            );
            return Answer::Done(failure.response(), line);
        }
    };
    let line = |status: u16| {
        line_of(
            bound,
            now,
            Some(&p.route),
            Some(p.request_id.clone()),
            status,
        )
    };
    let refuse = |f: Failure| Answer::Done(f.response(), line(f.status.as_u16()));
    match &p.route {
        Route::Origin {
            class,
            host,
            path,
            query,
        } => {
            if !destination(&bound.origins, *class, host) {
                return refuse(OUTSIDE);
            }
            let out = Outgoing {
                class: *class,
                credential: None,
                host: host.clone(),
                path: path.clone(),
                query: query.clone(),
                method: req.method().clone(),
                headers: req.headers().clone(),
                deadline: p.deadline,
            };
            match (class, &p.permissions) {
                (Class::None | Class::Person, _) => Answer::Work(Work::Forward(out), line(0)),
                (Class::Adapter, _) if bound.own_app => refuse(OWN_APP),
                (Class::Adapter, Some(permissions)) if minter.mints() && host == minter.api() => {
                    if adapter_reaches(&bound.repo, req.method(), path, query.as_deref()) {
                        Answer::Work(Work::Adapter(out, permissions.clone()), line(0))
                    } else {
                        refuse(REPOSITORY)
                    }
                }
                (Class::Adapter, _) => refuse(NOT_SERVED),
            }
        }
        Route::Core("mint" | "signin") if bound.own_app => refuse(OWN_APP),
        Route::Core("mint") => match &p.permissions {
            Some(permissions) if minter.mints() => {
                Answer::Work(Work::Cycle(permissions.clone(), p.deadline), line(0))
            }
            _ => refuse(NOT_SERVED),
        },
        Route::Core("signin") => Answer::Work(Work::Signin(p.deadline), line(0)),
        Route::Core(_) => refuse(NOT_SERVED),
    }
}

/// The answer when the record queue is full: a `503` of the upstream's
/// own, named `busy`. The request is refused rather than answered with its
/// line lost.
fn queue_full() -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from("the record queue is full\n")));
    *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
    headers.insert(UPSTREAM_ERROR, HeaderValue::from_static(BUSY));
    response
}

/// Append each line to `path`, opening it again after a failure. A failure
/// is said once until a line is written again.
async fn write(path: PathBuf, mut lines: mpsc::Receiver<Line>) {
    let mut file = None;
    let mut failing = false;
    while let Some(line) = lines.recv().await {
        let Ok(mut text) = serde_json::to_string(&line) else {
            continue;
        };
        text.push('\n');
        if file.is_none() {
            file = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .await
                .ok();
        }
        let written = match file.as_mut() {
            Some(f) => f.write_all(text.as_bytes()).await.is_ok(),
            None => false,
        };
        if written {
            failing = false;
        } else {
            file = None;
            if !failing {
                eprintln!("adapter records: cannot write {}", path.display());
            }
            failing = true;
        }
    }
}

#[cfg(test)]
mod tests;
