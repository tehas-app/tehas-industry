//! The proxy: `/<pool>/v1/<path>` to the pool's model servers, with the
//! caller's key swapped for the server's token. What a server answers, busy
//! answers included, goes back as it came: status, headers and body. The
//! gateway never retries, queues or reorders; it tries the next server only
//! when one cannot be reached at all. A pool with no servers answers 503.
//!
//! A server may name the models it takes. A call for a model goes only to
//! the servers that take it, in their order, and a model no server takes
//! answers 404. In such a pool `GET models` is answered by the gateway: the
//! list of each server that answers, cut to the models it takes, so a
//! factory that checks its models are offered sees every one of them.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body::{Body, Frame};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::config::{Caller, Config, Server};
use crate::live::{InFlight, Open};
use crate::records::{Record, Tokens, Unread};
use crate::usage::{self, Events, Usage};

/// The largest request body forwarded.
pub const BODY_MAX: usize = 64 << 20;
/// The most of a JSON answer kept on the side to read its usage. A longer
/// answer still goes to the caller whole; its usage is recorded as unknown.
pub const USAGE_READ_MAX: usize = 8 << 20;
/// The status of a record whose caller hung up before any server answered,
/// the number nginx uses for it. It goes in the record only.
const CALLER_GONE: u16 = 499;
/// The request header naming the issue a factory's cycle or planning turn
/// works on. Read for the record, never forwarded to a model server.
const ISSUE_HEADER: &str = "x-tehas-issue";
/// The longest an issue number in that header may be. A `u64` is at most 20
/// digits, so anything longer is not a number tehas sent.
const ISSUE_DIGITS_MAX: usize = 20;

/// How long to wait for the TCP connection to a model server. Past it the server counts as
/// unreachable, so the pool loop moves on instead of waiting for the OS's own
/// TCP timeout, which is minutes.
pub const CONNECT: Duration = Duration::from_secs(5);
/// How long to wait for the answer's headers. The body, once it has begun, is not
/// bounded: a long stream is not the gateway's problem.
pub const HEAD: Duration = Duration::from_secs(30);

type Out = BoxBody<Bytes, hyper::Error>;

pub struct Gateway {
    config: Config,
    /// For a server with a token: plain http only to a local address.
    client: Client<net::Https, Full<Bytes>>,
    /// For a server with no token, which is sent no key: plain http to any
    /// host, as the pool file allows.
    keyless: Client<net::Https, Full<Bytes>>,
    records: mpsc::UnboundedSender<Record>,
    live: InFlight,
}

impl Gateway {
    pub fn new(
        config: Config,
        records: mpsc::UnboundedSender<Record>,
        live: InFlight,
    ) -> Arc<Self> {
        let tuning = net::Tuning {
            connect_timeout: Some(CONNECT),
            ..net::Tuning::default()
        };
        // A server's token goes over plain http only to a local address:
        // the connector holds that rule, whatever the pool file says.
        let client = Client::builder(TokioExecutor::new()).build(net::https_tuned(&tuning));
        let keyless = Client::builder(TokioExecutor::new())
            .build(net::Https::keyless(net::Resolver::system(), &tuning));
        Arc::new(Gateway {
            config,
            client,
            keyless,
            records,
            live,
        })
    }

    /// The client for `server`: the one that holds plain http to a local
    /// address when the server is sent a token.
    fn client_of(&self, server: &crate::config::Server) -> &Client<net::Https, Full<Bytes>> {
        if server.token.is_some() {
            &self.client
        } else {
            &self.keyless
        }
    }

