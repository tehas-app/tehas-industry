//! The forwarding of the `none`, `person` and `adapter` classes to a
//! supplier (10.4, "What an upstream must do, version 1"): one request,
//! over a connection of its own, to the origin the request names, which the
//! factory's list has already let through ([`super::destination`]).
//!
//! - Where: the host is resolved, and each address is held to 10.3's
//!   checks ([`super::addr`]) before it is connected to; a name with no
//!   address that passes is not connected to at all. Each address has
//!   [`CONNECT_MAX`] to take the connection before the next is tried. The
//!   port is 443.
//! - TLS: 1.3, or 1.2 with the AEAD suites of the listener's own provider,
//!   ALPN `http/1.1`, no resumption; the supplier's certificate must chain
//!   to the webpki roots and name the host. The system's store is never
//!   read.
//! - What goes: the method, the path and the query, and the request's
//!   headers by [`REQUEST_HEADERS`] alone. `Tehas-Request-Id` goes as is;
//!   the other `Tehas-*` headers are read and never sent. In `person` the
//!   factory's `Authorization` goes byte for byte; in `none` none goes; in
//!   `adapter` the token the listener minted goes, and the factory's own
//!   never comes (the gate refuses it). The upstream attaches nothing else
//!   of its own but `Host` and `Accept-Encoding: gzip`; a sink call
//!   ([`is_sink`]) asks `identity`, so its answer rides on uncompressed.
//! - Streams: a sink call's `200` goes back to the factory as it comes,
//!   piece by piece, never stored whole. Its bounds are the deadline and
//!   [`SINK_CALL_MAX`] for the call, [`SINK_SILENT`] for a silence in the
//!   middle, and [`SINK_MAX`] bytes; past any of them the stream ends
//!   where it stands, and what was written is what the factory keeps. A
//!   sink answer that is not a `200`, or not `identity` though
//!   `identity` was asked, is no stream: it is answered whole or refused
//!   as any other answer is.
//! - What comes back: the supplier's status and body as they came, a
//!   `3xx` among them, never followed, and its headers by
//!   [`ANSWER_HEADERS`] alone; `Location` on a `3xx` alone, and
//!   `Content-Length` on the answer to a `HEAD` alone, which has no body
//!   to count. `X-GitHub-Request-Id` is kept, and recorded beside
//!   `Tehas-Request-Id`. The supplier's `Date` is kept, so the listener
//!   writes none of its own: a factory ends a pause at that date plus
//!   `Retry-After`, which counts from the supplier's clock alone. A `1xx`
//!   hyper hands on, a `101` among them, is never passed back: it is the
//!   upstream's `502`.
//! - Encodings: `gzip` or `identity`, both ways, and no other spelling. A
//!   body is counted after it is inflated, against [`REQUEST_MAX`] going
//!   and [`ANSWER_MAX`] coming, so a gzip bomb is cut at the cap; the
//!   inflate runs on the blocking pool, never on an async worker. A gzip
//!   answer goes back as it came, once it is known to inflate within the
//!   cap; an empty one, of a `HEAD`, a `204` or a `304`, has nothing to
//!   inflate and goes back as it came, as an empty gzip request body goes
//!   on. `Transfer-Encoding` is none or `chunked` alone, the one coding
//!   hyper takes off whole: a coding before it, `gzip, chunked` among
//!   them, would leave the body unsaid and uncounted, so a request with
//!   one is a `400` and an answer a `502`.
//! - Time: the call is cut when `Tehas-Deadline` passes, or after
//!   [`CALL_MAX`], whichever comes first. A request with less than
//!   [`LEFT_MIN`] left is not sent.
//!
//! Each failure of the upstream's own is a `502`, `503` or `504` with
//! `Tehas-Upstream-Error` naming it ([`Failure`]), so nothing reads as the
//! supplier's answer, and never as a success, when the supplier is down.
//! Nothing here is kept: no body, no header value, no token.

use std::future::Future;
use std::io::{self, Read};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Frame;
use hyper::header::{
    ACCEPT_ENCODING, AUTHORIZATION, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HOST,
    HeaderMap, HeaderName, HeaderValue, LOCATION, TRANSFER_ENCODING,
};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
#[cfg(test)]
use rustls::RootCertStore;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, version};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;

use super::gate::{Class, PORT_METHOD, PROTOCOL, REQUEST_ID};
use super::mint::Lent;
use super::{BoxBody, BoxError, UPSTREAM_ERROR, addr, boxed_body, tls};

/// The most bytes of a request body, counted after it is inflated.
pub(crate) const REQUEST_MAX: usize = 4 << 20;
/// The most bytes of an answer body, counted after it is inflated.
pub(crate) const ANSWER_MAX: usize = 10 << 20;
/// The longest a supplier call runs, whatever the deadline says: a
/// deadline far ahead holds no connection for ever.
pub(crate) const CALL_MAX: Duration = Duration::from_secs(120);
/// The least time left before the deadline for a request to be sent.
pub(crate) const LEFT_MIN: Duration = Duration::from_secs(1);
/// How long one of a supplier's addresses has to take the connection,
/// so an address that never answers leaves time for the next.
const CONNECT_MAX: Duration = Duration::from_secs(5);
/// The port of every supplier: https.
const PORT: u16 = 443;
/// The most bytes of a sink stream, counted as they ride on: past it the
/// stream is cut, and what came is what the factory keeps.
pub(crate) const SINK_MAX: usize = 1 << 30;
/// How long a sink stream may say nothing before it is ended: a supplier
/// that goes silent mid-answer leaves a cut stream, not a held connection.
pub(crate) const SINK_SILENT: Duration = Duration::from_secs(30);
/// The longest a sink call runs, whatever the deadline says: a stream is
/// not a way to hold a connection for ever.
pub(crate) const SINK_CALL_MAX: Duration = Duration::from_secs(600);
/// What a row's sink produces, by the last word of the port method: a
/// call naming one rides on to the factory as a stream.
const SINK_VERBS: [&str; 3] = ["download", "archive", "fetch"];

