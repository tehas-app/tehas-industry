//! One read of one factory: a path in, the answer's bytes or a [`Failure`]
//! out.
//!
//! The factory is one IP and port and the [`Pin`]s of its certificates. A
//! read opens a connection of its own, looks at the certificate
//! ([`tls`]), and only then sends its one request, the key in it. There is no
//! other way to a factory here: no name is looked up, no redirect followed,
//! no proxy asked, and a read that failed is not tried in another way.
//!
//! What the other side sends is bounded in bytes and in time by the limits
//! below. The key and the pins are in no failure and no `Debug` form.

mod talk;
#[cfg(test)]
mod tests;
mod tls;

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use hyper::Uri;
use hyper::header::HeaderValue;
use redact::Secret;
use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

/// From the first packet to the end of the handshake.
const HANDSHAKE_TIME: Duration = Duration::from_secs(5);
/// One try of an ordinary answer, its handshake in it.
const ANSWER_TIME: Duration = Duration::from_secs(20);
/// One try of a part of a log, its handshake in it.
const LOG_TIME: Duration = Duration::from_secs(60);
/// The answer's status line and headers, and as much again for its trailers.
const HEAD_MOST: usize = 16 << 10;
/// The body of a refusal.
const REFUSAL_MOST: usize = 64 << 10;
/// The body of an answer.
const ANSWER_MOST: usize = 8 << 20;
/// How often a busy factory is asked, the first time in it.
const TRIES: u32 = 3;
/// The wait before the next try when the factory names none that reads.
const WAIT: Duration = Duration::from_secs(5);
/// The least and the most of a wait that the factory names.
const WAIT_LEAST: Duration = Duration::from_secs(1);
const WAIT_MOST: Duration = Duration::from_secs(10);
/// How long the end of the connection is waited for after a whole answer. A
/// factory closes at once; one that does not has answered all the same.
const END_TIME: Duration = Duration::from_secs(1);
/// Log reads under way at once. The factory gives one key two.
const LOGS_MOST: usize = 2;
/// The longest path: the factory takes 8 KiB of request line and headers.
const PATH_MOST: usize = 4 << 10;

/// A certificate the reader trusts.
#[derive(Clone, PartialEq, Eq)]
pub struct Pin {
    /// The SHA-256 of its public key, the whole DER of its
    /// `SubjectPublicKeyInfo`.
    pub spki: [u8; 32],
    /// The last second it is good, since the epoch.
    pub ends: i64,
}

impl fmt::Debug for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pin(..)")
    }
}

/// What is asked for, which says how long it may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Any answer but a log.
    Facts,
    /// A part of a log.
    Log,
}

impl Ask {
    fn time(self) -> Duration {
        match self {
            Ask::Facts => ANSWER_TIME,
            Ask::Log => LOG_TIME,
        }
    }
}

/// A refusal as the factory sent it. Its body was written by the other side:
/// `Debug` shows the length alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Said {
    pub status: u16,
    pub body: Bytes,
}

impl fmt::Debug for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Said({}, {} bytes)", self.status, self.body.len())
    }
}

/// Why a read gave no answer. No failure holds the key, a pin or the path,
/// and none prints a word of the other side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// What was given cannot be used, and nothing was sent.
    Unusable(&'static str),
    /// No connection, or one that closed before the answer began. A factory
    /// that waits for a person's `tehas read confirm` keeps its port shut and
    /// is seen as this too.
    NotReached,
    /// The certificate is none of the pinned ones, or the other side has not
    /// its private key. It was sent no request.
    NotThisFactory,
    /// The pinned certificate is past its end. It was sent no request.
    Ended,
    /// The factory does not take the key (401), or the key lacks the right
    /// (403).
    Refused(Said),
    /// Any other refusal.
    Declined(Said),
    /// The factory was busy at each try, or this key's own log reads were.
    Busy,
    /// The answer is over its bound.
    TooLarge,
    /// The time was over before the answer was whole.
    TooSlow,
    /// This is not an answer of the read interface.
    NotUnderstood,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Unusable(what) => write!(f, "{what} cannot be used"),
            Failure::NotReached => f.write_str("the factory was not reached"),
            Failure::NotThisFactory => {
                f.write_str("the certificate shown is not one pinned for this factory")
            }
            Failure::Ended => f.write_str("the factory's certificate has passed its end"),
            Failure::Refused(said) => write!(f, "the factory refused the key ({})", said.status),
            Failure::Declined(said) => write!(f, "the factory gave no answer ({})", said.status),
            Failure::Busy => f.write_str("the factory is busy"),
            Failure::TooLarge => f.write_str("the factory's answer is too large"),
            Failure::TooSlow => f.write_str("the factory's answer took too long"),
            Failure::NotUnderstood => f.write_str("the factory's answer was not understood"),
        }
    }
}