    /// Answer connections on `listener` for ever.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        loop {
            let (stream, _) = match listener.accept().await {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("accept: {e}");
                    continue;
                }
            };
            let gw = Arc::clone(&self);
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |req| Arc::clone(&gw).handle(req));
                // A connection the caller dropped is not the gateway's error.
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    }

    async fn handle(self: Arc<Self>, req: Request<Incoming>) -> Result<Response<Out>, Infallible> {
        let path = req.uri().path().to_owned();
        let Some((pool_name, rest)) = split(&path) else {
            return Ok(refuse(StatusCode::NOT_FOUND, "not a pool's /v1 path"));
        };
        let Some(pool) = self.config.pools.get(pool_name) else {
            return Ok(refuse(StatusCode::NOT_FOUND, "no such pool"));
        };
        let caller = match site::bearer(req.headers()).and_then(|k| self.config.caller(k)) {
            Some(c) if c.pool == pool.name => c.clone(),
            _ => {
                return Ok(refuse(
                    StatusCode::UNAUTHORIZED,
                    "no valid key for this pool",
                ));
            }
        };

        // The issue of a factory's request, never of a person's: their tokens
        // are counted toward their project, so a header on their key names no
        // ticket of theirs.
        let issue = caller
            .project
            .is_none()
            .then(|| issue_of(req.headers()))
            .flatten();

        let (parts, body) = req.into_parts();
        let body = match Limited::new(body, BODY_MAX).collect().await {
            Ok(b) => b.to_bytes(),
            Err(_) => {
                return Ok(refuse(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "request too large or cut off",
                ));
            }
        };
        let prepared = usage::prepare(&body);
        if pool.servers.is_empty() {
            self.record(&caller, &prepared, issue, 503, Tokens::None);
            return Ok(refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                "the pool has no model server configured",
            ));
        }
        let servers: Vec<&crate::config::Server> = pool
            .servers
            .iter()
            .filter(|s| s.serves(prepared.model.as_deref()))
            .collect();
        if servers.is_empty() {
            self.record(&caller, &prepared, issue, 404, Tokens::None);
            return Ok(refuse(
                StatusCode::NOT_FOUND,
                "no model server of the pool takes this model",
            ));
        }
        if rest == "models" && parts.method == Method::GET && pool.routes_by_model() {
            let resp = self.models_of(&caller.pool, &servers, &parts.headers).await;
            self.record(
                &caller,
                &prepared,
                issue,
                resp.status().as_u16(),
                Tokens::None,
            );
            return Ok(resp);
        }
        let body = prepared.body.clone().map(Bytes::from).unwrap_or(body);
        // From here, once the model is known. A body that never arrives is
        // not recorded either: it reached no model.
        let open = self.live.open(
            &caller.name,
            caller.project.as_deref(),
            &caller.pool,
            prepared.model.as_deref(),
        );

        let query = parts
            .uri
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        let mut answer = None;
        let last = servers.len() - 1;
        for (i, server) in servers.iter().enumerate() {
            // Nothing has reached a model yet, and nothing goes on without
            // the server's key.
            let Ok(bearer) = bearer(server) else {
                unsendable(&caller.pool, server);
                self.record(&caller, &prepared, issue, 502, Tokens::None);
                return Ok(refuse(
                    StatusCode::BAD_GATEWAY,
                    "the model server's token cannot be sent",
                ));
            };
            let uri = format!("{}/{rest}{query}", server.url);
            let mut out = Request::builder().method(parts.method.clone()).uri(&uri);
            let headers = out.headers_mut().expect("a new request");
            copy_headers(&parts.headers, headers);
            // The usage is read from the answer, so it must not be packed.
            headers.remove(header::ACCEPT_ENCODING);
            headers.remove(header::AUTHORIZATION);
            // The record's, not the model's.
            headers.remove(ISSUE_HEADER);
            // The body may have been rewritten; hyper sets the length.
            headers.remove(header::CONTENT_LENGTH);
            if let Some(v) = bearer {
                headers.insert(header::AUTHORIZATION, v);
            }
            let out = match out.body(Full::new(body.clone())) {
                Ok(r) => r,
                Err(_) => {
                    return Ok(refuse(
                        StatusCode::BAD_REQUEST,
                        "cannot forward this request",
                    ));
                }
            };
            let waiting = Waiting {
                gateway: &self,
                caller: &caller,
                prepared: &prepared,
                issue,
            };
            let result = match tokio::time::timeout(HEAD, self.client_of(server).request(out)).await
            {
                Ok(result) => {
                    waiting.answered();
                    result
                }
                // No head within `HEAD`: a 502, and the request's one record.
                // No next server is tried: the request may have been served,
                // so trying again would run it twice, as for `Err(_)` below.
                // Only the head is bounded; once it has come the body streams
                // as long as it likes.
                Err(_) => {
                    waiting.answered();
                    self.record(&caller, &prepared, issue, 502, Tokens::None);
                    return Ok(refuse(
                        StatusCode::BAD_GATEWAY,
                        "the model server did not answer in time",
                    ));
                }
            };
            match result {
                // A proxy in front of a server that is down: the request
                // never reached a model, so the next server may serve it.
                // Busy answers (429, 503) and a timeout (504), which may
                // have run, are passed through as they are.
                Ok(resp) if resp.status() == StatusCode::BAD_GATEWAY && i < last => continue,
                Ok(resp) => {
                    answer = Some(resp);
                    break;
                }
                // Not reached within `CONNECT`: the request never left, so the
                // next server may serve it.
                Err(e) if e.is_connect() => continue,
                // It may have been served. Trying again would run it twice.
                Err(_) => {
                    self.record(&caller, &prepared, issue, 502, Tokens::None);
                    return Ok(refuse(
                        StatusCode::BAD_GATEWAY,
                        "the model server's answer broke off",
                    ));
                }
            }
        }
        let Some(resp) = answer else {
            self.record(&caller, &prepared, issue, 502, Tokens::None);
            return Ok(refuse(
                StatusCode::BAD_GATEWAY,
                "no model server of the pool could be reached",
            ));
        };

        let (rparts, rbody) = resp.into_parts();
        let mut builder = Response::builder().status(rparts.status);
        copy_headers(
            &rparts.headers,
            builder.headers_mut().expect("a new response"),
        );
        let events = rparts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/event-stream"));
        let body: Out = Metered {
            inner: rbody,
            events: events.then(Events::default),
            strip_usage: prepared.strip_usage,
            answer: Vec::new(),
            too_big: false,
            broke: false,
            usage: None,
            finished: false,
            record: Some(Record {
                time: chrono::Utc::now(),
                caller: caller.name.clone(),
                project: caller.project.clone(),
                issue,
                pool: caller.pool.clone(),
                model: prepared.model.clone(),
                status: rparts.status.as_u16(),
                stream: prepared.stream,
                tokens: Tokens::None,
                ended: None,
            }),
            records: self.records.clone(),
            open,
        }
        .boxed();
        Ok(builder.body(body).expect("parts from a response"))
    }

    /// `GET models` of a pool whose servers name their models: each
    /// server's list, cut to the models it takes, the first server's entry
    /// for a model offered twice. A server that does not answer, or answers
    /// with no list, adds nothing; with none answering, 502.
    async fn models_of(
        &self,
        pool: &str,
        servers: &[&crate::config::Server],
        headers: &HeaderMap,
    ) -> Response<Out> {
        let mut data: Vec<serde_json::Value> = Vec::new();
        let mut answered = false;
        for server in servers {
            // A server whose key cannot be sent is not asked, as one that
            // does not answer.
            let Ok(bearer) = bearer(server) else {
                unsendable(pool, server);
                continue;
            };
            let mut out = Request::builder()
                .method(Method::GET)
                .uri(format!("{}/models", server.url));
            let h = out.headers_mut().expect("a new request");
            copy_headers(headers, h);
            h.remove(header::ACCEPT_ENCODING);
            h.remove(header::AUTHORIZATION);
            h.remove(ISSUE_HEADER);
            h.remove(header::CONTENT_LENGTH);
            if let Some(v) = bearer {
                h.insert(header::AUTHORIZATION, v);
            }
            let Ok(out) = out.body(Full::new(Bytes::new())) else {
                continue;
            };
            let Ok(Ok(resp)) =
                tokio::time::timeout(HEAD, self.client_of(server).request(out)).await
            else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let body = match tokio::time::timeout(
                HEAD,
                Limited::new(resp.into_body(), USAGE_READ_MAX).collect(),
            )
            .await
            {
                Ok(Ok(b)) => b.to_bytes(),
                _ => continue,
            };
            let Ok(list) = serde_json::from_slice::<serde_json::Value>(&body) else {
                continue;
            };
            let Some(entries) = list.get("data").and_then(|d| d.as_array()) else {
                continue;
            };
            answered = true;
            for e in entries {
                let Some(id) = e.get("id").and_then(|i| i.as_str()) else {
                    continue;
                };
                let seen = data
                    .iter()
                    .any(|d| d.get("id").and_then(|i| i.as_str()) == Some(id));
                if server.serves(Some(id)) && !seen {
                    data.push(e.clone());
                }
            }
        }
        if !answered {
            return refuse(
                StatusCode::BAD_GATEWAY,
                "no model server of the pool could be reached",
            );
        }
        let body = serde_json::json!({"object": "list", "data": data}).to_string();
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .body(
                Full::new(Bytes::from(body))
                    .map_err(|never| match never {})
                    .boxed(),
            )
            .expect("a valid response")
    }

    fn record(
        &self,
        caller: &Caller,
        p: &usage::Prepared,
        issue: Option<u64>,
        status: u16,
        tokens: Tokens,
    ) {
        let _ = self.records.send(Record {
            time: chrono::Utc::now(),
            caller: caller.name.clone(),
            project: caller.project.clone(),
            issue,
            pool: caller.pool.clone(),
            model: p.model.clone(),
            status,
            stream: p.stream,
            tokens,
            ended: None,
        });
    }
}