/// Whether `headers` name a sink call: the last dot-segment of the port
/// method is one of [`SINK_VERBS`].
pub(crate) fn is_sink(headers: &HeaderMap) -> bool {
    headers
        .get(PORT_METHOD)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|method| match method.rsplit_once('.') {
            Some((_, verb)) => SINK_VERBS.contains(&verb),
            None => SINK_VERBS.contains(&method),
        })
}

/// The headers of the factory's request that go to the supplier, beside
/// `Authorization` in `person`. Every other header stays: the hop by hop
/// ones, `Tehas-Deadline`, `Tehas-Port-Method` and `Tehas-Permissions`
/// among them.
pub(crate) const REQUEST_HEADERS: [&str; 8] = [
    REQUEST_ID,
    "accept",
    "content-type",
    "content-encoding",
    "user-agent",
    "if-none-match",
    "if-modified-since",
    "x-github-api-version",
];

/// The supplier request id kept in the answer and in the record.
pub(crate) const SUPPLIER_REQUEST_ID: &str = "x-github-request-id";

/// The headers of the supplier's answer that go back to the factory, beside
/// `Location` on a `3xx`. `Set-Cookie`, `WWW-Authenticate` and every other
/// header stay. `Date` is the supplier's, which the plugin reads with
/// `Retry-After`; without it hyper would write the listener's own.
pub(crate) const ANSWER_HEADERS: [&str; 17] = [
    SUPPLIER_REQUEST_ID,
    "content-type",
    "content-encoding",
    "etag",
    "last-modified",
    "cache-control",
    "vary",
    "link",
    "date",
    "retry-after",
    "x-ratelimit-limit",
    "x-ratelimit-remaining",
    "x-ratelimit-reset",
    "x-ratelimit-used",
    "x-ratelimit-resource",
    "x-github-media-type",
    "x-github-api-version-selected",
];

/// A request the gate and the factory's list let through, to forward. It
/// holds the factory's headers, `Authorization` among them, so it has no
/// `Debug`: nothing prints it.
pub(crate) struct Outgoing {
    pub(crate) class: Class,
    /// The `Authorization` the upstream attaches in `adapter`: the token it
    /// minted, marked sensitive. None in the other classes. Boxed, so that
    /// work with no such token is not as large as work with one.
    pub(crate) credential: Option<Box<Lent>>,
    pub(crate) host: String,
    pub(crate) path: String,
    pub(crate) query: Option<String>,
    pub(crate) method: Method,
    pub(crate) headers: HeaderMap,
    pub(crate) deadline: DateTime<Utc>,
    /// Whether this is a sink call, whose answer rides on as a stream
    /// ([`is_sink`], read when the request was answered by the gate).
    pub(crate) sink: bool,
}

/// The supplier's answer, ready to go back, and its request id. A whole
/// body or a stream: the answer's own shape says which.
pub(crate) struct Answered {
    pub(crate) response: Response<BoxBody>,
    pub(crate) supplier_request_id: Option<String>,
}

/// A failure of the upstream's own, or a request body the upstream does
/// not take: the status, the `Tehas-Upstream-Error` word ([`PROTOCOL`] for
/// a `400`, as the gate's) and a fixed reason that never holds a value of
/// the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) status: StatusCode,
    pub(crate) word: Option<&'static str>,
    pub(crate) why: &'static str,
}

impl Failure {
    pub(crate) const fn of(status: StatusCode, word: &'static str, why: &'static str) -> Failure {
        Failure {
            status,
            word: Some(word),
            why,
        }
    }

    /// A request body the upstream does not take: the factory's to fix,
    /// a request not of the protocol's form.
    const fn body(why: &'static str) -> Failure {
        Failure::of(StatusCode::BAD_REQUEST, PROTOCOL, why)
    }

    pub(crate) fn response(self) -> Response<Full<Bytes>> {
        let mut response = Response::new(Full::new(Bytes::from(format!("{}\n", self.why))));
        *response.status_mut() = self.status;
        let headers = response.headers_mut();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        if let Some(word) = self.word {
            headers.insert(UPSTREAM_ERROR, HeaderValue::from_static(word));
        }
        response
    }
}

