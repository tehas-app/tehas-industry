//! `industry-workshop relay`: pi's way to the model gateway.
//!
//! pi needs the gateway's answers, not its key. A key in pi's environment
//! is one that its bash tool can print and its read tool can read, and
//! `/proc/<pid>/environ` shows it for as long as pi runs, whatever pi or a
//! shell prefix does to its own environment. So pi holds no key. It talks to
//! this relay on loopback, and the relay, run as a user of its own whose
//! file pi's user cannot read, puts the key on each request.
//!
//! The relay gives pi the gateway's service and nothing else: every request
//! goes to the one gateway it was given, and the key is never in an answer. It
//! passes on a question to a model and the list of models. What a model server
//! may keep of an answer, and hand to whoever asks for it, stays out of reach
//! of every session alike.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{
    AUTHORIZATION, CONNECTION, CONTENT_TYPE, HOST, HeaderMap, HeaderName, HeaderValue,
};
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use tokio::net::TcpListener;

use settings::secrets::secret;

type Out = BoxBody<Bytes, hyper::Error>;

/// How long the relay waits for the gateway's answer to begin: the
/// connection and the head. The body, once begun, streams as long as the
/// model writes. The gateway ends a call for a stream itself when no answer
/// has begun after 110 s, and a stream is what pi asks for, so a chat answer
/// that has not begun in this long comes from a gateway that hangs. Not every
/// answer is that quick: one asked for without a stream ends here when the
/// model takes longer, and the gateway's `GET .../models` can ask each server
/// of the pool in turn, up to 30 s for the head and 30 s for the body each, and sends its
/// head only when all have answered or timed out. With two hung servers
/// that can pass this bound, and pi then gets a 502 where it would have
/// waited for the partial list.
pub const HEAD: Duration = Duration::from_secs(120);

/// The gateway key from its file: readable by its owner only, and a key.
/// The error names the file, never what is in it.
pub fn key(path: &Path) -> Result<String, String> {
    let key = secret(path)?;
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
/// Requests keep their own path after it. The key goes there, so it is held
/// to the rule of where a key may go (`net::safe_hosts`): https, or
/// plain http to a local address, which the connector checks again for a
/// name at the connect.
fn gateway_root(url: &str) -> Result<String, String> {
    let root = url.trim_end_matches('/');
    if let Some(p) = net::safe_hosts::problem(root, net::safe_hosts::Names::AtConnect) {
        return Err(p);
    }
    Ok(root.to_owned())
}

/// A relay to one gateway. It holds the key, so it has no `Debug`.
pub struct Relay {
    client: Client<net::Https, Incoming>,
    gateway: String,
    bearer: HeaderValue,
    head: Duration,
}

impl Relay {
    pub fn new(gateway: &str, key: &str) -> Result<Relay, String> {
        let gateway = gateway_root(gateway)?;
        let mut bearer = HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| "the gateway key cannot stand in a header".to_owned())?;
        bearer.set_sensitive(true);
        let https = net::https();
        Ok(Relay {
            client: Client::builder(TokioExecutor::new()).build(https),
            gateway,
            bearer,
            head: HEAD,
        })
    }

    /// The relay with another bound on the answer's head than [`HEAD`].
    pub fn within(mut self, head: Duration) -> Relay {
        self.head = head;
        self
    }

    /// Serves until the process ends, within the limits of [`net::serve`].
    pub async fn serve(self, listener: TcpListener) {
        let relay = Arc::new(self);
        let limits = net::Limits::of(
            "industry-workshop: relay",
            net::RELAY_MOST,
            None,
            net::RELAY_KEPT,
            net::refusal(PLAIN, net::TOO_MANY),
        );
        net::serve(listener, limits, |_| {
            let relay = Arc::clone(&relay);
            hyper::service::service_fn(move |req| {
                let relay = Arc::clone(&relay);
                async move { Ok::<_, Infallible>(relay.handle(req).await) }
            })
        })
        .await;
    }

    async fn handle(&self, req: Request<Incoming>) -> Response<Out> {
        let (mut parts, body) = req.into_parts();
        // The client leaves out the path of a CONNECT that has one.
        if matches!(parts.method, Method::CONNECT | Method::TRACE) {
            return refuse(
                StatusCode::BAD_REQUEST,
                "the gateway takes no TRACE and no CONNECT",
            );
        }
        // `*` is no path behind the gateway's address.
        let path = parts.uri.path_and_query().map_or("", |p| p.as_str());
        if !path.starts_with('/') {
            return refuse(StatusCode::BAD_REQUEST, "not a path the gateway can take");
        }
        if let Err(why) = passes(&parts.method, parts.uri.path()) {
            return refuse(StatusCode::NOT_FOUND, why);
        }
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
        let asked = self.client.request(Request::from_parts(parts, body));
        let Ok(answered) = tokio::time::timeout(self.head, asked).await else {
            eprintln!(
                "industry-workshop: relay: the gateway did not answer in {:?}",
                self.head
            );
            return refuse(
                StatusCode::BAD_GATEWAY,
                "the gateway did not answer in time",
            );
        };
        match answered {
            Ok(answer) => {
                let (mut parts, body) = answer.into_parts();
                drop_hop(&mut parts.headers);
                Response::from_parts(parts, body.boxed())
            }
            Err(e) => {
                eprintln!("industry-workshop: relay: {e}");
                refuse(StatusCode::BAD_GATEWAY, "the gateway could not be reached")
            }
        }
    }
}

/// Whether `method` on `path` goes on to the gateway, or why it does not: the
/// calls this list names, whole, of a pool or of the gateway's own.
fn passes(method: &Method, path: &str) -> Result<(), &'static str> {
    let path = path.strip_prefix('/').unwrap_or(path);
    let call = match path.split_once('/') {
        Some((pool, call)) if pool != "v1" && settings::is_name(pool) => call,
        _ => path,
    };
    match (method, call) {
        (&Method::POST, "v1/chat/completions" | "v1/completions") | (&Method::GET, "v1/models") => {
            Ok(())
        }
        (_, "v1/responses") => Err(
            "the workshop's relay does not pass on /v1/responses: a model server may keep what is \
             asked there. In models.json give the model the api openai-completions",
        ),
        _ => Err(
            "the workshop's relay passes on chat/completions, completions and the list of models \
             alone",
        ),
    }
}

/// Takes out what is for one connection alone: the names in [`settings::HOP`]
/// and those that `Connection` gives.
fn drop_hop(headers: &mut HeaderMap) {
    let named: Vec<HeaderName> = headers
        .get_all(CONNECTION)
        .iter()
        .flat_map(|v| v.as_bytes().split(|b| *b == b','))
        .filter_map(|name| HeaderName::from_bytes(name.trim_ascii()).ok())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in settings::HOP {
        headers.remove(HeaderName::from_static(name));
    }
}

/// The content type of the relay's own refusals.
const PLAIN: &str = "text/plain; charset=utf-8";

/// The relay's own refusals, for pi to show a person: plain text, now
/// with the content type it always meant (#2093). The relay is plumbing
/// to the gateway, not an industry API, so these do not take the
/// problem shape.
fn refuse(status: StatusCode, why: &'static str) -> Response<Out> {
    let body = Full::new(Bytes::from_static(why.as_bytes()))
        .map_err(|never| match never {})
        .boxed();
    let mut r = Response::new(body);
    *r.status_mut() = status;
    r.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(PLAIN));
    r
}
