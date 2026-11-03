//! A fake GitHub API on 127.0.0.1: the installation token, the GraphQL
//! issues query and the GraphQL closed issues query, the REST list of
//! `tehas:next` and the label writes, which it records in the order they came.

#![allow(dead_code)]

use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, header};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

pub const TOKEN: &str = "ghs_faketoken";

/// What the fake answers.
#[derive(Clone)]
pub struct Script {
    /// The `expires_at` of each token it mints.
    pub expires_at: String,
    /// The GraphQL answers to the queue's issues query, one per page, in
    /// order.
    pub pages: Vec<Value>,
    /// The GraphQL answers to the achievements' closed issues query, one per
    /// page, in order. Kept apart from `pages`: the two queries are read on
    /// their own and a test asks for one of them.
    pub closed: Vec<Value>,
    /// Answer a closed issues query with this status instead of 200. An
    /// answer that is not 200 is a failed read whatever its body holds.
    pub closed_status: Option<u16>,
    /// The issues the REST list of `tehas:next` gives.
    pub next: Vec<u64>,
    /// Answer every closed issues request with the script's first page and a
    /// cursor of the fake's own making (`mark` under the count of pages handed
    /// out), so a read is walked page by page over cursors it has never seen.
    /// For driving a read past its ceiling on pages: a proxy replaying one
    /// answer, a GitHub edge with a stale payload.
    pub closed_fresh_cursor: Option<String>,
    /// How many fresh cursors this script has handed out, so no two are alike.
    pub fresh_issued: Arc<AtomicUsize>,
}

impl Default for Script {
    fn default() -> Script {
        Script {
            expires_at: "2099-01-01T00:00:00Z".into(),
            pages: Vec::new(),
            closed: Vec::new(),
            closed_status: None,
            next: Vec::new(),
            closed_fresh_cursor: None,
            fresh_issued: Arc::new(AtomicUsize::new(0)),
        }
    }
}

#[derive(Default)]
pub struct Record {
    pub mints: u32,
    /// Label writes, as ("add" | "remove", issue).
    pub writes: Vec<(String, u64)>,
    /// Every request's method and path, query included.
    pub requests: Vec<String>,
    /// Every GraphQL request body of the queue's issues query.
    pub graphql: Vec<Value>,
    /// Every GraphQL request body of the closed issues query.
    pub closed: Vec<Value>,
}

pub struct Fake {
    pub url: String,
    pub record: Arc<Mutex<Record>>,
    script: Arc<Mutex<Script>>,
}

impl Fake {
    /// Answer from now on with `script`, as GitHub does when a repository's
    /// issues change between two passes of the read.
    pub fn set(&self, script: Script) {
        *self.script.lock().unwrap() = script;
    }

    pub fn mints(&self) -> u32 {
        self.record.lock().unwrap().mints
    }

    pub fn writes(&self) -> Vec<(String, u64)> {
        self.record.lock().unwrap().writes.clone()
    }

    pub fn requests(&self) -> Vec<String> {
        self.record.lock().unwrap().requests.clone()
    }

    pub fn graphql(&self) -> Vec<Value> {
        self.record.lock().unwrap().graphql.clone()
    }

    pub fn closed_queries(&self) -> Vec<Value> {
        self.record.lock().unwrap().closed.clone()
    }

    /// The HTTP status to answer a closed issues query with, instead of 200.
    /// For a read's answer that is not an answer: a proxy's page, a rate
    /// limit, a repository that is not there.
    pub fn closed_status(&self, status: u16) {
        let script = self.script.lock().unwrap().clone();
        *self.script.lock().unwrap() = Script {
            closed_status: Some(status),
            ..script
        };
    }

    /// Hand every closed issues request the script's first page and a cursor of
    /// the fake's own: a read that must keep paging over cursors it has not seen.
    pub fn closed_fresh_cursor(&self, prefix: &str) {
        let script = self.script.lock().unwrap().clone();
        *self.script.lock().unwrap() = Script {
            closed_fresh_cursor: Some(prefix.to_owned()),
            fresh_issued: Arc::clone(&script.fresh_issued),
            ..script
        };
    }
}

pub fn start(script: Script) -> Fake {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let record = Arc::new(Mutex::new(Record::default()));
    let shared = record.clone();
    let script = Arc::new(Mutex::new(script));
    let answers = Arc::clone(&script);
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let script = answers.clone();
                let record = shared.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let script = script.lock().unwrap().clone();
                        let record = record.clone();
                        async move { Ok::<_, Infallible>(answer(&script, &record, req).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
    });
    Fake {
        url: format!("http://127.0.0.1:{port}"),
        record,
        script,
    }
}

