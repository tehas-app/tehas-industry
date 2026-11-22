//! Where a key may travel: the one rule for every URL industry sends a key
//! or a token to (issues #1080, #1082, #1083, #1179).
//!
//! A key goes over `https://` to any host. Over plain `http://` it goes only
//! to a local address:
//!
//! - this machine: a loopback address, or the name `localhost`;
//! - a private network: an address of the RFC 1918 ranges (the Incus bridge
//!   is one), of the shared range of RFC 6598 (the one a tailnet hands out),
//!   or an IPv6 unique local address (RFC 4193);
//! - an address of a documentation range (RFC 5737, RFC 3849). No network
//!   routes one, so the examples and the tests stand one in for the bridge,
//!   as this repository names no private address (`scripts/check-generic.sh`);
//! - a name under the landing site's suffix, when `[workshop] url` is
//!   `http://industry.<suffix>`. The host's Caddy serves those names in plain
//!   http on the bridge (`host/names.rs`), and the factories' MCP servers are
//!   read there (`http://<factory>.<suffix>/mcp`). The operator who serves
//!   the landing site's sign-in over plain http has already said that suffix
//!   is a local zone.
//!
//! Nothing else is local: not a link-local address (a cloud's metadata
//! service is one), not the unspecified address, not a name under a public
//! domain.
//!
//! The settings check a URL by its text, with [`Names::Under`], so `industry
//! settings check` finds a bad one on any machine. A program that holds a
//! key checks it again where it connects: the connector ([`crate::https`])
//! sends plain http only to an address [`is_local_ip`] takes, after the name lookup, so
//! a local name that the DNS points elsewhere is refused too. A program
//! checks a URL it is given with [`Names::AtConnect`], which leaves a name to
//! that connector.

use std::net::IpAddr;

/// The landing site's name, settings' `INDUSTRY_NAME`, whose tests hold the
/// two the same: net depends on no settings.
const INDUSTRY_NAME: &str = "industry";

/// How a plain-http name is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names<'a> {
    /// By its text: local when it is `localhost` or under this suffix, the
    /// one [`local_suffix`] gives.
    Under(Option<&'a str>),
    /// Where the connection is made: the connector looks the name up and
    /// sends nothing unless every address it uses is local.
    AtConnect,
}

/// Whether `ip` is local, as the module says: loopback, a private network
/// or a documentation range.
pub fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            let shared = a == 100 && (b & 0xc0) == 64;
            let documentation = matches!((a, b, c), (192, 0, 2) | (198, 51, 100) | (203, 0, 113));
            v4.is_loopback() || v4.is_private() || shared || documentation
        }
        IpAddr::V6(v6) => {
            let [first, second, ..] = v6.segments();
            v6.is_loopback()
                || (first & 0xfe00) == 0xfc00
                || (first, second) == (0x2001, 0x0db8)
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_local_ip(IpAddr::V4(v4)))
        }
    }
}

/// The suffix whose names are local: what follows `industry.` in a plain
/// `http://` `[workshop] url`, without its port. None for an https landing
/// site or none at all: then no name but `localhost` is.
pub fn local_suffix(workshop_url: Option<&str>) -> Option<&str> {
    let rest = workshop_url?
        .strip_prefix("http://")?
        .strip_prefix(INDUSTRY_NAME)?
        .strip_prefix('.')?;
    let suffix = rest.split([':', '/']).next().unwrap_or("");
    (!suffix.is_empty()).then_some(suffix)
}

/// A model server's URL: http(s), with a host, and no user or query, so no
/// token rides in it.
pub fn is_server_url(s: &str) -> bool {
    let Some(rest) = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    !authority.is_empty()
        && !authority.contains('@')
        && !s.contains('?')
        && !s.contains('#')
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The host of an http(s) URL, without its port and an IPv6 literal's
/// brackets. None when the URL has no host.
fn host_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']')?.0,
        None => authority.split(':').next().unwrap_or(""),
    };
    (!host.is_empty()).then_some(host)
}

/// What is wrong with sending a key to `url`, or None when it may go there.
/// The words name the fix. `url` is first held to [`is_server_url`]:
/// no user, query or fragment, so no key rides in the URL itself.
pub fn problem(url: &str, names: Names) -> Option<String> {
    if !is_server_url(url) {
        return Some(format!(
            "{url:?} is not an http(s) URL without a user or a query"
        ));
    }
    if url.starts_with("https://") {
        return None;
    }
    let Some(host) = host_of(url).map(str::to_ascii_lowercase) else {
        return Some(format!("{url:?} has no host"));
    };
    let local = match (host.parse::<IpAddr>(), names) {
        (Ok(ip), _) => is_local_ip(ip),
        (Err(_), _) if host == "localhost" => true,
        (Err(_), Names::AtConnect) => true,
        (Err(_), Names::Under(suffix)) => suffix.is_some_and(|s| {
            host.strip_suffix(&s.to_ascii_lowercase())
                .is_some_and(|h| h.len() > 1 && h.ends_with('.'))
        }),
    };
    (!local).then(|| {
        format!(
            "{url:?} sends a key over plain http to {host}, which is not local; use https, \
             or a loopback or private address, or a name under the landing site's suffix \
             when [workshop] url is http"
        )
    })
}