const NO_TIME: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    "deadline",
    "Tehas-Deadline leaves no time to send the request",
);
const DEADLINE: Failure = Failure::of(
    StatusCode::GATEWAY_TIMEOUT,
    "deadline",
    "Tehas-Deadline passed before the supplier answered",
);
const TIMEOUT: Failure = Failure::of(
    StatusCode::GATEWAY_TIMEOUT,
    "timeout",
    "the supplier did not answer within the upstream's bound",
);
const RESOLVE: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "resolve",
    "the supplier's name did not resolve",
);
const ADDRESS: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "address",
    "the supplier's name resolves only to refused addresses",
);
const CONNECT: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "connect",
    "the supplier could not be connected to",
);
const TLS: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "tls",
    "the supplier's TLS was refused",
);
const ANSWER: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "answer",
    "the supplier closed or broke its answer",
);
const ENCODING: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "encoding",
    "the supplier's answer is not gzip or identity, or does not inflate",
);
const ANSWER_CAP: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "body-cap",
    "the supplier's answer is over the cap",
);

type Found = Pin<Box<dyn Future<Output = io::Result<Vec<SocketAddr>>> + Send>>;
/// Finds a host's addresses on the supplier port.
pub(crate) type Resolve = Arc<dyn Fn(&str) -> Found + Send + Sync>;

/// How suppliers are reached: the roots their certificates must chain to,
/// how names are resolved, and the body caps.
pub(crate) struct Supplier {
    tls: Arc<ClientConfig>,
    pub(super) resolve: Resolve,
    request_max: usize,
    answer_max: usize,
    /// How long one address has to take the connection.
    pub(super) connect_max: Duration,
    /// The most bytes of a sink stream.
    pub(super) sink_max: usize,
    /// How long a sink stream may say nothing before it is ended.
    pub(super) sink_silent: Duration,
    /// The longest a sink call runs.
    pub(super) sink_call_max: Duration,
    /// The loopback addresses the tests' fake suppliers listen on, let past
    /// the address checks. The binary has no such field: nothing in the
    /// settings or the binary can make an exemption.
    #[cfg(test)]
    pub(super) exempt: Vec<SocketAddr>,
}

impl Supplier {
    /// The suppliers as the binary reaches them: the webpki roots, the
    /// system's resolver, port 443, the caps above, no exemption.
    pub(crate) fn new() -> Result<Supplier, String> {
        Ok(Supplier {
            tls: Arc::new(client_config(Roots::Webpki)?),
            resolve: Arc::new(|host: &str| {
                let host = host.to_owned();
                Box::pin(async move {
                    Ok(tokio::net::lookup_host((host.as_str(), PORT))
                        .await?
                        .collect())
                })
            }),
            request_max: REQUEST_MAX,
            answer_max: ANSWER_MAX,
            connect_max: CONNECT_MAX,
            sink_max: SINK_MAX,
            sink_silent: SINK_SILENT,
            sink_call_max: SINK_CALL_MAX,
            #[cfg(test)]
            exempt: Vec::new(),
        })
    }

    /// The tests' suppliers: `roots` alone (the test CA), names resolved by
    /// `resolve`, `exempt` the one address let past the address checks, and
    /// the caps given. Only the tests reach it.
    #[cfg(test)]
    pub(crate) fn for_tests(
        roots: Vec<rustls::pki_types::CertificateDer<'static>>,
        resolve: Resolve,
        exempt: Option<SocketAddr>,
        caps: (usize, usize),
    ) -> Supplier {
        let mut store = RootCertStore::empty();
        for r in roots {
            store.add(r).unwrap();
        }
        Supplier {
            tls: Arc::new(client_config(Roots::Only(store)).unwrap()),
            resolve,
            request_max: caps.0,
            answer_max: caps.1,
            connect_max: CONNECT_MAX,
            sink_max: SINK_MAX,
            sink_silent: SINK_SILENT,
            sink_call_max: SINK_CALL_MAX,
            exempt: exempt
                .into_iter()
                .filter(|a| a.ip().is_loopback())
                .collect(),
        }
    }

    /// Whether `addr` may be connected to.
    pub(super) fn allowed(&self, addr: SocketAddr) -> bool {
        #[cfg(test)]
        if self.exempt.contains(&addr) {
            return true;
        }
        !addr::refused(addr.ip())
    }

    /// The cap of a request body: the same figure the shared reader of
    /// [`read_request_body`] counts every forwarded body against.
    pub(crate) fn request_max(&self) -> usize {
        self.request_max
    }
}

/// The roots a supplier's certificate must chain to.
enum Roots {
    /// Mozilla's set, as webpki-roots packs it, through hyper-rustls, which
    /// brings it for the other clients. Never the system's store.
    Webpki,
    /// The tests' CA alone.
    #[cfg(test)]
    Only(RootCertStore),
}

/// The client config every supplier connection uses.
fn client_config(roots: Roots) -> Result<ClientConfig, String> {
    use hyper_rustls::ConfigBuilderExt;
    let builder = ClientConfig::builder_with_provider(Arc::new(tls::provider()))
        .with_protocol_versions(&[&version::TLS13, &version::TLS12])
        .map_err(|e| format!("supplier TLS: {e}"))?;
    let mut config = match roots {
        Roots::Webpki => builder.with_webpki_roots(),
        #[cfg(test)]
        Roots::Only(store) => builder.with_root_certificates(store),
    }
    .with_no_client_auth();
    config.alpn_protocols = vec![tls::ALPN.to_vec()];
    config.resumption = rustls::client::Resumption::disabled();
    config.enable_early_data = false;
    Ok(config)
}

