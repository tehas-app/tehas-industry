//! A fake GitHub API on 127.0.0.1: the installation token, the GraphQL
//! issues query, the REST list of `tehas:next` and the label writes, which it
//! records in the order they came.

#![allow(dead_code)]

use std::convert::Infallible;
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
    /// The GraphQL answers, one per page, in order.
    pub pages: Vec<Value>,
    /// The issues the REST list of `tehas:next` gives.
    pub next: Vec<u64>,
}

impl Default for Script {
    fn default() -> Script {
        Script {
            expires_at: "2099-01-01T00:00:00Z".into(),
            pages: Vec::new(),
            next: Vec::new(),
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
    /// Every GraphQL request body.
    pub graphql: Vec<Value>,
}

pub struct Fake {
    pub url: String,
    pub record: Arc<Mutex<Record>>,
}

impl Fake {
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
}

pub fn start(script: Script) -> Fake {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let record = Arc::new(Mutex::new(Record::default()));
    let shared = record.clone();
    let script = Arc::new(script);
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let script = script.clone();
                let record = shared.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let script = script.clone();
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

fn reply(status: u16, body: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}