/// A wait for a server's answer. hyper drops the wait when the caller hangs up,
/// and nothing after it runs, so the record is sent from here. The request may
/// have reached a model, so its usage is unknown, not absent.
struct Waiting<'a> {
    gateway: &'a Gateway,
    caller: &'a Caller,
    prepared: &'a usage::Prepared,
    issue: Option<u64>,
}

impl Waiting<'_> {
    /// The wait ended with the caller still there, and its record is sent
    /// elsewhere. It holds only references, so nothing is leaked.
    fn answered(self) {
        std::mem::forget(self);
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.gateway.record(
            self.caller,
            self.prepared,
            self.issue,
            CALLER_GONE,
            Tokens::unknown(Unread::Gone),
        );
    }
}

/// `/<pool>/v1/<rest>` into the pool and the rest.
fn split(path: &str) -> Option<(&str, &str)> {
    let path = path.strip_prefix('/')?;
    let (pool, rest) = path.split_once('/')?;
    let rest = rest.strip_prefix("v1/")?;
    (!pool.is_empty() && !rest.is_empty()).then_some((pool, rest))
}

/// The issue number in `x-tehas-issue`, when it is one: 1 to 20 ASCII digits,
/// with a leading zero only for `0` itself, which is what `u64` prints. tehas
/// prints a number, so anything else records nothing and a stray header
/// cannot become a row for a ticket that is not one.
///
/// The bytes are checked rather than the text alone: hyper lets a folded
/// header through, so the value can hold a line break and a space, which a
/// number never does. The check is made on the bytes and not on the text,
/// since a value that is not UTF-8 would not read as a number anyway.
fn issue_of(headers: &HeaderMap) -> Option<u64> {
    let bytes = headers.get(ISSUE_HEADER)?.as_bytes();
    if bytes.is_empty()
        || bytes.len() > ISSUE_DIGITS_MAX
        || (bytes.len() > 1 && bytes[0] == b'0')
        || !bytes.iter().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    // Whole digits, so it reads as a number.
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn copy_headers(from: &HeaderMap, to: &mut HeaderMap) {
    for (name, value) in from {
        if name == header::HOST || settings::HOP.contains(&name.as_str()) {
            continue;
        }
        to.append(name.clone(), value.clone());
    }
}

/// The `Authorization` that carries `server`'s token, marked sensitive so a
/// printed request or header map does not show it and HTTP/2 does not
/// index it. `Err` when the token cannot be a header value: the call is
/// then not sent, never sent without the key. The settings refuse such a
/// token, so this is the second line.
fn bearer(server: &Server) -> Result<Option<HeaderValue>, ()> {
    let Some(token) = &server.token else {
        return Ok(None);
    };
    let mut v = HeaderValue::from_str(&format!("Bearer {}", token.expose())).map_err(|_| ())?;
    v.set_sensitive(true);
    Ok(Some(v))
}

/// Says that `server`'s token cannot be sent, by its URL alone.
fn unsendable(pool: &str, server: &Server) {
    eprintln!(
        "pool {pool}: server {}: its token cannot be a header value, so it is sent nothing",
        server.url
    );
}

/// The gateway's own answers, in the shape model servers use.
fn refuse(status: StatusCode, message: &str) -> Response<Out> {
    let body = serde_json::json!({"error": {"message": message, "type": "gateway"}}).to_string();
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(
            Full::new(Bytes::from(body))
                .map_err(|never| match never {})
                .boxed(),
        )
        .expect("a valid response")
}

/// The answer's body on its way to the caller, read on the side for its
/// usage. Bytes pass unchanged and as they come, except the usage chunk the
/// gateway itself asked for. The record is sent when the body ends or is
/// dropped.
struct Metered {
    inner: Incoming,
    /// Some for a stream of events.
    events: Option<Events>,
    strip_usage: bool,
    /// A JSON answer, kept up to `USAGE_READ_MAX`.
    answer: Vec<u8>,
    /// The answer passed its read bound, `USAGE_READ_MAX` for a JSON one
    /// or `EVENT_READ_MAX` for a stream: it was not all kept, so it is
    /// never read for usage, and the record says `Unread::TooBig`.
    too_big: bool,
    /// The server's body ended with an error.
    broke: bool,
    usage: Option<Usage>,
    finished: bool,
    record: Option<Record>,
    records: mpsc::UnboundedSender<Record>,
    /// Let go with the body, when the record is sent.
    open: Open,
}

impl Metered {
    fn pass(&mut self, data: Bytes) -> Bytes {
        let Some(events) = &mut self.events else {
            if self.too_big {
                return data;
            }
            if self.answer.len() + data.len() <= USAGE_READ_MAX {
                self.answer.extend_from_slice(&data);
            } else {
                self.too_big = true;
                self.answer = Vec::new();
            }
            return data;
        };
        if events.too_big() {
            // Past the event bound: the answer goes to the caller untouched
            // and its usage is not read, as a JSON answer past
            // `USAGE_READ_MAX` is not. A usage read before the bound is a
            // part of an answer not all read: not trusted.
            self.too_big = true;
            self.usage = None;
            return data;
        }
        let mut out = Vec::with_capacity(data.len());
        for piece in events.push_pieces(&data) {
            match piece {
                usage::Piece::Whole(event) => {
                    let json = usage::event_json(&event);
                    if let Some(u) = json.as_ref().and_then(usage::usage_of) {
                        self.usage = Some(u);
                    }
                    if self.strip_usage && json.as_ref().is_some_and(usage::is_usage_only) {
                        continue;
                    }
                    out.extend_from_slice(&event);
                }
                usage::Piece::Flushed(bytes) => {
                    // The flush of the unfinished event: bytes, not an
                    // event, out as they are. Only it escapes the reading
                    // and the strip: a stream that ends at the bound
                    // leaves no later call to say so. A usage read before
                    // the bound is a part of an answer not all read: not
                    // trusted.
                    self.too_big = true;
                    self.usage = None;
                    out.extend_from_slice(&bytes);
                }
            }
        }
        Bytes::from(out)
    }

    fn end(&mut self) -> Bytes {
        self.finished = true;
        match &mut self.events {
            Some(events) => Bytes::from(events.rest()),
            None => Bytes::new(),
        }
    }

    /// The usage of a JSON answer. Read when the body is dropped, because
    /// hyper stops asking for more once it has an answer's full length.
    fn read_answer(&mut self) {
        if self.events.is_none()
            && self.usage.is_none()
            && !self.too_big
            && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&self.answer)
        {
            self.usage = usage::usage_of(&v);
        }
    }

    /// Why no usage was read, for an answer that should have had it.
    fn unread(&self) -> Unread {
        if self.too_big {
            Unread::TooBig
        } else if self.broke {
            Unread::Broken
        } else if self.finished || self.inner.is_end_stream() {
            // hyper stops asking once it has a JSON answer's full length, so
            // a whole answer may never have been polled to its end.
            Unread::NoUsage
        } else {
            Unread::Gone
        }
    }
}

