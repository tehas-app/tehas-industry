//! The relay loop, on the table's own call shape (#2091). The handler
//! reads a request into one [`Call`] and asks [`run`]: the loop sends
//! that call to the pool's servers, one after the other, and the
//! answer's body is read on the side for its usage. The checks that
//! answer before a model is known stay in the handler.

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body::{Body, Frame};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::config::{Caller, Server};
use crate::live::Open;
use crate::records::{Record, Tokens, Unread};
use crate::usage::{self, Events};

use super::{
    CALLER_GONE, Gateway, HEAD, Out, USAGE_READ_MAX, WHOLE, bearer, copy_headers, refuse,
    unsendable, upstream_headers,
};

/// One call to relay, read out of the request by the handler, the one
/// place that knows what a call is made of: the servers that take the
/// model, the caller and its record's parts, and the wire parts of the
/// request the relay sends on.
pub(crate) struct Call<'a> {
    pub servers: &'a [&'a Server],
    pub caller: &'a Caller,
    pub prepared: &'a usage::Prepared,
    pub issue: Option<u64>,
    pub method: Method,
    pub rest: &'a str,
    pub query: String,
    pub headers: HeaderMap,
    pub body: Bytes,
}

/// How long a call waits for its answer's head: `WHOLE` for a model's turn
/// asked for without a stream, `HEAD` for every other. The turns are the
/// paths on which a model writes text, where a caller may ask for a stream.
fn head_bound(method: &Method, rest: &str, prepared: &usage::Prepared) -> Duration {
    let turn = matches!(
        rest.strip_suffix('/').unwrap_or(rest),
        "chat/completions" | "completions" | "responses" | "messages"
    );
    if turn && *method == Method::POST && prepared.whole {
        WHOLE
    } else {
        HEAD
    }
}

/// The loop: each server in turn, until one answers or none is
/// reached. Answers that may have run are never tried twice.
pub(crate) async fn run(gw: &Gateway, call: &Call<'_>) -> Response<Out> {
    // From here, once the model is known. A body that never arrives is
    // not recorded either: it reached no model.
    let open = gw.live.open(
        &call.caller.name,
        call.caller.project.as_deref(),
        &call.caller.pool,
        call.prepared.model.as_deref(),
    );
    let rest = call.rest;
    let query = call.query.as_str();
    // One end for every server together. It may fall while a later one is still
    // being connected to: the record says `unknown` then too, though no model
    // was asked.
    let end = Instant::now() + head_bound(&call.method, rest, call.prepared);
    let mut answer = None;
    let last = call.servers.len() - 1;
    for (i, server) in call.servers.iter().enumerate() {
        // Nothing has reached a model yet, and nothing goes on without
        // the server's key.
        let Ok(bearer) = bearer(server) else {
            unsendable(&call.caller.pool, server);
            gw.record(call.caller, call.prepared, call.issue, 502, Tokens::None);
            return refuse(
                StatusCode::BAD_GATEWAY,
                "the model server's token cannot be sent",
            );
        };
        let uri = format!("{}/{rest}{query}", server.url);
        let mut out = Request::builder().method(call.method.clone()).uri(&uri);
        // A URL the builder refuses, which `Config::parse` admits
        // none of: the 400 the body arm below gives, not a panic.
        let Some(headers) = out.headers_mut() else {
            gw.record(call.caller, call.prepared, call.issue, 400, Tokens::None);
            return refuse(StatusCode::BAD_REQUEST, "cannot forward this request");
        };
        upstream_headers(&call.headers, headers, bearer);
        let out = match out.body(Full::new(call.body.clone())) {
            Ok(r) => r,
            Err(_) => {
                gw.record(call.caller, call.prepared, call.issue, 400, Tokens::None);
                return refuse(StatusCode::BAD_REQUEST, "cannot forward this request");
            }
        };
        let waiting = Waiting {
            gateway: gw,
            caller: call.caller,
            prepared: call.prepared,
            issue: call.issue,
        };
        let result = match tokio::time::timeout_at(end, gw.client_of(server).request(out)).await {
            Ok(result) => {
                waiting.answered();
                result
            }
            // No head by the end: a 502, and the request's one record,
            // its usage unknown, as the model may have done the whole turn.
            // No next server is tried: the request may have been served,
            // so trying again would run it twice, as for `Err(_)` below.
            // Only the head is bounded; once it has come the body streams
            // as long as it likes. The caller's client is told not to try
            // again: each try would wait as long and count against a budget.
            Err(_) => {
                waiting.answered();
                let unknown = Tokens::Unknown { reason: None };
                gw.record(call.caller, call.prepared, call.issue, 502, unknown);
                let mut late = refuse(
                    StatusCode::BAD_GATEWAY,
                    "the model server did not answer in time",
                );
                let no = HeaderValue::from_static("false");
                late.headers_mut().insert("x-should-retry", no);
                return late;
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
                gw.record(call.caller, call.prepared, call.issue, 502, Tokens::None);
                return refuse(
                    StatusCode::BAD_GATEWAY,
                    "the model server's answer broke off",
                );
            }
        }
    }
    let Some(resp) = answer else {
        gw.record(call.caller, call.prepared, call.issue, 502, Tokens::None);
        return refuse(
            StatusCode::BAD_GATEWAY,
            "no model server of the pool could be reached",
        );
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
    let body: Out = Out::new(Metered {
        inner: rbody,
        events: events.then(Events::default),
        strip_usage: call.prepared.strip_usage,
        answer: Vec::new(),
        too_big: false,
        broke: false,
        usage: None,
        finished: false,
        record: Some(Record {
            time: chrono::Utc::now(),
            caller: call.caller.name.clone(),
            project: call.caller.project.clone(),
            issue: call.issue,
            pool: call.caller.pool.clone(),
            model: call.prepared.model.clone(),
            status: rparts.status.as_u16(),
            stream: call.prepared.stream,
            tokens: Tokens::None,
            ended: None,
        }),
        records: gw.records.clone(),
        open,
    });
    builder.body(body).expect("parts from a response")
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
    usage: Option<usage::Usage>,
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
    use hyper_util::rt::TokioIo;

    use super::*;
    use crate::live::InFlight;
    use crate::usage::Usage;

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

    /// What a call asks for says how long its answer's head may take.
    #[test]
    fn only_a_turn_without_a_stream_has_the_long_bound_on_its_head() {
        let whole = r#"{"model":"m"}"#;
        let bound = |method, rest, body: &str| {
            head_bound(&method, rest, &usage::prepare(body.as_bytes())).as_secs()
        };
        for rest in [
            "chat/completions",
            "chat/completions/",
            "completions",
            "responses",
            "messages",
        ] {
            for body in [whole, "{}", r#"{"model":"m","stream":false}"#] {
                assert_eq!(bound(Method::POST, rest, body), 1740, "{rest} {body}");
            }
            for body in [
                r#"{"model":"m","stream":true}"#,
                r#"{"stream":true,"stream_options":{"include_usage":true}}"#,
                "not JSON",
                "[]",
                "",
            ] {
                assert_eq!(bound(Method::POST, rest, body), 110, "{rest} {body}");
            }
            assert_eq!(bound(Method::GET, rest, whole), 110, "GET {rest}");
        }
        for rest in ["embeddings", "models", "rerank", "chat", "x/completions"] {
            assert_eq!(bound(Method::POST, rest, whole), 110, "{rest}");
        }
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
