//! One read of a factory's status over HTTPS, to see that what stands in its
//! record works. It writes nothing.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use redact::Secret;
use rustls::pki_types::UnixTime;
use rustls::time_provider::TimeProvider;
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::answers::Body;
use crate::client::{ANSWER_MOST, Ask, Client, Failure, REFUSAL_MOST};
use crate::commands::CertPin;
use crate::pin::Pinned;
use crate::record;
use crate::refusal::{Kind, Refusal};

/// Why a probe was not good. It holds no word of the other side's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProbeFault {
    /// Nothing answers: the port takes no connection, or closes each at once.
    Shut,
    /// It takes a connection and keeps it, and ends it before an answer began.
    Cut,
    /// The certificate shown is none of the pins, or was shown without its
    /// private key. No key was sent.
    WrongPin {
        seen: Option<CertPin>,
    },
    /// The certificate has passed its end by this host's clock. No key was
    /// sent.
    Ended,
    /// The factory does not take the key, with this HTTP status.
    KeyRefused(u16),
    /// It takes no key at all: its store of them is closed or cannot be read.
    NoKeys,
    /// It refused the read for another reason, with this HTTP status.
    Declined(u16),
    Busy,
    Slow,
    TooLarge,
    /// It answered, and that is no status of the read interface.
    NotUnderstood,
    /// It answered the status of another repository.
    OtherFactory,
    /// The address, the name or the key cannot be used. Nothing was sent.
    Unusable,
}

impl fmt::Display for ProbeFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProbeFault::Shut => f.write_str("its read port does not answer"),
            ProbeFault::Cut => f.write_str("its read port ends each connection without an answer"),
            ProbeFault::WrongPin { seen: Some(pin) } => write!(
                f,
                "its read port does not show the pinned certificate with its private key: \
                 the pin it shows is {}",
                pin.as_str()
            ),
            ProbeFault::WrongPin { seen: None } => {
                f.write_str("its read port shows a certificate that cannot be read")
            }
            ProbeFault::Ended => f.write_str("its certificate has passed its end"),
            ProbeFault::KeyRefused(status) => write!(f, "it refused the key ({status})"),
            ProbeFault::NoKeys => {
                f.write_str("it takes no key, as its store of the readers' keys cannot be used")
            }
            ProbeFault::Declined(status) => write!(f, "it refused the read ({status})"),
            ProbeFault::Busy => f.write_str("its read server is busy"),
            ProbeFault::Slow => f.write_str("its read server took too long"),
            ProbeFault::TooLarge => f.write_str("its read server's answer is too large"),
            ProbeFault::NotUnderstood => f.write_str("its read server's answer was not understood"),
            ProbeFault::OtherFactory => {
                f.write_str("its read server answers for another repository")
            }
            ProbeFault::Unusable => f.write_str("its address or its key cannot be used"),
        }
    }
}

impl std::error::Error for ProbeFault {}

impl From<Failure> for ProbeFault {
    fn from(e: Failure) -> Self {
        match e {
            Failure::Unusable(_) => ProbeFault::Unusable,
            Failure::NotReached => ProbeFault::Shut,
            Failure::NotThisFactory { seen, .. } => ProbeFault::WrongPin {
                seen: seen.as_ref().map(CertPin::of),
            },
            Failure::Ended(_) => ProbeFault::Ended,
            Failure::Refused(said) => ProbeFault::KeyRefused(said.status),
            Failure::Declined(said) => {
                let refusal = Refusal::read(said.status, &said.body, REFUSAL_MOST);
                match (refusal.kind, refusal.source) {
                    (Kind::NoSource, Some("keys")) => ProbeFault::NoKeys,
                    _ => ProbeFault::Declined(said.status),
                }
            }
            Failure::Busy => ProbeFault::Busy,
            Failure::TooLarge => ProbeFault::TooLarge,
            Failure::TooSlow => ProbeFault::Slow,
            Failure::NotUnderstood => ProbeFault::NotUnderstood,
        }
    }
}

/// The time that the host's clock gave, for the ends of the pins.
#[derive(Debug)]
struct At(DateTime<Utc>);

impl TimeProvider for At {
    fn current_time(&self) -> Option<UnixTime> {
        let since = u64::try_from(self.0.timestamp()).ok()?;
        Some(UnixTime::since_unix_epoch(Duration::from_secs(since)))
    }
}

/// How long a connection stands that counts as kept.
const KEEPS: Duration = Duration::from_secs(2);

/// Whether the read port at `at` takes a connection and keeps it for `within`. The part of
/// the server on the host takes each one, and closes it at once while nothing answers
/// behind it.
pub async fn takes(at: SocketAddr, within: Duration) -> bool {
    let Ok(Ok(stream)) = timeout(within, TcpStream::connect(at)).await else {
        return false;
    };
    // It speaks only after the client, so whatever comes here is its end.
    timeout(within, stream.peek(&mut [0])).await.is_err()
}

/// Reads the status of `factory` at `at` with `key`, where one of `pins` must
/// be shown and the status must be of `repo`.
pub(super) async fn probe(
    (factory, repo): (&str, &str),
    at: SocketAddr,
    pins: &[Pinned],
    key: &Secret,
    now: DateTime<Utc>,
) -> Result<(), ProbeFault> {
    let pins = pins.iter().map(Pinned::held).collect();
    let client = Client::with_clock(at, &record::host_name(factory), pins, Arc::new(At(now)))?;
    let bytes = match client.read(key, "/v1/status", Ask::Facts).await {
        // By the same look that a start and a confirm go by, so that a person is not sent
        // to one that finds nothing wrong.
        Err(Failure::NotReached) if takes(at, KEEPS).await => return Err(ProbeFault::Cut),
        read => read?,
    };
    let status = Body::new(&bytes, ANSWER_MOST).and_then(|body| body.status());
    let status = status.map_err(|_| ProbeFault::NotUnderstood)?;
    match status.repo {
        // The code host takes a name in any case of its letters.
        Some(own) if own.eq_ignore_ascii_case(repo) => Ok(()),
        Some(_) => Err(ProbeFault::OtherFactory),
        None => Err(ProbeFault::NotUnderstood),
    }
}
