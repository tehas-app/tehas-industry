//! A fake server on 127.0.0.1: it answers each path what the test gives it,
//! or each request what the test's own function makes of it, and keeps every
//! request it saw.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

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
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

impl Answer {
    /// `status` with `body`.
    pub fn new(status: u16, body: impl Into<String>) -> Answer {
        Answer {
            status,
            body: body.into().into_bytes(),
            headers: Vec::new(),
        }
    }

    /// `status` with `body` as it is, such as a tarball.
    pub fn bytes(status: u16, body: Vec<u8>) -> Answer {
        Answer {
            status,
            body,
            headers: Vec::new(),
        }
    }

    /// The same with the header `name: value` too.
    pub fn with_header(mut self, name: &str, value: &str) -> Answer {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

/// One request the fake saw.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Seen {
    /// `METHOD path`, with the query when there is one.
    pub fn line(&self) -> String {
        if self.query.is_empty() {
            format!("{} {}", self.method, self.path)
        } else {
            format!("{} {}?{}", self.method, self.path, self.query)
        }
    }

    /// The value of the header `name` (lower case), if it was sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

type Handler = dyn Fn(&Seen) -> Answer + Send + Sync;

#[derive(Clone)]
pub struct Fake {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    answers: Arc<Mutex<HashMap<String, Answer>>>,
    handler: Option<Arc<Handler>>,
    /// Held by the test's handles only: when the last is dropped the server
    /// stops, so a test binary does not keep a thread, a runtime and their
    /// sockets for every fake it made (a sandbox allows 1024 open files).
    _stop: Option<Arc<Stop>>,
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
                body: body.as_bytes().to_vec(),
                headers,
            },
        );
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    pub fn asked(&self, path: &str) -> usize {
        self.seen().iter().filter(|s| s.path == path).count()
    }

    /// [`Seen::line`] of every request so far, one per line.
    pub fn lines(&self) -> String {
        self.seen()
            .iter()
            .map(|s| format!("{}\n", s.line()))
            .collect()
    }
}

/// A fake that answers from the table [`Fake::set`] fills.
pub fn start() -> Fake {
    serve(None)
}

/// A fake that answers each request with `answer` of it, for a test whose
/// answers depend on the request or on what came before.
pub fn start_with(answer: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Fake {
    serve(Some(Arc::new(answer)))
}

/// Tells the server to stop when dropped.
struct Stop(Option<tokio::sync::oneshot::Sender<()>>);

impl Drop for Stop {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

fn serve(handler: Option<Arc<Handler>>) -> Fake {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
    let shared = Fake {
        url: format!("http://127.0.0.1:{port}"),
        seen: Arc::new(Mutex::new(Vec::new())),
        answers: Arc::new(Mutex::new(HashMap::new())),
        handler,
        _stop: None,
    };
    let fake = Fake {
        _stop: Some(Arc::new(Stop(Some(stop_tx)))),
        ..shared.clone()
    };
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let stream = tokio::select! {
                    got = listener.accept() => got.unwrap().0,
                    _ = &mut stop_rx => return,
                };
                let fake = shared.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let fake = fake.clone();
                        async move { Ok::<_, Infallible>(answer(&fake, req).await) }
                    });
                    // One request a connection: a client's idle keep-alive
                    // holds no socket of the server's open.
                    let _ = hyper::server::conn::http1::Builder::new()
                        .keep_alive(false)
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
    let seen = Seen {
        method: parts.method.to_string(),
        path: path.clone(),
        query: parts.uri.query().unwrap_or("").to_owned(),
        headers: parts
            .headers
            .iter()
            .map(|(k, v)| (k.as_str().to_owned(), v.to_str().unwrap_or("").to_owned()))
            .collect(),
        body: String::from_utf8_lossy(&body).into_owned(),
    };
    fake.seen.lock().unwrap().push(seen.clone());
    let got = match &fake.handler {
        Some(h) => Some(h(&seen)),
        None => fake.answers.lock().unwrap().get(&path).cloned(),
    };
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
