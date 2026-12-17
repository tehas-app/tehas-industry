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
//! `adapter` is not served yet: every `adapter` request is answered `503`
//! and `not-served`, save a factory that acts as an App of its own, whose
//! key the listener does not read, answered `503` and `own-app`. The mint
//! and the sign-in exchange are cut until the credential port returns.
//!
//! Each request is one line of `adapter.jsonl` beside the records file:
//! the time, the factory, the class, the host, the path without its query,
//! `Tehas-Request-Id`, the supplier's request id when it answered with
//! one, and the status. Never another header's value, a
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
use hyper::header::{CONTENT_TYPE, HeaderValue};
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
use gate::{Class, Route};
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
}

impl Setup {
    /// The adapter listener `settings` set up, or None without
    /// `[gateway] adapter_listen`. The settings check has refused an
    /// address without its certificate and key, and a pin two factories
    /// share.
    pub(crate) fn of(
        settings: &settings::Settings,
        _secret: impl Fn(&str) -> Option<String>,
    ) -> Option<Result<Setup, String>> {
        let g = settings.gateway.as_ref()?;
        let listen = g.adapter_listen?;
        let (cert, key) = (g.adapter_cert.clone()?, g.adapter_cert_key.clone()?);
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
        })
    }
}

/// An adapter listener ready to serve.
pub(crate) struct Ready {
    pub(crate) listen: SocketAddr,
    tls: Arc<rustls::ServerConfig>,
    pins: Arc<Pins>,
    records: PathBuf,
    supplier: Arc<Supplier>,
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
        };
        tokio::spawn(
            async move { connection(acceptor, &pins, &limits, all, queue, reach, tcp).await },
        );
    }
}

/// How a request reaches beyond the listener: the suppliers.
#[derive(Clone)]
struct Reach {
    supplier: Arc<Supplier>,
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
    let (work, line) = match answer(bound, &req, raw_hash, now) {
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
/// A route the listener does not serve.
const NOT_SERVED: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    gate::NOT_SERVED,
    "not served: this route forwards nothing yet",
);
/// A factory that acts as an App of its own: the listener holds no key of
/// it, so it gives it no credential.
const OWN_APP: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    "own-app",
    "the factory acts as an App of its own, whose key the gateway does not hold",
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
fn answer<B>(bound: &Bound, req: &Request<B>, raw_hash: bool, now: DateTime<Utc>) -> Answer {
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
            match class {
                Class::None | Class::Person => Answer::Work(Work::Forward(out), line(0)),
                Class::Adapter if bound.own_app => refuse(OWN_APP),
                Class::Adapter => refuse(NOT_SERVED),
            }
        }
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
