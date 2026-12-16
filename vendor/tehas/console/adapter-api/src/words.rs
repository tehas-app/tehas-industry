//! The words that travel on the wire, owned by the caller's half: the
//! fault, the cause, the stamp, the keys and the checks. `http::wire`
//! re-exports them, so the gate and the host keep their paths.

use std::fmt;
use std::net::IpAddr;
use std::time::Instant;

use tehas_ports::{Sent, Token};

/// What core sent with the port call in flight beside its token (spec
/// 5.2, 5.4 and 10.4): the call's request id, the calling socket's
/// permission bound as pairs of permission and level, and the addresses
/// core resolved, by name. The gate puts it on each request of the call.
/// The default is that nothing came.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub request: Option<[u8; 16]>,
    pub bound: Option<Vec<(String, String)>>,
    pub resolved: Vec<(String, Vec<IpAddr>)>,
}

/// Whether `name` is a host name as the upstream path takes one: the
/// name core resolves an address under, and the name of the upstream the
/// host is set to, so the two can never disagree. 1 to 253 bytes of
/// labels split by dots, each 1 to 63 lower case letters, digits and
/// hyphens, none beginning or ending with a hyphen; the last label is
/// neither all digits nor `0x` followed by hex digits only, none
/// included, so an address of four, as the URL host parser reads one, is
/// no name. A single label is one.
pub fn dns_name(name: &str) -> bool {
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    (1..=253).contains(&name.len())
        && name.split('.').all(label)
        && name.rsplit('.').next().is_some_and(|last| !number(last))
}

/// The addresses no upstream answers at: the unspecified, a multicast
/// one and the broadcast, in their canonical form, where an address of
/// four written in six is the address of four. The host's reader of a
/// call's addresses holds a name carrying one as unreadable; the
/// factory's lender drops them from an answer before it sends one, and
/// the client dials none.
pub fn unservable(a: IpAddr) -> bool {
    let a = a.to_canonical();
    a.is_unspecified() || a.is_multicast() || matches!(a, IpAddr::V4(v4) if v4.is_broadcast())
}

/// Whether the URL host parser reads `label` as a number: all digits, or
/// `0x` followed by lower case hex digits only, none included.
fn number(label: &str) -> bool {
    let hex = |l: &str| {
        l.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    match label.strip_prefix("0x") {
        Some(rest) => hex(rest),
        None => label.bytes().all(|b| b.is_ascii_digit()),
    }
}

/// Why the wire has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The deadline passed.
    Timeout(Sent),
    /// No connection, or it broke.
    Unavailable(Sent),
    /// The body passed `Outgoing::answer`.
    TooLarge,
    /// The upstream path failed, for the named cause (spec 5.2, 10.4,
    /// 10.7). `Sent::No` only where the failure came before the request's
    /// first byte left the host: a handshake that failed, a local
    /// certificate missing or expired, no address, a request that could
    /// not be formed, or a connection refused. The handshake is no
    /// request byte. After the first byte every fault is `Sent::Maybe`.
    Upstream(Sent, Cause),
}

/// Why the upstream path failed. Its text is the host's own words, never
/// a word the upstream wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The upstream's key is none of the pinned set.
    KeyMismatch,
    /// The factory's client certificate is missing.
    CertificateMissing,
    /// The factory's client certificate has expired.
    CertificateExpired,
    /// The upstream refused the factory's client certificate.
    CertificateRefused,
    /// No connection to the upstream, or it broke.
    Down,
    /// The call brought no address for the upstream.
    NoAddress,
    /// The request lacked what the upstream needs to take it, or the
    /// upstream refused its form (`protocol`).
    Unformed,
    /// The upstream refused the destination.
    Destination,
    /// The upstream does not serve the request.
    NotServed,
    /// The upstream is busy.
    Busy,
    /// The upstream could not reach the supplier.
    Supplier,
    /// The factory's mint through the upstream failed.
    MintFailed,
    /// Any other error the upstream named, or an answer the host cannot
    /// read.
    Other,
}

/// The answer header an upstream names its own error in.
const UPSTREAM_ERROR: &str = "tehas-upstream-error";

impl Cause {
    /// The cause an answer names in its upstream error header, found by
    /// name in any case; None where it names none. The word is read
    /// trimmed and in lower case, and a word the host does not know is
    /// `Other`. The words of the mint's own route name the mint's own
    /// cause there alone, and are read by the mint, not here.
    pub fn named(headers: &[(String, String)]) -> Option<Cause> {
        let (_, word) = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(UPSTREAM_ERROR))?;
        let word = word.trim();
        if !word.is_ascii() {
            return Some(Cause::Other);
        }
        Some(match word.to_ascii_lowercase().as_str() {
            "busy" => Cause::Busy,
            "not-served" => Cause::NotServed,
            "destination" => Cause::Destination,
            "protocol" => Cause::Unformed,
            "timeout" | "resolve" | "address" | "connect" | "tls" | "answer" | "encoding"
            | "body-cap" => Cause::Supplier,
            _ => Cause::Other,
        })
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Cause::KeyMismatch => "upstream key mismatch",
            Cause::CertificateMissing => "client certificate missing",
            Cause::CertificateExpired => "client certificate expired",
            Cause::CertificateRefused => "client certificate refused",
            Cause::Down => "upstream down",
            Cause::NoAddress => "upstream address missing",
            Cause::Unformed => "upstream request unformed",
            Cause::Destination => "upstream refused the destination",
            Cause::NotServed => "upstream does not serve it",
            Cause::Busy => "upstream busy",
            Cause::Supplier => "upstream could not reach the supplier",
            Cause::MintFailed => "mint failed",
            Cause::Other => "upstream error",
        })
    }
}

/// Where the gate takes the factory's credential from: core, over the
/// caller's socket, for the port call in flight. The gate asks at each
/// hop that needs the token and keeps it no longer than that hop: keys
/// that keep a token between hops keep it themselves.
pub trait Keys {
    /// The factory's token for the port call `call`; None when core has
    /// none to give. `by` is when the request it goes with must leave: a
    /// renewal waits no longer than that.
    fn factory(&mut self, call: &str, by: Instant) -> Option<Token>;
    /// Whether `bytes` hold a secret the host keeps, the factory's
    /// tokens the keys gave among them.
    fn secret_in(&self, bytes: &[u8]) -> bool;
    /// What core sent with the port call in flight beside its token.
    fn stamp(&self) -> Stamp {
        Stamp::default()
    }
    /// The call in flight failed on the upstream path for `cause`.
    fn failed(&mut self, _cause: Cause) {}
}
