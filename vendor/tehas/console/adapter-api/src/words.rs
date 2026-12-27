//! The words that travel on the wire, owned by the caller's half: the
//! fault, the cause, the stamp, the keys and the checks. `http::wire`
//! re-exports them, so the gate and the host keep their paths.

use std::fmt;
use std::net::IpAddr;
use std::time::Instant;

use tehas_ports::{Scope, Sent, Token};

use crate::sockets::Port;

/// What core sent with the port call in flight beside its token (spec
/// 5.2, 5.4 and 10.4): the call's request id, the calling socket's scope,
/// one word, the port the call asks, and the addresses core resolved, by
/// name. The gate puts it on each request of the call, the scope and the
/// port as the one bound they have ([`crate::stamp::bound`]). The default
/// is that nothing came.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub request: Option<[u8; 16]>,
    pub scope: Option<Scope>,
    pub port: Option<Port>,
    pub resolved: Vec<(String, Vec<IpAddr>)>,
}

/// The scope as the frame words it, or None for a scope no frame carries:
/// [`scope_of`] reads these words back, and nothing else names a scope.
pub fn scope_word(scope: Scope) -> Option<&'static str> {
    Some(match scope {
        Scope::Full => "full",
        Scope::Cycle => "cycle",
        Scope::CycleMerge => "cycle-merge",
        Scope::Session => "session",
        Scope::Read => "read",
        Scope::Files => "files",
        Scope::Agent => "agent",
        // Unknown and any scope added later travel on no frame.
        _ => return None,
    })
}