/// Forward `out`, with the factory's `body`, at `now`.
pub(crate) async fn forward<B>(
    supplier: &Supplier,
    out: Outgoing,
    body: B,
    now: DateTime<Utc>,
) -> Result<Answered, Failure>
where
    B: hyper::body::Body<Data = Bytes> + Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let deadline = out.deadline;
    bounded(deadline, now, call(supplier, out, body)).await
}

/// `work`, at `now`, bounded by `deadline` and by [`CALL_MAX`], whichever
/// comes first: not begun with less than [`LEFT_MIN`] left, and cut when
/// its bound passes, each with the failure that names it.
pub(crate) async fn bounded<T>(
    deadline: DateTime<Utc>,
    now: DateTime<Utc>,
    work: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    let left = (deadline - now).to_std().unwrap_or(Duration::ZERO);
    if left < LEFT_MIN {
        return Err(NO_TIME);
    }
    let (bound, cut) = if left <= CALL_MAX {
        (left, DEADLINE)
    } else {
        (CALL_MAX, TIMEOUT)
    };
    match tokio::time::timeout(bound, work).await {
        Ok(answer) => answer,
        Err(_) => Err(cut),
    }
}

/// The supplier call itself, without its bound.
async fn call<B>(supplier: &Supplier, out: Outgoing, body: B) -> Result<Answered, Failure>
where
    B: hyper::body::Body<Data = Bytes> + Send,
    B::Error: Into<BoxError>,
{
    let body = read_request_body(body, &out.headers, supplier.request_max).await?;
    let request = outgoing_request(&out, body)?;
    let (head, raw) = exchange(supplier, &out.host, request, out.credential.as_deref()).await?;
    let supplier_request_id = request_id_of(&head.headers);
    let response = whole_answer(head, raw, &out.method, supplier.answer_max).await?;
    Ok(Answered {
        response,
        supplier_request_id,
    })
}

/// The whole answer to a request of `method`: the supplier's status and
/// body as they came, its headers by the allow-list, and its length kept
/// for a `HEAD` alone. A gzip body must inflate within `answer_max` to
/// pass at all; an empty one has nothing to inflate.
async fn whole_answer(
    head: hyper::http::response::Parts,
    raw: Bytes,
    method: &Method,
    answer_max: usize,
) -> Result<Response<BoxBody>, Failure> {
    match encoding(&head.headers) {
        Some(Encoding::Identity) => {}
        // An empty body has nothing to inflate: the answer to a `HEAD`, a
        // `204` or a `304` goes back as it came, its encoding named.
        Some(Encoding::Gzip) if raw.is_empty() => {}
        Some(Encoding::Gzip) => match inflated(raw.clone(), answer_max).await {
            Inflated::Within => {}
            Inflated::Over => return Err(ANSWER_CAP),
            Inflated::Broken => return Err(ENCODING),
        },
        None => return Err(ENCODING),
    }
    let mut response = Response::new(boxed_body(Full::new(raw)));
    *response.status_mut() = head.status;
    *response.headers_mut() = answer_headers(head.status, &head.headers);
    // A `HEAD` answer has no body, so its length is the supplier's to say.
    if method == Method::HEAD
        && let Some(v) = head.headers.get(CONTENT_LENGTH)
    {
        response.headers_mut().insert(CONTENT_LENGTH, v.clone());
    }
    Ok(response)
}

/// One request to `host` and the head of its answer, the body still to be
/// read: a connection of its own, by the address checks and the roots of
/// `supplier`, driven beside the answer and dropped with it, so a cut call
/// leaves nothing running. The body is capped at `cap` bytes.
struct Opened {
    head: hyper::http::response::Parts,
    body: Limited<hyper::body::Incoming>,
    /// Kept until the body is spent: dropping it early ends the request's
    /// standing on the connection.
    _send: hyper::client::conn::http1::SendRequest<Full<Bytes>>,
    driver: Abort<Result<(), hyper::Error>>,
}

/// Sends `request`, which carries the minted token `lent` when there is
/// one. A `401` is told to it here, at the head: the token is turned away
/// whatever becomes of the rest of the answer.
async fn open(
    supplier: &Supplier,
    host: &str,
    request: Request<Full<Bytes>>,
    lent: Option<&Lent>,
    cap: usize,
) -> Result<Opened, Failure> {
    let stream = connect(supplier, host).await?;
    let (mut send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| ANSWER)?;
    let driver = Abort(tokio::spawn(conn));
    let answer = send.send_request(request).await.map_err(|_| ANSWER)?;
    let (head, incoming) = answer.into_parts();
    if head.status == StatusCode::UNAUTHORIZED
        && let Some(lent) = lent
    {
        lent.turned_away();
    }
    // A `1xx` hyper hands on, a `101` above all, is no answer to a request
    // that asked no upgrade.
    if head.status.is_informational() {
        return Err(ANSWER);
    }
    if !transfer_coding_taken(&head.headers) {
        return Err(ENCODING);
    }
    Ok(Opened {
        head,
        body: Limited::new(incoming, cap),
        _send: send,
        driver,
    })
}

