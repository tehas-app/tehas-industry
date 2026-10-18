//! The proxy's cookies. Each name gets its own: host-only, with the
//! `__Host-` prefix, so a preview's script on another name of the domain
//! cannot set or overwrite one (cookie tossing).

/// A dashboard's, preview's or Protolab name's session.
pub const SESSION: &str = "__Host-industry";
/// The sign-in service's own session, at `login.<domain>`.
pub const LOGIN_SESSION: &str = "__Host-industry-login";
/// Every cookie of the proxy starts with this; none of them reaches a
/// factory.
const PREFIX: &str = "__Host-industry";

/// A `Set-Cookie` value. `__Host-` requires Secure, Path=/ and no Domain.
pub fn set(name: &str, value: &str, max_age: i64) -> String {
    format!("{name}={value}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={max_age}")
}

/// A `Set-Cookie` value that removes the cookie.
pub fn clear(name: &str) -> String {
    set(name, "", 0)
}

fn pairs(header: &str) -> impl Iterator<Item = (&str, &str)> {
    header.split(';').filter_map(|p| {
        let (n, v) = p.split_once('=')?;
        Some((n.trim(), v.trim()))
    })
}

/// Every value the `Cookie` headers give `name`.
pub fn values<'a>(headers: impl Iterator<Item = &'a str>, name: &str) -> Vec<String> {
    headers
        .flat_map(pairs)
        .filter(|(n, _)| *n == name)
        .map(|(_, v)| v.to_owned())
        .collect()
}

fn ours(name: &str) -> bool {
    name.starts_with(PREFIX)
}

/// A `Cookie` header without the proxy's cookies, or None when nothing is
/// left of it.
pub fn strip(header: &str) -> Option<String> {
    let kept: Vec<&str> = header
        .split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .filter(|p| !ours(p.split_once('=').map_or(*p, |(n, _)| n).trim()))
        .collect();
    (!kept.is_empty()).then(|| kept.join("; "))
}

/// Whether a factory's `Set-Cookie` would set one of the proxy's cookies.
pub fn sets_ours(set_cookie: &str) -> bool {
    set_cookie
        .split_once('=')
        .is_some_and(|(n, _)| ours(n.trim()))
}
