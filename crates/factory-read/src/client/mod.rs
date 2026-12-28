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
//! below. The key is in no failure and no `Debug` form. The pins are no secret,
//! and a failure over the certificate names them.

mod talk;
#[cfg(test)]
pub(crate) mod tests;
mod tls;

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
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
use tokio::time::{Instant, sleep, timeout_at};

/// From the first packet to the end of the handshake.
const HANDSHAKE_TIME: Duration = Duration::from_secs(5);
/// One try of an ordinary answer, its handshake in it.
const ANSWER_TIME: Duration = Duration::from_secs(20);
/// One try of a part of a log, its handshake in it, and the wait for a place
/// before the first. The factory may take 5 s to know the key, 3 to come to the
/// file and 58 to send the largest part.
///
/// The wait for the first place is all that is not in [`Ask::whole`].
const LOG_TIME: Duration = Duration::from_secs(70);
/// The answer's status line and headers, and as much again for its trailers.
const HEAD_MOST: usize = 16 << 10;
/// The body of a refusal.
pub(crate) const REFUSAL_MOST: usize = 64 << 10;
/// The body of an answer.
pub(crate) const ANSWER_MOST: usize = 8 << 20;
/// All that is taken from one connection: the largest answer, and room for its
/// head, its chunks' sizes and TLS. It ends what the bounds above do not count,
/// such as early answers (1xx) without an end.
const TAKEN_MOST: usize = ANSWER_MOST + (1 << 20);
/// How often a busy factory is asked, the first time in it.
const TRIES: u32 = 3;
/// How often a read is tried again whose connection was refused, or closed
/// before the first byte of an answer, and the wait before each. A factory, or
/// what forwards to it, closes so when it has no place for a new caller.
const AGAIN: u32 = 5;
const AGAIN_WAIT: Duration = Duration::from_secs(1);
/// The wait before the next try when the factory names none that reads.
const WAIT: Duration = Duration::from_secs(5);
/// The least and the most of a wait that the factory names.
const WAIT_LEAST: Duration = Duration::from_secs(1);
const WAIT_MOST: Duration = Duration::from_secs(10);
/// How long the end of the connection is waited for after a whole answer, on
/// top of the try's time. A factory closes at once; one that does not has
/// answered all the same.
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
        write!(f, "Pin({}, ends {})", Hex(&self.spki), self.ends)
    }
}

/// A pin's hash as the factory's commands write it.
struct Hex<'a>(&'a [u8; 32]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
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

    /// All of a read, whichever of its tries were busy and which were closed:
    /// what three busy ones take, each with [`END_TIME`] after it, and the two
    /// waits between them. That is 83 s, and for a log 233 s, with up to 70 s
    /// before them for its first place: 303 s.
    fn whole(self) -> Duration {
        (self.time() + END_TIME) * TRIES + WAIT_MOST * (TRIES - 1)
    }
}

/// A refusal as the factory sent it. `Debug` shows the length of its body
/// alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Said {
    pub status: u16,
    /// The other side's bytes as they came, control signs and all. Whoever
    /// prints them cleans them first.
    pub body: Bytes,
}

impl fmt::Debug for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Said({}, {} bytes)", self.status, self.body.len())
    }
}