/// One request to `host` and its whole answer, its body capped and not yet
/// inflated.
async fn exchange(
    supplier: &Supplier,
    host: &str,
    request: Request<Full<Bytes>>,
    lent: Option<&Lent>,
) -> Result<(hyper::http::response::Parts, Bytes), Failure> {
    let Opened {
        head,
        body,
        _send,
        driver,
    } = open(supplier, host, request, lent, supplier.answer_max).await?;
    let raw = body
        .collect()
        .await
        .map_err(|e| {
            if e.downcast_ref::<LengthLimitError>().is_some() {
                ANSWER_CAP
            } else {
                ANSWER
            }
        })?
        .to_bytes();
    drop(driver);
    Ok((head, raw))
}

/// Forward the sink call `out`: its `200` goes back as a stream, each
/// piece as it comes, and anything else is answered whole as any other
/// answer is. The head is bound by `deadline` and [`SINK_CALL_MAX`],
/// whichever comes first; the stream then runs under the same pair,
/// [`SINK_SILENT`] silences and [`SINK_MAX`] bytes.
pub(crate) async fn forward_stream<B>(
    supplier: &Supplier,
    out: Outgoing,
    body: B,
    now: DateTime<Utc>,
) -> Result<Answered, Failure>
where
    B: hyper::body::Body<Data = Bytes> + Send,
    B::Error: Into<BoxError>,
{
    let left = (out.deadline - now).to_std().unwrap_or(Duration::ZERO);
    if left < LEFT_MIN {
        return Err(NO_TIME);
    }
    let bound = left.min(supplier.sink_call_max);
    let (cut, began) = (
        if left <= supplier.sink_call_max {
            DEADLINE
        } else {
            TIMEOUT
        },
        tokio::time::Instant::now(),
    );
    match tokio::time::timeout(bound, stream_call(supplier, out, body, bound, began)).await {
        Ok(answer) => answer,
        Err(_) => Err(cut),
    }
}

/// The sink call itself: the head first, then the stream or the whole
/// answer. What the stream had already ridden on when a bound cut it
/// stands: a cut file leaves what was written.
async fn stream_call<B>(
    supplier: &Supplier,
    out: Outgoing,
    body: B,
    bound: Duration,
    began: tokio::time::Instant,
) -> Result<Answered, Failure>
where
    B: hyper::body::Body<Data = Bytes> + Send,
    B::Error: Into<BoxError>,
{
    let body = read_request_body(body, &out.headers, supplier.request_max).await?;
    let request = outgoing_request(&out, body)?;
    let Opened {
        head,
        body,
        _send,
        driver,
    } = open(
        supplier,
        &out.host,
        request,
        out.credential.as_deref(),
        supplier.sink_max,
    )
    .await?;
    let supplier_request_id = request_id_of(&head.headers);
    if head.status != StatusCode::OK {
        // What is not the stream is an answer whole, capped as the others
        // are and never left a stream's byte.
        let raw = Limited::new(body, supplier.answer_max)
            .collect()
            .await
            .map_err(|e| {
                if e.downcast_ref::<LengthLimitError>().is_some() {
                    ANSWER_CAP
                } else {
                    ANSWER
                }
            })?
            .to_bytes();
        drop(driver);
        let response = whole_answer(head, raw, &out.method, supplier.answer_max).await?;
        return Ok(Answered {
            response,
            supplier_request_id,
        });
    }
    // A stream is what was asked for: `identity`, and nothing else rides on.
    if encoding(&head.headers) != Some(Encoding::Identity) {
        return Err(ENCODING);
    }
    let (tx, rx) = mpsc::channel::<Result<Bytes, BoxError>>(8);
    let rest = bound.saturating_sub(began.elapsed());
    tokio::spawn(pump(tx, body, _send, driver, supplier.sink_silent, rest));
    let mut response = Response::new(Streamed { rx }.boxed());
    *response.status_mut() = StatusCode::OK;
    *response.headers_mut() = answer_headers(StatusCode::OK, &head.headers);
    Ok(Answered {
        response,
        supplier_request_id,
    })
}

/// Carries the pieces of a stream from the supplier to the factory, each
/// chunk as it comes, until the answer ends, breaks, or is cut: by a
/// silence of `silent`, by the call's `rest`, or by the byte cap `Limited`
/// holds on the body. What rode on before a cut stands: the factory keeps
/// what was written. Dropping the sender ends the body where it stands.
async fn pump(
    tx: mpsc::Sender<Result<Bytes, BoxError>>,
    mut body: Limited<hyper::body::Incoming>,
    _send: hyper::client::conn::http1::SendRequest<Full<Bytes>>,
    // Held for the pump's whole life: dropping it ends the connection.
    _driver: Abort<Result<(), hyper::Error>>,
    silent: Duration,
    rest: Duration,
) {
    let overall = tokio::time::sleep(rest);
    tokio::pin!(overall);
    loop {
        let frame = tokio::select! {
            biased;
            frame = body.frame() => frame,
            () = &mut overall => {
                let _ = tx.send(Err("the sink call ran past its bound".into())).await;
                return;
            }
            () = tokio::time::sleep(silent) => {
                let _ = tx.send(Err("the supplier went silent mid-answer".into())).await;
                return;
            }
        };
        match frame {
            None => return,
            // A frame that carries no bytes rides on with it.
            Some(Ok(frame)) => {
                if let Ok(chunk) = frame.into_data() {
                    // The factory is gone: the stream and the connection end.
                    if tx.send(Ok(chunk)).await.is_err() {
                        return;
                    }
                }
            }
            Some(Err(_)) => {
                let _ = tx.send(Err("the supplier broke its answer".into())).await;
                return;
            }
        }
    }
}

