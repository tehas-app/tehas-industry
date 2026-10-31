//! A fake server on 127.0.0.1: it answers each path what the test gives it,
//! and keeps every request it saw.

#![allow(dead_code)]

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::Value;

#[derive(Clone)]
pub struct Answer {
    pub status: u16,
    pub body: String,
    pub headers: Vec<(String, String)>,
}

/// One request the fake saw.
#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

#[derive(Clone)]
pub struct Fake {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    answers: Arc<Mutex<HashMap<String, Answer>>>,
    delays: Arc<Mutex<HashMap<String, Duration>>>,
}

impl Fake {
    pub fn set(&self, path: &str, status: u16, body: &Value) {
        self.set_raw(path, status, &body.to_string(), &[]);
    }

    pub fn set_raw(&self, path: &str, status: u16, body: &str, headers: &[(&str, &str)]) {
        let headers = headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        self.answers.lock().unwrap().insert(
            path.to_owned(),
            Answer {
                status,
                body: body.to_owned(),
                headers,
            },
        );
    }

    /// Answers `path` this much later, so requests can overlap.
    pub fn delay(&self, path: &str, by: Duration) {
        self.delays.lock().unwrap().insert(path.to_owned(), by);
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    pub fn asked(&self, path: &str) -> usize {
        self.seen().iter().filter(|s| s.path == path).count()
    }
}

pub fn start() -> Fake {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let fake = Fake {
        url: format!("http://127.0.0.1:{port}"),
        seen: Arc::new(Mutex::new(Vec::new())),
        answers: Arc::new(Mutex::new(HashMap::new())),
        delays: Arc::new(Mutex::new(HashMap::new())),
    };
    let shared = fake.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let fake = shared.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let fake = fake.clone();
                        async move { Ok::<_, Infallible>(answer(&fake, req).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
    });
    fake
}

async fn answer(fake: &Fake, req: Request<Incoming>) -> Response<Full<Bytes>> {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path().to_owned();
    let body = body.collect().await.unwrap().to_bytes();
    fake.seen.lock().unwrap().push(Seen {
        path: path.clone(),
        query: parts.uri.query().unwrap_or("").to_owned(),
        headers: parts
            .headers
            .iter()
            .map(|(k, v)| (k.as_str().to_owned(), v.to_str().unwrap_or("").to_owned()))
            .collect(),
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    let delay = fake.delays.lock().unwrap().get(&path).copied();
    if let Some(by) = delay {
        tokio::time::sleep(by).await;
    }
    let got = fake.answers.lock().unwrap().get(&path).cloned();
    let Some(a) = got else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Full::new(Bytes::new()))
            .unwrap();
    };
    let mut res = Response::builder().status(StatusCode::from_u16(a.status).unwrap());
    for (k, v) in &a.headers {
        res = res.header(k, v);
    }
    res.body(Full::new(Bytes::from(a.body))).unwrap()
}