/// Why a read gave no answer. No failure holds the key or the path,
/// and none prints a word of the other side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// What was given cannot be used, and nothing was sent.
    Unusable(&'static str),
    /// The connection was refused, or closed before the first byte of an
    /// answer, at each of [`AGAIN`] more tries; or it closed before the
    /// answer's head was whole, which is not tried again. A factory that waits for a person's `tehas read confirm` keeps
    /// its port shut and is seen as this too. Where packets are dropped
    /// without a word the time runs out instead: [`Failure::TooSlow`].
    NotReached,
    /// The certificate is none of the pinned ones, or the other side has not
    /// its private key. It was sent no request.
    NotThisFactory {
        /// The hash of the key shown, as in [`Pin::spki`]; none when the
        /// certificate could not be read. One that is among `held` was shown
        /// without its private key.
        seen: Option<[u8; 32]>,
        held: Vec<Pin>,
    },
    /// The pin of the certificate shown is past its end, or, with no pin
    /// here, this machine's clock gives no time to judge an end by. The other
    /// side was sent no request.
    Ended(Option<Pin>),
    /// The factory does not take the key (401), or the key lacks the right
    /// (403).
    Refused(Said),
    /// Any other refusal.
    Declined(Said),
    /// The factory was busy at each try, or this key's own log reads were.
    Busy,
    /// The answer, or all that the connection sent, is over its bound.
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
            Failure::NotThisFactory { seen, held } => {
                match seen {
                    None => f.write_str("the certificate shown cannot be read")?,
                    Some(seen) if held.iter().any(|pin| pin.spki == *seen) => write!(
                        f,
                        "the certificate with the pin {} was shown without its private key",
                        Hex(seen)
                    )?,
                    Some(seen) => write!(
                        f,
                        "the certificate shown is not one pinned for this factory: its pin is {}",
                        Hex(seen)
                    )?,
                }
                f.write_str("; held for this factory:")?;
                held.iter()
                    .try_for_each(|pin| write!(f, " {}", Hex(&pin.spki)))
            }
            Failure::Ended(Some(pin)) => write!(
                f,
                "the factory's certificate has passed its end, second {} since 1970; its pin is {}",
                pin.ends,
                Hex(&pin.spki)
            ),
            Failure::Ended(None) => {
                f.write_str("this machine's clock gives no time to judge a certificate's end by")
            }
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

    pub(crate) fn with_clock(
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
    /// is asked [`TRIES`] times, and one whose connection fails before an answer
    /// has begun [`AGAIN`] times more. Each try looks at the certificate anew.
    /// All of it ends in a bounded time, whatever the other side does.
    ///
    /// The bytes are given as they came, also when there are none: whoever
    /// parses them refuses an empty body.
    pub async fn read(&self, key: &Secret, path: &str, ask: Ask) -> Result<Bytes, Failure> {
        self.read_over(|| dial(self.at), key, path, ask)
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
        let place = async |until: Instant| match ask {
            Ask::Facts => Ok(None),
            Ask::Log => match timeout_at(until, self.logs.acquire()).await {
                Ok(Ok(place)) => Ok(Some(place)),
                _ => Err(Failure::Busy),
            },
        };
        let mut held = place(Instant::now() + LOG_TIME).await?;
        // The end of the last try, which END_TIME can follow.
        let end = Instant::now() + ask.whole() - END_TIME;
        let (mut busy, mut closed) = (0, 0);
        loop {
            let until = end.min(Instant::now() + ask.time());
            let room = AtomicUsize::new(TAKEN_MOST);
            let once = async {
                let shake = end.min(Instant::now() + HANDSHAKE_TIME);
                let shown = timeout_at(shake, async {
                    let stream = dial().await.map_err(|_| Failure::NotReached)?;
                    let stream = talk::Bounded::new(stream, &room);
                    tls::shake(&self.tls, &self.name, stream).await
                });
                match shown.await.map_err(|_| Failure::TooSlow)? {
                    Ok(stream) => talk::ask(stream, &request, until).await,
                    // Nothing was asked yet, so no answer has begun.
                    Err(Failure::NotReached) => Ok(talk::Heard::Nothing),
                    Err(failure) => Err(failure),
                }
            };
            let (wait, last) = match once.await {
                Ok(talk::Heard::Answer(body)) => return Ok(body),
                Ok(talk::Heard::Refusal(failure)) => return Err(failure),
                Err(_) | Ok(talk::Heard::Nothing) if room.load(Ordering::Relaxed) == 0 => {
                    return Err(Failure::TooLarge);
                }
                Err(failure) => return Err(failure),
                Ok(talk::Heard::Busy(wait)) => {
                    busy += 1;
                    let wait = wait.unwrap_or(WAIT).clamp(WAIT_LEAST, WAIT_MOST);
                    ((busy < TRIES).then_some(wait), Failure::Busy)
                }
                Ok(talk::Heard::Nothing) => {
                    closed += 1;
                    let wait = (closed <= AGAIN).then_some(AGAIN_WAIT);
                    (wait, Failure::NotReached)
                }
            };
            let Some(wait) = wait.filter(|wait| Instant::now() + *wait < end) else {
                return Err(last);
            };
            // Another log read may have the place meanwhile.
            drop(held.take());
            sleep(wait).await;
            held = place(end).await?;
        }
    }
}

/// A connection to `at` that sends each packet at once. Without that a small
/// one waits for the other side's word on the packet before it.
async fn dial(at: SocketAddr) -> std::io::Result<TcpStream> {
    let stream = TcpStream::connect(at).await?;
    stream.set_nodelay(true)?;
    Ok(stream)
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