/// The scope a frame's word names, or None for a word that names none.
pub fn scope_of(word: &str) -> Option<Scope> {
    Some(match word {
        "full" => Scope::Full,
        "cycle" => Scope::Cycle,
        "cycle-merge" => Scope::CycleMerge,
        "session" => Scope::Session,
        "read" => Scope::Read,
        "files" => Scope::Files,
        "agent" => Scope::Agent,
        _ => return None,
    })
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
    /// The App is not installed on the project the call asks of
    /// (`absent`).
    NotInstalled,
    /// The App is installed and may not do what the call asks (`scope`,
    /// `permissions`, `code`).
    NotAllowed,
    /// The upstream mints nothing for the scope word of a container's call:
    /// it does not know the word yet ([`Cause::named_for`]).
    ScopeNotServed,
    /// As [`Cause::ScopeNotServed`], of a call another request of which the
    /// upstream took: the call may have done part of its work.
    ScopeCut,
    /// The upstream does not serve the request.
    NotServed,
    /// The upstream does not take a stored query of this release (`board`):
    /// it is older than the release, or knows the query with another text.
    /// The gate alone says it, of such a query (`http::upstream_fault`):
    /// [`Cause::named`] reads the word as `Other`.
    Query,
    /// The industry does not know a stored query the host has just held to
    /// its own release (`unknown-query`): it is of an older release. The gate
    /// alone says it, as [`Cause::Query`].
    UnknownQuery,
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
    /// `Other`. The site's refusal words name the two true causes here:
    /// `absent` the App's absence from the project, `scope`,
    /// `permissions` and `code` a refusal of the ask. The words of the
    /// mint's own route name the mint's own cause there alone, and are
    /// read by the mint, not here.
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
            "absent" => Cause::NotInstalled,
            "scope" | "permissions" | "code" => Cause::NotAllowed,
            "protocol" => Cause::Unformed,
            "timeout" | "resolve" | "address" | "connect" | "tls" | "answer" | "encoding"
            | "body-cap" => Cause::Supplier,
            _ => Cause::Other,
        })
    }

    /// [`Cause::named`] for the port call `stamp` came with: the word
    /// `scope` on a container's call is an upstream that does not know the
    /// call's own scope word yet, which updating it mends and no grant of
    /// the App does.
    pub fn named_for(headers: &[(String, String)], stamp: &Stamp) -> Option<Cause> {
        let cause = Cause::named(headers)?;
        let container = stamp
            .scope
            .is_some_and(|scope| crate::stamp::of_container(scope, stamp.port));
        let refused = container
            && headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(UPSTREAM_ERROR))
                .is_some_and(|(_, word)| word.trim().eq_ignore_ascii_case("scope"));
        Some(if refused {
            Cause::ScopeNotServed
        } else {
            cause
        })
    }

    /// Whether the cause is a stored query that the upstream did not take:
    /// updating the industry mends it, and nothing else does.
    pub(crate) fn of_a_query(self) -> bool {
        matches!(self, Cause::Query | Cause::UnknownQuery)
    }

    /// Whether the cause is a refusal of the ask and no failure of the
    /// way out: the App is not installed on the project, may not do
    /// this, or the upstream does not know the scope word. A call that
    /// failed for one ends `Forbidden`, and asking again changes nothing
    /// until a person acts.
    pub fn refuses(self) -> bool {
        matches!(
            self,
            Cause::NotInstalled | Cause::NotAllowed | Cause::ScopeNotServed | Cause::ScopeCut
        )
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
            Cause::NotInstalled => "the app is not installed on this project",
            Cause::NotAllowed => "the app is installed and may not do this",
            Cause::ScopeNotServed => "the upstream does not serve this call yet",
            Cause::ScopeCut => "the upstream served a part of this call alone",
            Cause::NotServed => "upstream does not serve it",
            Cause::Query => {
                "industry's gateway does not take a query of this release: update industry"
            }
            Cause::UnknownQuery => tehas_ports::UNKNOWN_QUERY,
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
    /// The length of the longest secret `secret_in` answers true for, so
    /// a stream checker knows how many bytes to hold back at its tail:
    /// a secret of this length may begin that far before it is read.
    /// Every keys names its own: keys that keep no secret name zero by
    /// their own word, and a forgotten one does not compile.
    fn longest_secret(&self) -> usize;
    /// What core sent with the port call in flight beside its token.
    fn stamp(&self) -> Stamp {
        Stamp::default()
    }
    /// The call in flight failed on the upstream path for `cause`.
    fn failed(&mut self, _cause: Cause) {}
    /// The App's assertion, signed now by the caller's holder and asked
    /// over its own connection, for a row of the credential ports that
    /// signs with it: None where the keys' caller has no holder or
    /// refuses. Asked once a call, inside a credential call alone, on
    /// the keys' own connection (tehas-app/tehas-factory#5179).
    fn app(&mut self, _by: Instant) -> Option<Token> {
        None
    }
    /// The App's client, from the caller's holder, for the exchange
    /// row alone: None where the caller has no holder or refuses. Once
    /// a call, as the assertion is.
    fn client(&mut self, _by: Instant) -> Option<tehas_ports::Client> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{scope_of, scope_word, Cause, Port, Stamp};
    use tehas_ports::Scope;

    /// Each word names one scope and reads back as the very scope it
    /// names; a word outside the table, and a scope of no word, answer
    /// nothing.
    #[test]
    fn a_scope_word_reads_back_as_its_scope() {
        for scope in [
            Scope::Full,
            Scope::Cycle,
            Scope::CycleMerge,
            Scope::Session,
            Scope::Read,
            Scope::Files,
            Scope::Agent,
        ] {
            let word = scope_word(scope).expect("a word");
            assert_eq!(scope_of(word), Some(scope), "{word}");
            assert!(
                word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{word} travels as it reads"
            );
        }
        assert_eq!(scope_word(Scope::Unknown), None, "no word for Unknown");
        for word in ["", "nope", "READ", "read write"] {
            assert_eq!(scope_of(word), None, "{word:?} names no scope");
        }
    }

    /// An upstream's `scope` on a container's call says that it does not
    /// know the call's word yet; on any other scope's, and for every other
    /// word, the cause is what it was.
    #[test]
    fn a_containers_scope_refused_is_a_word_the_upstream_does_not_know() {
        let header = |word: &str| vec![("Tehas-Upstream-Error".to_string(), word.to_string())];
        let on = |word, scope, port| {
            let stamp = Stamp {
                scope,
                port: Some(port),
                ..Stamp::default()
            };
            Cause::named_for(&header(word), &stamp)
        };
        let named = |word, scope| on(word, scope, Port::CodeHost);
        let not_served = Some(Cause::ScopeNotServed);
        for scope in [Scope::Cycle, Scope::CycleMerge, Scope::Session] {
            assert_eq!(named(" Scope ", Some(scope)), not_served, "{scope:?}");
        }
        for scope in [Scope::Full, Scope::Agent, Scope::Read, Scope::Files] {
            assert_eq!(named("scope", Some(scope)), Some(Cause::NotAllowed));
        }
        assert_eq!(named("scope", None), Some(Cause::NotAllowed));
        for port in [Port::Site, Port::Mint, Port::Credential] {
            let got = on("scope", Some(Scope::Cycle), port);
            assert_eq!(got, Some(Cause::NotAllowed), "{port:?}");
        }
        for word in ["permissions", "code", "absent", "busy", "not-served", "x"] {
            assert_eq!(
                named(word, Some(Scope::Cycle)),
                Cause::named(&header(word)),
                "{word}"
            );
        }
        assert_eq!(Cause::named_for(&[], &Stamp::default()), None);
        assert!(Cause::ScopeNotServed.refuses());
        assert_eq!(
            Cause::ScopeNotServed.to_string(),
            "the upstream does not serve this call yet"
        );
    }
}