async fn answer(
    script: &Script,
    record: &Mutex<Record>,
    req: Request<Incoming>,
) -> Response<Full<Bytes>> {
    let method = req.method().clone();
    let path = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let has_agent = req.headers().contains_key(header::USER_AGENT);
    let bytes = req.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    record
        .lock()
        .unwrap()
        .requests
        .push(format!("{method} {path}"));
    // GitHub refuses a request without a user agent.
    if !has_agent {
        return reply(403, json!({"message": "no user agent"}));
    }

    if method == Method::POST
        && path.starts_with("/app/installations/")
        && path.ends_with("/access_tokens")
    {
        // A JWT is three base64url parts; its header always starts eyJ.
        if !auth.starts_with("Bearer eyJ") || auth.matches('.').count() != 2 {
            return reply(
                401,
                json!({"message": "A JSON web token could not be decoded"}),
            );
        }
        record.lock().unwrap().mints += 1;
        return reply(
            201,
            json!({"token": TOKEN, "expires_at": script.expires_at}),
        );
    }
    if auth != format!("Bearer {TOKEN}") {
        return reply(401, json!({"message": "Bad credentials"}));
    }
    if method == Method::POST && path == "/graphql" {
        // The two queries are answered apart, each from its own pages.
        let query = body["query"].as_str().unwrap_or("");
        if query.contains("closedSince") {
            record.lock().unwrap().closed.push(body.clone());
            if let Some(status) = script.closed_status {
                return reply(
                    status,
                    json!({"documentation_url": "https://docs.github.com"}),
                );
            }
            return closed_page(script, &body);
        }
        record.lock().unwrap().graphql.push(body.clone());
        let page = match body["variables"]["after"].as_str() {
            None => 0,
            Some(c) => c.trim_start_matches('c').parse::<usize>().unwrap_or(99),
        };
        return match script.pages.get(page) {
            Some(p) => reply(200, p.clone()),
            None => reply(200, json!({"errors": [{"message": "no such page"}]})),
        };
    }
    let rest = path.strip_prefix("/repos/acme/acme-web/").unwrap_or("");
    if method == Method::GET && rest.starts_with("issues?") {
        if !rest.contains("labels=tehas%3Anext") || !rest.contains("state=open") {
            return reply(400, json!({"message": "unexpected list"}));
        }
        let page = rest
            .split('&')
            .find_map(|kv| kv.strip_prefix("page="))
            .and_then(|p| p.parse::<usize>().ok())
            .unwrap_or(1);
        let items: Vec<Value> = if page == 1 {
            script
                .next
                .iter()
                .map(|n| json!({"number": n, "labels": [{"name": "tehas:next"}]}))
                .chain(std::iter::once(
                    json!({"number": 999, "pull_request": {"url": "x"}}),
                ))
                .collect()
        } else {
            Vec::new()
        };
        return reply(200, Value::Array(items));
    }
    if let Some(n) = rest
        .strip_prefix("issues/")
        .and_then(|r| r.strip_suffix("/labels"))
        .and_then(|n| n.parse::<u64>().ok())
        && method == Method::POST
    {
        if body != json!({"labels": ["tehas:next"]}) {
            return reply(422, json!({"message": "unexpected labels"}));
        }
        record.lock().unwrap().writes.push(("add".into(), n));
        return reply(200, json!([{"name": "tehas:next"}]));
    }
    if let Some(n) = rest
        .strip_prefix("issues/")
        .and_then(|r| r.strip_suffix("/labels/tehas%3Anext"))
        .and_then(|n| n.parse::<u64>().ok())
        && method == Method::DELETE
    {
        record.lock().unwrap().writes.push(("remove".into(), n));
        return reply(200, json!([]));
    }
    reply(404, json!({"message": "Not Found"}))
}

/// The page of the closed issues answer a request asks for, by its `after`
/// cursor. Two ways, and the test says which:
///
/// - By default the page is the number that ends the cursor (`c1` is page 1),
///   and a cursor the script has no page for is "no such page", which is how a
///   read is told the pages have run out.
/// - With [`Fake::closed_fresh_cursor`] the script is one page and every page
///   after it: the answer is always that page and the cursor handed back is one
///   of the fake's own making, a count of the pages it has answered under the
///   mark the test named, so the read is walked page by page over cursors it has
///   never seen and never repeats. That is how a read is driven past its own
///   ceiling on pages - a proxy replaying one answer, a GitHub edge with a stale
///   payload - without the test naming 40 cursors GitHub would never have given.
fn closed_page(script: &Script, body: &Value) -> Response<Full<Bytes>> {
    // The number is taken off the end of the cursor, so the digits are never
    // confused with letters before them.
    fn page_of(cursor: &str) -> usize {
        let b = cursor.as_bytes();
        let mut end = b.len();
        while end > 0 && b[end - 1].is_ascii_digit() {
            end -= 1;
        }
        cursor.get(end..).and_then(|n| n.parse().ok()).unwrap_or(0)
    }
    let asked = body["variables"]["after"].as_str();
    let (page, fresh) = match &script.closed_fresh_cursor {
        // The script's one page for every request, and a cursor of the fake's
        // own for every one after it: GitHub's cursors are opaque, so the fake
        // makes them up from a count of the pages it has answered, under the
        // mark the test named. Distinct every page, so a read can be walked past
        // its ceiling on pages without the test naming 40 cursors GitHub would
        // never have given, and no cursor it hands out is one the read has
        // already asked with.
        Some(mark) => {
            let n = script.fresh_issued.fetch_add(1, Ordering::SeqCst);
            (0, format!("{mark}{}", n + 1))
        }
        None => (asked.map(page_of).unwrap_or(0), String::new()),
    };
    match script.closed.get(page) {
        Some(p) => {
            let mut page = p.clone();
            if script.closed_fresh_cursor.is_some() {
                page["data"]["repository"]["issues"]["pageInfo"]["endCursor"] =
                    Value::String(fresh);
            }
            reply(200, page)
        }
        None => reply(200, json!({"errors": [{"message": "no such page"}]})),
    }
}

fn reply(status: u16, body: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}
