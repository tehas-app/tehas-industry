//! The front of the workshop's host: the one place where a session of the
//! chat reads a factory's records, by the factory's name.

use std::net::IpAddr;

/// The port the front serves the factories on.
pub const FRONT_PORT: u16 = 80;

/// The name of the host's front that `url`, a factory's MCP URL, is read by
/// from the workshop: over http, on [`FRONT_PORT`] of `bridge`, the one place
/// a session reaches. The front knows a factory by its name, so the bare
/// address reads none. `find` looks a name up. Err says why not.
pub fn name_at_the_front(
    url: &str,
    bridge: IpAddr,
    find: impl FnOnce(&str) -> Vec<IpAddr>,
) -> Result<String, String> {
    let only = format!("a session reaches http on port {FRONT_PORT} of {bridge} alone");
    let at = url.strip_prefix("http://").unwrap_or_default();
    let at = at.split('/').next().unwrap_or_default();
    let host = at.strip_suffix(":80").unwrap_or(at);
    if host.is_empty() || host.contains(':') {
        return Err(format!(
            "its MCP URL is not http on port {FRONT_PORT}, and {only}"
        ));
    }
    if host.parse() == Ok(bridge) {
        return Err(format!(
            "its MCP URL has the address {bridge} and no name, by which the factory is known there"
        ));
    }
    let found = find(host);
    if found.is_empty() {
        return Err(format!("no address is found for {host}, and {only}"));
    }
    match found.iter().find(|a| **a != bridge) {
        None => Ok(host.to_owned()),
        Some(a) => Err(format!("{host} is at {a}, and {only}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_factory_is_read_at_the_front_by_its_name_alone() {
        let bridge = IpAddr::from([192, 0, 2, 1]);
        let at = |url: &str| name_at_the_front(url, bridge, |_| vec![bridge]);
        for url in ["http://a.lan/mcp", "http://a.lan:80/mcp"] {
            assert_eq!(at(url).as_deref(), Ok("a.lan"), "{url}");
        }
        let bare = at("http://192.0.2.1/mcp").unwrap_err();
        assert!(bare.contains("no name"), "{bare}");
        for url in ["https://a.lan/mcp", "http://a.lan:8080/mcp"] {
            assert!(at(url).is_err(), "{url}");
        }
    }
}
