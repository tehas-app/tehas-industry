//! The connector every outbound client uses, and the rule it holds: a key
//! goes over `https://` to any host, and over plain `http://` only to a
//! local address ([`crate::safe_hosts`]).
//!
//! The settings check a URL by its text. This checks where the bytes go:
//! an `http://` address is held to [`crate::safe_hosts::is_local_ip`],
//! and a name is looked up first and connected to only at its local
//! addresses, so a name the DNS points off the network sends nothing. An
//! `https://` connection is TLS from the webpki roots, to any host. Only
//! [`Https::keyless`] takes plain http anywhere, for requests that carry no
//! key.

use std::error::Error;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use hyper::Uri;
use hyper_rustls::{HttpsConnector, MaybeHttpsStream};
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::dns::{GaiResolver, Name};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

/// The addresses a name has.
pub type Addrs = Box<dyn Iterator<Item = SocketAddr> + Send>;
type Found = Pin<Box<dyn Future<Output = io::Result<Addrs>> + Send>>;
type BoxError = Box<dyn Error + Send + Sync>;

/// Finds a name's addresses: the operating system's resolver, or one a
/// client or a test gives.
#[derive(Clone)]
pub struct Resolver(Arc<dyn Fn(Name) -> Found + Send + Sync>);

impl Resolver {
    /// The operating system's resolver.
    pub fn system() -> Resolver {
        Resolver::new(|name| {
            Box::pin(async move {
                let found = tower_service::Service::call(&mut GaiResolver::new(), name).await?;
                Ok(Box::new(found) as Addrs)
            })
        })
    }

    pub fn new(find: impl Fn(Name) -> Found + Send + Sync + 'static) -> Resolver {
        Resolver(Arc::new(find))
    }
}

// Ready at once: the work is in the future `call` gives.
impl tower_service::Service<Name> for Resolver {
    type Response = Addrs;
    type Error = io::Error;
    type Future = Found;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Found {
        (self.0)(name)
    }
}

/// [`Resolver`] with only a name's local addresses, for plain http. A name
/// with none is an error that names the address it does have.
#[derive(Clone)]
struct LocalOnly(Resolver);

impl tower_service::Service<Name> for LocalOnly {
    type Response = Addrs;
    type Error = io::Error;
    type Future = Found;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Found {
        let found = (self.0.0)(name.clone());
        Box::pin(async move {
            let all: Vec<SocketAddr> = found.await?.collect();
            let local: Vec<SocketAddr> = all
                .iter()
                .copied()
                .filter(|a| crate::safe_hosts::is_local_ip(a.ip()))
                .collect();
            match (local.is_empty(), all.first()) {
                (false, _) => Ok(Box::new(local.into_iter()) as Addrs),
                (true, Some(a)) => Err(io::Error::other(not_local(name.as_str(), a.ip()))),
                (true, None) => Err(io::Error::other(format!("{name} has no address"))),
            }
        })
    }
}

/// Why plain http to `host` at `ip` is refused, with the fix.
fn not_local(host: &str, ip: IpAddr) -> String {
    format!(
        "plain http to {host} ({ip}) is refused: a key goes over http only to a loopback or \
         private address; use https"
    )
}

/// How the TCP connections of a client are made. The defaults are
/// `HttpConnector`'s own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tuning {
    pub connect_timeout: Option<Duration>,
    pub happy_eyeballs_timeout: Option<Duration>,
    pub nodelay: bool,
}

fn tcp<R: Clone>(resolver: R, t: &Tuning) -> HttpConnector<R> {
    let mut http = HttpConnector::new_with_resolver(resolver);
    // The TLS layer takes https; this one is asked for its stream.
    http.enforce_http(false);
    http.set_connect_timeout(t.connect_timeout);
    if t.happy_eyeballs_timeout.is_some() {
        http.set_happy_eyeballs_timeout(t.happy_eyeballs_timeout);
    }
    http.set_nodelay(t.nodelay);
    http
}

