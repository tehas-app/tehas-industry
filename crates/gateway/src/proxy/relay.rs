//! The relay loop, on the table's own call shape (#2091). The handler
//! reads a request into one [`Call`] and asks [`run`]: the loop sends
//! that call to the pool's servers, one after the other, and the
//! answer's body is read on the side for its usage. The checks that
//! answer before a model is known stay in the handler.

use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body::{Body, Frame};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap};
use hyper::{Method, Request, Response, StatusCode};
use tokio::sync::mpsc;

use crate::config::{Caller, Server};
use crate::live::Open;
use crate::records::{Record, Tokens, Unread};
use crate::usage::{self, Events};

use super::{
    CALLER_GONE, Gateway, HEAD, Out, USAGE_READ_MAX, bearer, copy_headers, refuse, unsendable,
    upstream_headers,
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
        let result = match tokio::time::timeout(HEAD, gw.client_of(server).request(out)).await {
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
                gw.record(call.caller, call.prepared, call.issue, 502, Tokens::None);
                return refuse(
                    StatusCode::BAD_GATEWAY,
                    "the model server did not answer in time",
                );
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
        for event in events.push(&data) {
            if events.too_big() {
                // The flush of the unfinished event: bytes, not an event.
                // The call that crosses the bound says so itself: a stream
                // that ends here leaves no later call to set it.
                self.too_big = true;
                self.usage = None;
                out.extend_from_slice(&event);
                continue;
            }
            let json = usage::event_json(&event);
            if let Some(u) = json.as_ref().and_then(usage::usage_of) {
                self.usage = Some(u);
            }
            if self.strip_usage && json.as_ref().is_some_and(usage::is_usage_only) {
                continue;
            }
            out.extend_from_slice(&event);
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