/// A body that rides on as it comes: the pieces the pump caught, in the
/// order they came, ending at its bound or its break.
struct Streamed {
    rx: mpsc::Receiver<Result<Bytes, BoxError>>,
}

impl hyper::body::Body for Streamed {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        match self.get_mut().rx.poll_recv(cx) {
            Poll::Ready(Some(chunk)) => Poll::Ready(Some(chunk.map(Frame::data))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// The answer to one of the gateway's own requests: its status, the
/// supplier's request id, whether its content coding is `identity`, and
/// its body, which no failure ever holds.
pub(crate) struct Own {
    pub(crate) status: StatusCode,
    pub(crate) supplier_request_id: Option<String>,
    pub(crate) identity: bool,
    /// The seconds the answer's `Retry-After` held out, when it named a
    /// plain number: the spent refusal's moment to come back is drawn
    /// from it.
    pub(crate) retry_after: Option<u64>,
    /// Whether the answer said GitHub's budget is spent: GitHub says it
    /// with `x-ratelimit-remaining` at zero, on `403` as on `429`.
    pub(crate) budget_spent: bool,
    /// The epoch second the answer's `x-ratelimit-reset` named, when it
    /// named one: the spent refusal's moment to come back, ahead of
    /// `Retry-After`.
    pub(crate) rate_reset: Option<i64>,
    pub(crate) body: Bytes,
}

/// One request of the gateway's own to `host`, GitHub's API for a mint or
/// the sign-in exchange, the way a forwarded one goes: the address checks,
/// the roots and the answer cap of `supplier`. It asks no encoding, so an
/// answer in any but `identity` is the caller's to refuse, by its own
/// word, with GitHub's request id still read. Its bound is the caller's.
pub(crate) async fn own(
    supplier: &Supplier,
    host: &str,
    mut request: Request<Full<Bytes>>,
) -> Result<Own, Failure> {
    let value = HeaderValue::from_str(host).map_err(|_| Failure::body("not a host name"))?;
    request.headers_mut().insert(HOST, value);
    let (head, body) = exchange(supplier, host, request, None).await?;
    Ok(Own {
        status: head.status,
        supplier_request_id: request_id_of(&head.headers),
        identity: encoding(&head.headers) == Some(Encoding::Identity),
        retry_after: retry_after_of(&head.headers),
        budget_spent: remaining_zero(&head.headers),
        rate_reset: rate_reset_of(&head.headers),
        body,
    })
}

/// Whether the answer's `x-ratelimit-remaining` reads zero.
fn remaining_zero(headers: &HeaderMap) -> bool {
    headers
        .get("x-ratelimit-remaining")
        .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        == Some(0)
}

/// The epoch second the answer's `x-ratelimit-reset` named, when it
/// named one worth heeding.
fn rate_reset_of(headers: &HeaderMap) -> Option<i64> {
    headers
        .get("x-ratelimit-reset")
        .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|n| *n > 0)
}

/// The seconds of an answer's `Retry-After`, when it is a plain number.
fn retry_after_of(headers: &HeaderMap) -> Option<u64> {
    headers
        .get("retry-after")
        .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

/// The supplier's request id in `headers`, when it is one worth recording.
fn request_id_of(headers: &HeaderMap) -> Option<String> {
    headers
        .get(SUPPLIER_REQUEST_ID)
        .filter(|v| is_token(v.as_bytes()))
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
}

/// Aborts its task when dropped.
struct Abort<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for Abort<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The factory's request body, whole, checked against `max` after it is
/// inflated. It goes on as it came.
pub(crate) async fn read_request_body<B>(
    body: B,
    headers: &HeaderMap,
    max: usize,
) -> Result<Bytes, Failure>
where
    B: hyper::body::Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    const OVER: Failure = Failure::body("the request body is over the cap");
    if !transfer_coding_taken(headers) {
        return Err(Failure::body(
            "the request's Transfer-Encoding is not chunked alone",
        ));
    }
    let raw = Limited::new(body, max)
        .collect()
        .await
        .map_err(|e| {
            if e.downcast_ref::<LengthLimitError>().is_some() {
                OVER
            } else {
                Failure::body("the request body did not come whole")
            }
        })?
        .to_bytes();
    match encoding(headers) {
        Some(Encoding::Identity) => Ok(raw),
        // An empty body has nothing to inflate: it goes on as it came, its
        // encoding named, as an empty answer comes back.
        Some(Encoding::Gzip) if raw.is_empty() => Ok(raw),
        Some(Encoding::Gzip) => match inflated(raw.clone(), max).await {
            Inflated::Within => Ok(raw),
            Inflated::Over => Err(OVER),
            Inflated::Broken => Err(Failure::body("the request body does not inflate")),
        },
        None => Err(Failure::body("the request body is not gzip or identity")),
    }
}

/// The request to the supplier: origin form, `Host` the origin's host, the
/// factory's headers by the allow-list, `Authorization` in `person` the
/// factory's and in `adapter` the minted token's, and in `none` none.
fn outgoing_request(out: &Outgoing, body: Bytes) -> Result<Request<Full<Bytes>>, Failure> {
    let target = match &out.query {
        Some(q) => format!("{}?{q}", out.path),
        None => out.path.clone(),
    };
    let mut request = Request::builder()
        .method(out.method.clone())
        .uri(target)
        .body(Full::new(body))
        .map_err(|_| Failure::body("the request cannot be built again"))?;
    let headers = request.headers_mut();
    for name in REQUEST_HEADERS {
        for v in out.headers.get_all(name) {
            headers.append(HeaderName::from_static(name), v.clone());
        }
    }
    let credential = match out.class {
        Class::Person => out.headers.get(AUTHORIZATION),
        Class::Adapter => out.credential.as_deref().map(Lent::credential),
        Class::None => None,
        // The open class is the credential host's way back: it is answered
        // before any forward, so nothing of it is ever sent here, and it
        // would carry no credential if it were.
        Class::Open => None,
    };
    if let Some(v) = credential {
        headers.insert(AUTHORIZATION, v.clone());
    }
    let host = HeaderValue::from_str(&out.host).map_err(|_| Failure::body("not a host name"))?;
    headers.insert(HOST, host);
    // A sink answer rides on as it came: what was asked for is what
    // stands, and a supplier that still compresses is refused.
    headers.insert(
        ACCEPT_ENCODING,
        HeaderValue::from_static(if out.sink { "identity" } else { "gzip" }),
    );
    Ok(request)
}

/// A TLS connection to `host` on the supplier port, at the first of its
/// addresses that passes the checks and takes the connection.
async fn connect(
    supplier: &Supplier,
    host: &str,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, Failure> {
    let found = (supplier.resolve)(host).await.map_err(|_| RESOLVE)?;
    if found.is_empty() {
        return Err(RESOLVE);
    }
    let allowed: Vec<SocketAddr> = found.into_iter().filter(|a| supplier.allowed(*a)).collect();
    if allowed.is_empty() {
        return Err(ADDRESS);
    }
    // Each address has its own bound, so one that never answers leaves the
    // rest of the call's time to the next.
    let mut tcp = None;
    for a in allowed {
        if let Ok(Ok(t)) = tokio::time::timeout(supplier.connect_max, TcpStream::connect(a)).await {
            tcp = Some(t);
            break;
        }
    }
    let tcp = tcp.ok_or(CONNECT)?;
    let name = ServerName::try_from(host.to_owned()).map_err(|_| TLS)?;
    TlsConnector::from(Arc::clone(&supplier.tls))
        .connect(name, tcp)
        .await
        .map_err(|_| TLS)
}

/// The encodings taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Identity,
    Gzip,
}

/// The body's `Content-Encoding`: none or `identity`, or `gzip`, one value
/// in one header. None for anything else.
fn encoding(headers: &HeaderMap) -> Option<Encoding> {
    let mut all = headers.get_all(CONTENT_ENCODING).iter();
    match (all.next(), all.next()) {
        (None, _) => Some(Encoding::Identity),
        (Some(v), None) => match v.to_str().ok()?.trim().to_ascii_lowercase().as_str() {
            "identity" => Some(Encoding::Identity),
            "gzip" => Some(Encoding::Gzip),
            _ => None,
        },
        (Some(_), Some(_)) => None,
    }
}

/// Whether the body's `Content-Encoding` is none or `identity` alone:
/// what the board of the persisted document takes, refusing a body that
/// would have to be inflated to be judged.
pub(crate) fn identity_body(headers: &HeaderMap) -> bool {
    matches!(encoding(headers), Some(Encoding::Identity))
}

/// Whether the body's `Transfer-Encoding` is none, or `chunked` alone, in
/// any case: what hyper takes off whole. Any other coding, before
/// `chunked` or in its place, hyper leaves on the body.
fn transfer_coding_taken(headers: &HeaderMap) -> bool {
    let mut codings = headers
        .get_all(TRANSFER_ENCODING)
        .iter()
        .flat_map(|v| v.as_bytes().split(|b| *b == b','));
    match (codings.next(), codings.next()) {
        (None, _) => true,
        (Some(c), None) => c.trim_ascii().eq_ignore_ascii_case(b"chunked"),
        (Some(_), Some(_)) => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Inflated {
    Within,
    Over,
    Broken,
}

/// Whether `gz` inflates to `max` bytes or fewer, worked out on the
/// blocking pool, so the inflate never holds an async worker and a cut
/// call is answered on time. A cut call leaves the inflate to finish
/// there, bounded by `max`.
async fn inflated(gz: Bytes, max: usize) -> Inflated {
    tokio::task::spawn_blocking(move || inflated_within(&gz, max))
        .await
        .unwrap_or(Inflated::Broken)
}

/// Whether `gz` inflates to `max` bytes or fewer. The inflated bytes are
/// counted and dropped, never kept, so a bomb costs at most `max` bytes of
/// work.
fn inflated_within(gz: &[u8], max: usize) -> Inflated {
    let mut reader = flate2::read::MultiGzDecoder::new(gz);
    let mut buf = vec![0u8; 64 << 10];
    let mut total = 0usize;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => return Inflated::Within,
            Ok(n) => {
                total += n;
                if total > max {
                    return Inflated::Over;
                }
            }
            Err(_) => return Inflated::Broken,
        }
    }
}

/// The answer's headers by the allow-list; `Location` on a `3xx` alone.
fn answer_headers(status: StatusCode, from: &HeaderMap) -> HeaderMap {
    let mut out = HeaderMap::new();
    for name in ANSWER_HEADERS {
        for v in from.get_all(name) {
            out.append(HeaderName::from_static(name), v.clone());
        }
    }
    if status.is_redirection()
        && let Some(v) = from.get(LOCATION)
    {
        out.insert(LOCATION, v.clone());
    }
    out
}

/// A request id worth recording: visible ASCII, 1 to 128 bytes.
pub(super) fn is_token(b: &[u8]) -> bool {
    !b.is_empty() && b.len() <= 128 && b.iter().all(u8::is_ascii_graphic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    /// Every request the upstream does not take is the gateway's own
    /// `400`, with the protocol word, as a refusal of the gate is: those
    /// the wire cannot reach, a request that cannot be built again and a
    /// host that is no host name, among them.
    #[test]
    fn a_request_the_upstream_does_not_take_says_protocol() {
        for why in [
            "the request cannot be built again",
            "not a host name",
            "the request body is over the cap",
        ] {
            let r = Failure::body(why).response();
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{why}");
            assert_eq!(r.headers()[UPSTREAM_ERROR], "protocol", "{why}");
        }
    }

    #[test]
    fn a_gzip_body_is_counted_after_it_is_inflated() {
        assert_eq!(inflated_within(&gz(&[0; 1000]), 1000), Inflated::Within);
        assert_eq!(inflated_within(&gz(&[0; 1001]), 1000), Inflated::Over);
        // A bomb: a few kilobytes that inflate to 64 MiB, cut at the cap.
        let bomb = gz(&vec![0; 64 << 20]);
        assert!(bomb.len() < 128 << 10, "{}", bomb.len());
        assert_eq!(inflated_within(&bomb, 1 << 20), Inflated::Over);
        assert_eq!(inflated_within(b"not gzip", 1000), Inflated::Broken);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_inflate_runs_off_the_async_workers() {
        // On a runtime of one thread, a timer still fires while a bomb is
        // inflated: the inflate does not hold the thread.
        let bomb = Bytes::from(gz(&vec![0; 64 << 20]));
        let ticked = tokio::select! {
            biased;
            _ = inflated(bomb, 64 << 20) => false,
            () = tokio::time::sleep(Duration::from_millis(1)) => true,
        };
        assert!(ticked, "the inflate held the runtime's thread");
    }

    #[test]
    fn only_gzip_and_identity_are_taken() {
        let with = |v: &[&str]| {
            let mut h = HeaderMap::new();
            for v in v {
                h.append(CONTENT_ENCODING, HeaderValue::from_str(v).unwrap());
            }
            encoding(&h)
        };
        assert_eq!(with(&[]), Some(Encoding::Identity));
        assert_eq!(with(&["identity"]), Some(Encoding::Identity));
        assert_eq!(with(&["gzip"]), Some(Encoding::Gzip));
        assert_eq!(with(&["GZIP"]), Some(Encoding::Gzip));
        for bad in [
            &["br"][..],
            &["deflate"],
            &["gzip, br"],
            &["gzip", "gzip"],
            &["zstd"],
            &["x-gzip"],
        ] {
            assert_eq!(with(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_chunked_alone_is_taken_as_a_transfer_coding() {
        let with = |v: &[&str]| {
            let mut h = HeaderMap::new();
            for v in v {
                h.append(TRANSFER_ENCODING, HeaderValue::from_str(v).unwrap());
            }
            transfer_coding_taken(&h)
        };
        assert!(with(&[]));
        assert!(with(&["chunked"]));
        assert!(with(&[" Chunked "]));
        for bad in [
            &["gzip, chunked"][..],
            &["gzip", "chunked"],
            &["chunked, chunked"],
            &["chunked", "chunked"],
            &["identity, chunked"],
            &["gzip"],
            &["deflate"],
            &[""],
            &["chunked,"],
        ] {
            assert!(!with(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_answer_keeps_its_allowed_headers_and_location_on_a_3xx_alone() {
        let mut from = HeaderMap::new();
        for (n, v) in [
            ("content-type", "application/json"),
            ("x-github-request-id", "ABCD:1234"),
            ("etag", "\"e\""),
            ("date", "Sat, 01 Jan 2005 00:00:00 GMT"),
            ("set-cookie", "s=1"),
            ("www-authenticate", "Basic"),
            ("location", "https://supplier.test/elsewhere"),
            ("connection", "close"),
            ("x-other", "1"),
        ] {
            from.insert(HeaderName::from_static(n), HeaderValue::from_static(v));
        }
        let ok = answer_headers(StatusCode::OK, &from);
        let names: Vec<&str> = ok.keys().map(HeaderName::as_str).collect();
        assert_eq!(
            names,
            ["x-github-request-id", "content-type", "etag", "date"]
        );
        assert_eq!(ok["date"], "Sat, 01 Jan 2005 00:00:00 GMT");
        let moved = answer_headers(StatusCode::FOUND, &from);
        assert_eq!(moved[LOCATION], "https://supplier.test/elsewhere");
        for gone in ["set-cookie", "www-authenticate", "connection", "x-other"] {
            assert!(!moved.contains_key(gone), "{gone}");
        }
    }
}