/// How a connector takes plain http.
#[derive(Clone)]
enum Plain {
    Refused,
    Local(HttpConnector<LocalOnly>),
    Anywhere(HttpConnector<Resolver>),
}

/// The connector: TLS to any host, plain http to a local address only, or
/// never when it was made by [`https_only`].
#[derive(Clone)]
pub struct Https {
    tls: HttpsConnector<HttpConnector<Resolver>>,
    plain: Plain,
}

impl Https {
    /// With `resolver` for names and `tuning` for the TCP connections.
    pub fn new(resolver: Resolver, tuning: &Tuning) -> Https {
        Https {
            plain: Plain::Local(tcp(LocalOnly(resolver.clone()), tuning)),
            ..Https::tls_only(resolver, tuning)
        }
    }

    /// A connector that takes plain http to any host, for a client whose
    /// requests carry no key: the gateway's model servers that have no
    /// token. A client that sends a key never uses it.
    pub fn keyless(resolver: Resolver, tuning: &Tuning) -> Https {
        Https {
            plain: Plain::Anywhere(tcp(resolver.clone(), tuning)),
            ..Https::tls_only(resolver, tuning)
        }
    }

    fn tls_only(resolver: Resolver, tuning: &Tuning) -> Https {
        let tls = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_only()
            .enable_http1()
            .wrap_connector(tcp(resolver, tuning));
        Https {
            tls,
            plain: Plain::Refused,
        }
    }
}

impl std::fmt::Debug for Https {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Https")
            .field(
                "plain",
                &match self.plain {
                    Plain::Refused => "refused",
                    Plain::Local(_) => "local",
                    Plain::Anywhere(_) => "anywhere",
                },
            )
            .finish_non_exhaustive()
    }
}

/// A connector for `https://`, and for plain `http://` to a local address:
/// this machine, the bridge, the tailnet, and the tests' fake servers.
pub fn https() -> Https {
    Https::new(Resolver::system(), &Tuning::default())
}

/// A connector that refuses `http://`: for downloads that must be TLS.
pub fn https_only() -> Https {
    Https::tls_only(Resolver::system(), &Tuning::default())
}

/// [`https`] with the TCP connections tuned (timeouts, nodelay).
pub fn https_tuned(tuning: &Tuning) -> Https {
    Https::new(Resolver::system(), tuning)
}

/// The host of `dst` without an IPv6 literal's brackets, which are part of the
/// URL and not of the name. A host with only one bracket keeps it.
pub fn host_of(dst: &Uri) -> &str {
    let raw = dst.host().unwrap_or("");
    raw.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(raw)
}

impl tower_service::Service<Uri> for Https {
    type Response = MaybeHttpsStream<TokioIo<TcpStream>>;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, BoxError>> + Send>>;

    // Both connectors are ready at once: their resolvers are (above), and an
    // `HttpConnector` asks nothing else.
    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, dst: Uri) -> Self::Future {
        if dst.scheme_str() != Some("http") {
            let mut tls = self.tls.clone();
            return Box::pin(async move { tls.call(dst).await });
        }
        let mut plain = match self.plain.clone() {
            Plain::Refused => {
                return Box::pin(async { Err("plain http is refused here; use https".into()) });
            }
            Plain::Anywhere(mut any) => {
                return Box::pin(async move { Ok(MaybeHttpsStream::Http(any.call(dst).await?)) });
            }
            Plain::Local(local) => local,
        };
        // `HttpConnector` asks no resolver for an address, so an address is
        // held to the rule here.
        if let Ok(ip) = host_of(&dst).parse::<IpAddr>()
            && !crate::safe_hosts::is_local_ip(ip)
        {
            let why = not_local(host_of(&dst), ip);
            return Box::pin(async move { Err(why.into()) });
        }
        Box::pin(async move {
            let stream = plain.call(dst).await?;
            Ok(MaybeHttpsStream::Http(stream))
        })
    }
}
