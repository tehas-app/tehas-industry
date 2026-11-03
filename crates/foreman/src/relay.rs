//! `industry-foreman relay`: pi's way to the model gateway.
//!
//! pi needs the gateway's answers, not its key. A key in pi's environment
//! is one that its bash tool can print and its read tool can read, and
//! `/proc/<pid>/environ` shows it for as long as pi runs, whatever pi or a
//! shell prefix does to its own environment. So pi holds no key. It talks to
//! this relay on loopback, and the relay, run as a user of its own whose
//! file pi's user cannot read, puts the key on each request.
//!
//! The relay gives pi the gateway's service and nothing else: every request
//! goes to the one gateway it was given, and the key is never in an answer.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{AUTHORIZATION, HOST, HeaderMap, HeaderName, HeaderValue};
use hyper::{Request, Response, StatusCode, Uri};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::net::TcpListener;

use crate::config;

type Out = BoxBody<Bytes, hyper::Error>;

/// Headers of one hop, which end at the relay in both directions.
const HOP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// The gateway key from its file: readable by its owner only, and a key.
/// The error names the file, never what is in it.
pub fn key(path: &Path) -> Result<String, String> {
    let key = config::secret(path)?;
    if key.len() < settings::GATEWAY_KEY_MIN || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(format!(
            "{}: a gateway key is at least {} characters with no spaces",
            path.display(),
            settings::GATEWAY_KEY_MIN
        ));
    }
    Ok(key)
}

/// The address to listen on. Anyone who reaches the relay can spend the
/// key, so it must be this machine's.
pub fn listen_addr(text: &str) -> Result<SocketAddr, String> {
    let addr: SocketAddr = text
        .parse()
        .map_err(|_| format!("{text:?} is not an address and port"))?;
    if !addr.ip().is_loopback() {
        return Err(format!("{addr}: the relay listens on loopback only"));
    }
    Ok(addr)
}

/// A gateway's URL as the settings take it, with no slash at its end.
/// Requests keep their own path after it.
fn gateway_root(url: &str) -> Result<String, String> {
    let root = url.trim_end_matches('/');
    if !settings::is_server_url(root) {
        return Err(format!(
            "{url:?} is not an http(s) URL without a user or a query"
        ));
    }
    Ok(root.to_owned())
}

/// A relay to one gateway. It holds the key, so it has no `Debug`.
pub struct Relay {
    client: Client<HttpsConnector<HttpConnector>, Incoming>,
    gateway: String,
    bearer: HeaderValue,
}

impl Relay {
    pub fn new(gateway: &str, key: &str) -> Result<Relay, String> {
        let gateway = gateway_root(gateway)?;
        let mut bearer = HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| "the gateway key cannot stand in a header".to_owned())?;
        bearer.set_sensitive(true);
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .build();
        Ok(Relay {
            client: Client::builder(TokioExecutor::new()).build(https),
            gateway,
            bearer,
        })
    }

    /// Serves until the process ends.
    pub async fn serve(self, listener: TcpListener) {
        let relay = Arc::new(self);
        loop {
            let stream = match listener.accept().await {
                Ok((s, _)) => s,
                Err(e) => {
                    eprintln!("industry-foreman: relay: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    continue;
                }
            };
            let relay = Arc::clone(&relay);
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |req| {
                    let relay = Arc::clone(&relay);
                    async move { Ok::<_, Infallible>(relay.handle(req).await) }
                });
                // A connection pi dropped is not the relay's error.
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    }

    async fn handle(&self, req: Request<Incoming>) -> Response<Out> {
        let (mut parts, body) = req.into_parts();
        let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
        let target = format!("{}{path}", self.gateway);
        let Ok(uri) = target.parse::<Uri>() else {
            return refuse(StatusCode::BAD_REQUEST, "not a path the gateway can take");
        };
        let Some(authority) = uri.authority().map(|a| a.as_str().to_owned()) else {
            return refuse(StatusCode::BAD_GATEWAY, "the gateway has no host");
        };
        let Ok(host) = HeaderValue::from_str(&authority) else {
            return refuse(StatusCode::BAD_GATEWAY, "the gateway has no host");
        };
        drop_hop(&mut parts.headers);
        parts.headers.insert(HOST, host);
        // Whatever pi sent as a key is replaced: it holds none.
        parts.headers.insert(AUTHORIZATION, self.bearer.clone());
        parts.uri = uri;
        match self.client.request(Request::from_parts(parts, body)).await {
            Ok(answer) => {
                let (mut parts, body) = answer.into_parts();
                drop_hop(&mut parts.headers);
                Response::from_parts(parts, body.boxed())
            }
            Err(e) => {
                eprintln!("industry-foreman: relay: {e}");
                refuse(StatusCode::BAD_GATEWAY, "the gateway could not be reached")
            }
        }
    }
}

fn drop_hop(headers: &mut HeaderMap) {
    for name in HOP {
        headers.remove(HeaderName::from_static(name));
    }
}

fn refuse(status: StatusCode, why: &'static str) -> Response<Out> {
    let body = Full::new(Bytes::from_static(why.as_bytes()))
        .map_err(|never| match never {})
        .boxed();
    let mut r = Response::new(body);
    *r.status_mut() = status;
    r
}