impl std::error::Error for Failure {}

/// A reader of one factory with one key. The bound on log reads is this
/// value's, so a program has one for each factory and key.
#[derive(Debug)]
pub struct Client {
    at: SocketAddr,
    /// Said in the TLS hello, for what forwards the connection. The factory
    /// answers alike whatever it is, and nothing here is decided by it.
    name: ServerName<'static>,
    host: HeaderValue,
    tls: Arc<ClientConfig>,
    logs: Semaphore,
}

impl Client {
    /// A reader of the factory at `at`, which shows one of `pins`; `name` is
    /// the DNS name said in the hello.
    pub fn new(at: SocketAddr, name: &str, pins: Vec<Pin>) -> Result<Client, Failure> {
        Client::with_clock(at, name, pins, Arc::new(tls::SystemClock))
    }

    fn with_clock(
        at: SocketAddr,
        name: &str,
        pins: Vec<Pin>,
        clock: Arc<dyn rustls::time_provider::TimeProvider>,
    ) -> Result<Client, Failure> {
        let unusable = Failure::Unusable("the factory's name");
        let host = HeaderValue::from_str(name).map_err(|_| unusable.clone())?;
        let name = match ServerName::try_from(name.to_owned()) {
            Ok(name @ ServerName::DnsName(_)) => name,
            _ => return Err(unusable),
        };
        if pins.is_empty() {
            return Err(Failure::Unusable("an empty list of pins"));
        }
        Ok(Client {
            at,
            name,
            host,
            tls: Arc::new(tls::config(pins, clock)?),
            logs: Semaphore::new(LOGS_MOST),
        })
    }

    /// The answer at `path`, its query in it, read with `key`. A busy factory
    /// is asked [`TRIES`] times. All of it ends in a bounded time, whatever
    /// the other side does.
    pub async fn read(&self, key: &Secret, path: &str, ask: Ask) -> Result<Bytes, Failure> {
        self.read_over(|| TcpStream::connect(self.at), key, path, ask)
            .await
    }

    /// [`Client::read`] over the connections that `dial` makes.
    async fn read_over<S, F>(
        &self,
        dial: impl Fn() -> F,
        key: &Secret,
        path: &str,
        ask: Ask,
    ) -> Result<Bytes, Failure>
    where
        S: AsyncRead + AsyncWrite + Unpin,
        F: Future<Output = std::io::Result<S>>,
    {
        let request = talk::Asked {
            path: usable_path(path)?,
            host: self.host.clone(),
            key: bearer(key)?,
        };
        let _place = match ask {
            Ask::Facts => None,
            Ask::Log => Some(
                timeout(LOG_TIME, self.logs.acquire())
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .ok_or(Failure::Busy)?,
            ),
        };
        for tried in 1.. {
            let once = async {
                let shown = timeout(HANDSHAKE_TIME, async {
                    let stream = dial().await.map_err(|_| Failure::NotReached)?;
                    tls::shake(&self.tls, &self.name, stream).await
                });
                let stream = shown.await.map_err(|_| Failure::TooSlow)??;
                talk::ask(stream, &request).await
            };
            match timeout(ask.time(), once).await {
                Err(_) => return Err(Failure::TooSlow),
                Ok(Ok(talk::Heard::Answer(body))) => return Ok(body),
                Ok(Err(failure)) => return Err(failure),
                Ok(Ok(talk::Heard::Busy(_))) if tried == TRIES => break,
                Ok(Ok(talk::Heard::Busy(wait))) => {
                    sleep(wait.unwrap_or(WAIT).clamp(WAIT_LEAST, WAIT_MOST)).await;
                }
            }
        }
        Err(Failure::Busy)
    }
}

/// `path` as the request line has it: from its first slash on, in printable
/// ASCII, and nothing that a reader of addresses would drop or change.
fn usable_path(path: &str) -> Result<Uri, Failure> {
    let plain = path.len() <= PATH_MOST
        && path.starts_with('/')
        && path.bytes().all(|b| b.is_ascii_graphic());
    path.parse::<Uri>()
        .ok()
        .filter(|uri| plain && uri.path_and_query().is_some_and(|p| p.as_str() == path))
        .ok_or(Failure::Unusable("the path"))
}

/// The key's header, marked so that nothing prints it.
fn bearer(key: &Secret) -> Result<HeaderValue, Failure> {
    let key = key.expose();
    let mut header = HeaderValue::from_str(&format!("Bearer {key}"))
        .ok()
        .filter(|_| !key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or(Failure::Unusable("the key"))?;
    header.set_sensitive(true);
    Ok(header)
}
