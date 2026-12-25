//! The address a request's sign-in counts under. People reach the workshop
//! through the host's proxy, which writes the address each came from into
//! [`CALLER_HEADER`] over whatever the request held, and its word beside it.
//! The address is for the count alone. By the word a site's name is taken
//! too: the proxy serves whole names of its own list alone. The word gives no
//! right: who a person is and what they may do is asked as without it
//! ([`CALLER_WORD`]).

use std::net::{IpAddr, Ipv4Addr};

use axum::http::{Extensions, HeaderMap, HeaderValue};
use settings::bridge::{CALLER_HEADER, CALLER_WORD};
use settings::secrets::same;
use workshop_auth::Caller;

/// The host's proxy: where its connections come from, and its word.
pub(super) struct Proxy {
    pub(super) ip: Ipv4Addr,
    pub(super) word: redact::Secret,
}

/// [`of`]'s answer, put on the request by the accept loop: the caller, and
/// whether the request came through the proxy, from its address and with its
/// word, so that its `Host` is one of the names the proxy serves.
#[derive(Clone, Copy, Default)]
pub(super) struct CameFrom(pub(super) Option<Caller>, pub(super) bool);

/// What the accept loop put on the request: without it, nothing is known.
pub(super) fn came(request: &Extensions) -> CameFrom {
    request.get::<CameFrom>().copied().unwrap_or_default()
}

/// The caller the accept loop put on the request.
pub(super) fn on(request: &Extensions) -> Option<Caller> {
    came(request).0
}

/// Whom a request on a connection from `peer` counts under. The header is
/// read from the proxy's own address with the proxy's word alone, and only
/// as one value that is one address; else it is `peer`'s. Both headers are
/// taken off the request, so nothing behind this sees them.
///
/// No caller where many people share one address and nothing tells them apart, so
/// no share of one address may hold them: the proxy named itself, as with
/// another proxy on the host before it, or no proxy is known.
pub(super) fn of(peer: IpAddr, headers: &mut HeaderMap, proxy: Option<&Proxy>) -> CameFrom {
    let named = one(headers, CALLER_HEADER);
    let word = one(headers, CALLER_WORD);
    let Some(proxy) = proxy else {
        return CameFrom::default();
    };
    let ip = IpAddr::V4(proxy.ip);
    let peer = peer.to_canonical();
    if peer != ip || !word.is_some_and(|w| same(w.as_bytes(), proxy.word.expose().as_bytes())) {
        return CameFrom(Some(peer.into()), false);
    }
    let named = named.and_then(|v| v.to_str().ok()?.parse::<IpAddr>().ok());
    let caller = match named.map(|named| named.to_canonical()) {
        Some(named) if named == ip => None,
        Some(named) => Some(named.into()),
        None => Some(peer.into()),
    };
    CameFrom(caller, true)
}

/// The one value of the header `name`, taken off the request with any other.
fn one(headers: &mut HeaderMap, name: &str) -> Option<HeaderValue> {
    let many = headers.get_all(name).iter().count();
    headers.remove(name).filter(|_| many == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever reads the request after the count finds neither header, with
    /// a proxy known and without, so none goes on to another program.
    #[test]
    fn both_headers_end_at_the_count() {
        let word = redact::Secret::new("5ecre7");
        let ip = Ipv4Addr::LOCALHOST;
        for proxy in [None, Some(&Proxy { ip, word })] {
            let mut headers = HeaderMap::new();
            for name in [CALLER_HEADER, CALLER_WORD, "x-other"] {
                headers.append(name, HeaderValue::from_static("5ecre7"));
                headers.append(name, HeaderValue::from_static("203.0.113.7"));
            }
            of(ip.into(), &mut headers, proxy);
            assert_eq!(headers.len(), 2, "{headers:?}");
            assert!(headers.contains_key("x-other"));
        }
    }
}
