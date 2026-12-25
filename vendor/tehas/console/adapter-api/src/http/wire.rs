//! The gate's edges: the wire a built request goes out on, the keys it
//! takes a credential from, and the record of each request. The adapter
//! host (spec 10.5) implements the wire over its egress connection and the
//! keys over core's socket; the tests implement both in memory.

use std::net::IpAddr;
use std::time::{Duration, Instant, SystemTime};

use tehas_ports::{Sent, Token};
use url::Url;

use super::grant::Credential;
use crate::bindings::tehas::adapter::http::Rule;

pub use crate::words::{dns_name, unservable, Cause, Fault, Keys, Stamp};

/// A request the gate built, ready for the wire. Its `Debug` names no
/// credential, and the URL holds the query, so neither is ever logged.
pub struct Outgoing<'a> {
    /// The granted origin's id.
    pub origin: &'a str,
    pub method: &'a str,
    pub url: &'a Url,
    /// The adapter's headers, each on the allow-list.
    pub headers: &'a [(String, String)],
    /// Attached by the wire as `Authorization: Bearer`, never logged. On
    /// the upstream path it is Some only in the class `Person`.
    pub credential: Option<&'a Token>,
    pub body: Option<&'a [u8]>,
    /// When the wire stops waiting.
    pub deadline: Instant,
    /// The most bytes of the answer's body the wire reads.
    pub answer: u32,
    /// The hop's class: the credential the gate gives this hop, so `None`
    /// off the call's first origin or on an origin of no credential,
    /// never the port method's own word.
    pub class: Credential,
    /// The port method the request serves.
    pub call: &'a str,
    /// `deadline` on the wall clock, read as the hop is built.
    pub until: SystemTime,
    /// Core's id of the port call, the same on every hop of it; None
    /// where the call frame brought none.
    pub request: Option<&'a [u8; 16]>,
    /// The calling socket's permission bound, as core sent it with the
    /// call: Some only in the class `Factory`.
    pub bound: Option<&'a [(String, String)]>,
    /// The part of `bound` the same request may go under where the upstream
    /// refuses `bound` itself ([`crate::stamp::narrower`]). None where it goes
    /// under no other, and always on the direct path.
    pub narrower: Option<&'a [(String, String)]>,
    /// The addresses core resolved for the call, by name: the wire
    /// resolves nothing itself.
    pub resolved: &'a [(String, Vec<IpAddr>)],
}

/// What came back on the wire.
pub struct Incoming {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The address the wire connected to.
    pub peer: Option<IpAddr>,
}

/// The way out: the egress connection of the adapter host.
pub trait Wire {
    /// One request out and its answer back. A wire to an upstream says
    /// `Sent::No` only before the request's first byte reached the
    /// connection (see `Fault::Upstream`), and returns every answer as it
    /// came, its headers whole: the gate reads the upstream's error.
    fn send(&mut self, out: &Outgoing<'_>) -> Result<Incoming, Fault>;
    /// As `send`, the body of a 200 answer streamed into `into` as it
    /// comes: at most `limit` bytes, and the returned `Incoming` then
    /// carries an empty body, its bytes being the ones that reached
    /// `into`. Every other answer is read as `send` reads it and writes
    /// nothing into `into`. A body past `limit` answers `Fault::TooLarge`,
    /// and what reached `into` stays written: the caller holds the file
    /// only where the answer says it is whole, so a stream cut short is
    /// never read as a file. A wire whose connection reads the answer as
    /// it comes streams it; the default reads it whole first, which is
    /// what a wire without a streaming connection can do. A writer that
    /// will not take the bytes is `Fault::Unavailable` with the call
    /// maybe sent: the gate keeps the refusal of the writer itself.
    fn send_into(
        &mut self,
        out: &Outgoing<'_>,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Result<Incoming, Fault> {
        let mut answer = self.send(out)?;
        if answer.status != 200 {
            return Ok(answer);
        }
        if u64::try_from(answer.body.len()).map_or(true, |n| n > limit) {
            return Err(Fault::TooLarge);
        }
        let body = std::mem::take(&mut answer.body);
        std::io::Write::write_all(into, &body).map_err(|_| Fault::Unavailable(Sent::Maybe))?;
        Ok(answer)
    }
    /// Whether the wire sends through an upstream (spec 10.4) rather than
    /// to the supplier directly. Every wire says which.
    fn upstream(&self) -> bool;
}

/// What became of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// It went out, and an answer came.
    Answered,
    /// The gate refused it before its first byte.
    Refused(Rule),
    /// It went out, and the gate refused its answer or the next hop: the
    /// adapter was told `refused-after-send`.
    RefusedAfterSend(Rule),
    /// The gate let it go and the wire failed, or held it before the wire
    /// for want of what the upstream needs.
    Failed(Fault),
    /// It was not sent: the deadline, the credential, the paging limit,
    /// the budget, or the first request past the pass's unsent requests
    /// (`Limits::unsent`).
    Held,
}

/// The record of one request (spec 10.3): never its query, a header value,
/// a body or a credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub at: SystemTime,
    pub plugin: String,
    pub instance: String,
    /// The port method it served; empty with no call in flight.
    pub call: String,
    /// The destination id the adapter named.
    pub origin: String,
    pub method: String,
    /// The path, encoded, without its query; the template where the path
    /// was not built.
    pub path: String,
    pub peer: Option<IpAddr>,
    pub decision: Decision,
    /// Core's id of the port call the request served.
    pub request: Option<[u8; 16]>,
    pub status: Option<u16>,
    pub sent: u64,
    pub got: u64,
    pub took: Duration,
}
