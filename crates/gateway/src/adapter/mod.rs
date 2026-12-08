//! The adapter listener (issue #1773, building): the factories' route to
//! their suppliers, "What an upstream must do, version 1" of tehas-factory's
//! operator spec (revision 13, part 10.4). It is a listener of its own, on
//! `[gateway] adapter_listen`, apart from the pool listener, whose routes
//! and answers it does not touch. It takes mutual TLS alone ([`tls`]): a
//! connection is bound to the one factory whose `adapter_spki` holds its
//! client certificate's key, and to that factory's one repository.
//!
//! A connection carries one request: keep alive is off. Its first line is
//! read before hyper reads it ([`first_line`]), so the gate sees a raw `#`
//! in the target that hyper's parser drops; a line too long or too slow is
//! refused with `400` and recorded.
//!
//! Each request goes through the whole version 1 gate ([`gate`]). In this
//! part no class forwards: a request that passes is answered with the
//! gateway's own `503` and `Tehas-Upstream-Error: not-served`, and one that
//! fails with the status the gate gives. Nothing reaches a supplier.
//!
//! Each request is one line of `adapter.jsonl` beside the records file:
//! the time, the factory, the class, the host, the path without its query,
//! `Tehas-Request-Id` and the status. Never another header's value, a
//! credential or a body. The records file and its lines are not touched.
//!
//! The module is the binary's, not the library's: the library's public
//! modules, and so its surface, stay as they are while the feature is
//! building.

mod first_line;
mod gate;
mod tls;

use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;

use gate::Route;
use tls::{Bound, Pins};

/// The answer header naming an error of the gateway's own.
const UPSTREAM_ERROR: &str = "tehas-upstream-error";
/// The records of the adapter listener, beside the records file.
const RECORDS: &str = "adapter.jsonl";
/// How long a client has for its TLS handshake.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long a client has for a request's head.
const HEAD: Duration = Duration::from_secs(10);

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
    pub(crate) fn of(settings: &settings::Settings) -> Option<Setup> {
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
                    },
                );
            }
        }
        Some(Setup {
            listen,
            cert,
            key,
            pins,
        })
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
        Ok(Ready {
            listen: self.listen,
            tls: Arc::new(config),
            pins,
            records,
        })
    }
}

/// An adapter listener ready to serve.
pub(crate) struct Ready {
    pub(crate) listen: SocketAddr,
    tls: Arc<rustls::ServerConfig>,
    pins: Arc<Pins>,
    records: PathBuf,
}

/// Serve the adapter listener on `listener` for ever. A failed accept is
/// said and the loop goes on, as the pool listener's does; it returns only
/// if the records writer is gone.
pub(crate) async fn serve(ready: Ready, listener: TcpListener) -> Result<(), String> {
    let acceptor = TlsAcceptor::from(Arc::clone(&ready.tls));
    let (tx, rx) = mpsc::unbounded_channel();
    let writer = tokio::spawn(write(ready.records.clone(), rx));
    loop {
        if writer.is_finished() {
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
        let (acceptor, pins, tx) = (acceptor.clone(), Arc::clone(&ready.pins), tx.clone());
        tokio::spawn(async move { connection(acceptor, &pins, tx, tcp).await });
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
    records: mpsc::UnboundedSender<Line>,
    tcp: tokio::net::TcpStream,
) {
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
            let _ = records.send(Line {
                time: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
                factory: bound.factory.clone(),
                class: None,
                host: None,
                path: None,
                request_id: None,
                status: StatusCode::BAD_REQUEST.as_u16(),
            });
            return;
        }
    };
    let raw_hash = first.raw_hash;
    let bound = Arc::new(bound);
    let service = service_fn(move |req: Request<hyper::body::Incoming>| {
        let (reply, line) = answer(&bound, &req, raw_hash, Utc::now());
        // A line the writer cannot take is lost with the writer, which the
        // accept loop sees.
        let _ = records.send(line);
        async move { Ok::<_, Infallible>(reply) }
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
    status: u16,
}

/// The answer to `req` from the factory `bound`, at `now`, and its record.
/// `raw_hash`: the request line as sent held a `#`.
fn answer<B>(
    bound: &Bound,
    req: &Request<B>,
    raw_hash: bool,
    now: DateTime<Utc>,
) -> (Response<Full<Bytes>>, Line) {
    let (status, upstream_error, why, route, request_id) =
        match gate::gate(req.method(), req.uri(), raw_hash, req.headers(), now) {
            Ok(p) => (
                StatusCode::SERVICE_UNAVAILABLE,
                Some(gate::NOT_SERVED),
                "not served: no class forwards yet",
                Some(p.route),
                Some(p.request_id),
            ),
            Err(r) => (
                r.status,
                r.upstream_error,
                r.why,
                r.route.map(|b| *b),
                r.request_id,
            ),
        };
    let (class, host, path) = match &route {
        Some(Route::Origin { host, path, .. }) => (
            route.as_ref().map(Route::class_word),
            Some(host.clone()),
            Some(path.clone()),
        ),
        Some(Route::Core(_)) => (route.as_ref().map(Route::class_word), None, None),
        None => (None, None, None),
    };
    let mut response = Response::new(Full::new(Bytes::from(format!("{why}\n"))));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
    if let Some(word) = upstream_error {
        headers.insert(UPSTREAM_ERROR, HeaderValue::from_static(word));
    }
    let line = Line {
        time: now.to_rfc3339_opts(SecondsFormat::Millis, true),
        factory: bound.factory.clone(),
        class,
        host,
        path,
        request_id,
        status: status.as_u16(),
    };
    (response, line)
}

/// Append each line to `path`, opening it again after a failure. A failure
/// is said once until a line is written again.
async fn write(path: PathBuf, mut lines: mpsc::UnboundedReceiver<Line>) {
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