impl Body for Metered {
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, hyper::Error>>> {
        loop {
            match Pin::new(&mut self.inner).poll_frame(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Some(Ok(frame))) => match frame.into_data() {
                    Ok(data) => {
                        let out = self.pass(data);
                        // An event not yet whole, or the stripped chunk.
                        if out.is_empty() {
                            continue;
                        }
                        return Poll::Ready(Some(Ok(Frame::data(out))));
                    }
                    Err(frame) => return Poll::Ready(Some(Ok(frame))),
                },
                Poll::Ready(Some(Err(e))) => {
                    self.broke = true;
                    return Poll::Ready(Some(Err(e)));
                }
                Poll::Ready(None) => {
                    if self.finished {
                        return Poll::Ready(None);
                    }
                    let rest = self.end();
                    if rest.is_empty() {
                        return Poll::Ready(None);
                    }
                    return Poll::Ready(Some(Ok(Frame::data(rest))));
                }
            }
        }
    }
}

impl Drop for Metered {
    fn drop(&mut self) {
        self.read_answer();
        let Some(mut record) = self.record.take() else {
            return;
        };
        let ended = chrono::Utc::now();
        record.ended = Some(ended);
        // Output only: the input is mostly the same context sent again and
        // read from the cache, which would bury what the model made.
        if let Some(u) = self.usage {
            self.open.spent(record.time, ended, u.output);
        }
        let ok = (200..300).contains(&record.status);
        record.tokens = match self.usage {
            Some(u) => Tokens::Counted(u),
            None if ok => Tokens::unknown(self.unread()),
            None => Tokens::None,
        };
        eprintln!(
            "{} {} {} {} {:?}",
            record.caller,
            record.pool,
            record.model.as_deref().unwrap_or("-"),
            record.status,
            record.tokens
        );
        let _ = self.records.send(record);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(token: Option<&str>) -> Server {
        Server {
            url: "https://llm.example/v1".into(),
            token: token.map(crate::config::Secret::new),
            models: None,
        }
    }

    /// The key never prints, and a token that cannot be a header is an
    /// error, not a call with no key (IND-G10 A9). Sensitivity is not on
    /// the wire over HTTP/1, so it is asked here.
    #[test]
    fn the_servers_key_is_sensitive_and_a_bad_one_is_an_error() {
        let v = bearer(&server(Some("the-pool-token"))).unwrap().unwrap();
        assert!(v.is_sensitive());
        assert_eq!(v, "Bearer the-pool-token");
        assert!(!format!("{v:?}").contains("the-pool-token"));
        assert_eq!(bearer(&server(None)), Ok(None));
        assert!(bearer(&server(Some("a\nb"))).is_err());
        assert!(bearer(&server(Some("a\u{7f}b"))).is_err());
    }

    /// The bytes of a chunk that carries only usage.
    fn usage_event(id: &str) -> Vec<u8> {
        format!(
            "data: {{\"id\":\"{id}\",\"choices\":[],\"usage\":\
             {{\"prompt_tokens\":7,\"completion_tokens\":3}}}}\n\n"
        )
        .into_bytes()
    }

    /// `Incoming` for a body that is never polled: hyper's client takes a
    /// bare answer head over a pipe, and the test feeds `pass` directly.
    fn open_incoming() -> Incoming {
        let (client_io, server_io) = tokio::io::duplex(4096);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        rt.block_on(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut server = server_io;
            // The answer is written only once the request has arrived: a
            // response read before its request is an UnexpectedMessage.
            tokio::spawn(async move {
                let mut seen = Vec::new();
                loop {
                    let mut buf = [0u8; 512];
                    let n = server.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    seen.extend_from_slice(&buf[..n]);
                    if seen.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let _ = server
                    .write_all(
                        b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
                          transfer-encoding: chunked\r\n\r\n",
                    )
                    .await;
            });
            let (mut conn, connection) =
                hyper::client::conn::http1::handshake(TokioIo::new(client_io))
                    .await
                    .expect("the handshake");
            // The connection task drives the reads that answer the request.
            tokio::spawn(async move {
                let _ = connection.await;
            });
            let req = Request::builder()
                .method(Method::POST)
                .uri("/v1/chat/completions")
                .body(Full::new(Bytes::new()))
                .expect("a request");
            conn.send_request(req)
                .await
                .expect("the answer head")
                .into_body()
        })
    }

    /// A stream body that records on drop, as the proxy makes it.
    fn metered(strip_usage: bool) -> (Metered, mpsc::UnboundedReceiver<Record>) {
        let (records, received) = mpsc::unbounded_channel();
        let m = Metered {
            inner: open_incoming(),
            events: Some(Events::default()),
            strip_usage,
            answer: Vec::new(),
            too_big: false,
            broke: false,
            usage: None,
            finished: false,
            record: Some(Record {
                time: chrono::Utc::now(),
                caller: "tester".into(),
                project: None,
                issue: None,
                pool: "pool".into(),
                model: None,
                status: 200,
                stream: true,
                tokens: Tokens::None,
                ended: None,
            }),
            records,
            open: InFlight::default().open("tester", None, "pool", None),
        };
        (m, received)
    }

    /// The usage chunk the gateway asked for must not reach the caller even
    /// when its whole event shares the read call whose bytes cross
    /// `EVENT_READ_MAX` (issue #2206): the flush is the unfinished bytes,
    /// and only the flush escapes the strip.
    #[test]
    fn the_usage_chunk_strips_when_the_call_crosses_the_event_bound() {
        let (mut m, mut received) = metered(true);
        let mut v = usage_event("cross");
        let flush = vec![b'x'; usage::EVENT_READ_MAX + 1];
        v.extend_from_slice(&flush);
        let out = m.pass(Bytes::from(v));
        assert_eq!(
            &out[..],
            &flush[..],
            "the whole events of a crossing call strip and read as usual, \
             and only the flush of the unfinished event passes as it is"
        );
        drop(m);
        let rec = received.try_recv().expect("the record on drop");
        assert_eq!(rec.tokens, Tokens::unknown(Unread::TooBig));
    }

    /// The bytes of a call after the one that crossed the bound pass
    /// through untouched, and the answer stays unmetered even when such a
    /// call holds a usage event.
    #[test]
    fn the_call_after_the_bound_passes_through_unmetered() {
        let (mut m, mut received) = metered(true);
        let raw = vec![b'y'; usage::EVENT_READ_MAX + 1];
        let out = m.pass(Bytes::from(raw.clone()));
        assert_eq!(&out[..], &raw[..]);
        let later = usage_event("later");
        let out = m.pass(Bytes::from(later.clone()));
        assert_eq!(&out[..], &later[..], "the call after the bound");
        drop(m);
        let rec = received.try_recv().expect("the record on drop");
        assert_eq!(rec.tokens, Tokens::unknown(Unread::TooBig));
    }

    /// The bound is strict: an unfinished event of exactly
    /// `EVENT_READ_MAX` bytes is buffered, not flushed, and the same event
    /// completed in the next call strips and meters as any whole one.
    /// A `>` to `>=` edit in `push_pieces` would flush these bytes to the
    /// caller here and say too big, and both asserts below would fail.
    #[test]
    fn the_unfinished_event_of_exactly_the_bound_waits_and_strips_when_whole() {
        let (mut m, mut received) = metered(true);
        let head = b"data: {\"id\":\"";
        let tail = b"\",\"choices\":[],\"usage\":\
                     {\"prompt_tokens\":5,\"completion_tokens\":6}}\n\n";
        let mut full = head.to_vec();
        full.extend_from_slice(&vec![b'a'; usage::EVENT_READ_MAX + 64]);
        full.extend_from_slice(tail);
        let cut = usage::EVENT_READ_MAX;
        let out = m.pass(Bytes::from(full[..cut].to_vec()));
        assert!(
            out.is_empty(),
            "the unfinished event of exactly EVENT_READ_MAX bytes stays \
             buffered: no flush escapes it and its usage is not yet lost"
        );
        let out = m.pass(Bytes::from(full[cut..].to_vec()));
        assert!(
            out.is_empty(),
            "the same event, whole in the next call, strips and is read \
             as any other usage event"
        );
        drop(m);
        let rec = received.try_recv().expect("the record on drop");
        assert_eq!(
            rec.tokens,
            Tokens::Counted(Usage {
                input: 5,
                output: 6,
                cached: None
            }),
            "the waited event meters as the server said"
        );
    }

    /// Two usage chunks share one stream: the caller receives neither, and
    /// the meter keeps the last usage the server reported.
    #[test]
    fn two_usage_chunks_strip_and_the_last_one_meters() {
        let (mut m, mut received) = metered(true);
        let first = b"data: {\"id\":\"first\",\"choices\":[],\"usage\":\
                       {\"prompt_tokens\":1,\"completion_tokens\":2}}\n\n";
        let second = b"data: {\"id\":\"second\",\"choices\":[],\"usage\":\
                       {\"prompt_tokens\":3,\"completion_tokens\":4}}\n\n";
        let mut v = first.to_vec();
        v.extend_from_slice(second);
        let out = m.pass(Bytes::from(v));
        assert!(
            out.is_empty(),
            "the caller receives neither usage chunk of the stream"
        );
        drop(m);
        let rec = received.try_recv().expect("the record on drop");
        assert_eq!(
            rec.tokens,
            Tokens::Counted(Usage {
                input: 3,
                output: 4,
                cached: None
            }),
            "the meter keeps the last usage the server reported"
        );
    }

    /// A usage chunk in a crossing call beside another one: both whole
    /// events strip, only the flush passes, and the flush keeps its
    /// `too_big` semantics whatever was read whole before it.
    #[test]
    fn usage_chunks_strip_inside_a_crossing_call_and_the_flush_keeps_too_big() {
        let (mut m, mut received) = metered(true);
        let first = b"data: {\"id\":\"first\",\"choices\":[],\"usage\":\
                       {\"prompt_tokens\":1,\"completion_tokens\":2}}\n\n";
        let second = usage_event("second");
        let flush = vec![b'x'; usage::EVENT_READ_MAX + 1];
        let mut v = first.to_vec();
        v.extend_from_slice(&second);
        v.extend_from_slice(&flush);
        let out = m.pass(Bytes::from(v));
        assert_eq!(
            &out[..],
            &flush[..],
            "both whole events of the crossing call strip, and only the \
             flush of the unfinished event passes as it is"
        );
        drop(m);
        let rec = received.try_recv().expect("the record on drop");
        assert_eq!(
            rec.tokens,
            Tokens::unknown(Unread::TooBig),
            "the flush says too big whatever whole events were read first"
        );
    }
}
