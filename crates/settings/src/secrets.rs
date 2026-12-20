//! Secrets: a secret's file read by its rule ([`secret`], [`group_secret`]),
//! and the small helpers every crate needs: hex, the constant-time compare,
//! and random bytes from one source.

mod file;

pub use file::{group_mode_ok, group_secret, owner_mode_ok, secret};

use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};

/// A variable in industry's secrets: `INDUSTRY_` and upper case. Nothing
/// named so is ever pushed to a factory.
pub fn is_industry_env(s: &str) -> bool {
    s.strip_prefix("INDUSTRY_").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

/// The secrets `s` asks a person for and `has` does not hold, by name, in
/// init's order. An App secret counts as held under either spelling and is
/// named by the new one. The keys init makes itself are not among them.
pub fn unset(s: &crate::Settings, has: impl Fn(&str) -> bool) -> Vec<String> {
    use crate::AppSecret::{ClientId, ClientSecret, Key};
    let app = match (s.github, &s.workshop) {
        (None, _) => &[][..],
        (Some(_), None) => &[Key],
        (Some(_), Some(_)) => &[Key, ClientId, ClientSecret],
    };
    let app = app.iter().map(|a| a.names());
    let mut names: Vec<String> = app
        .filter(|both| !both.iter().any(|n| has(n)))
        .map(|[new, _]| new.to_owned())
        .collect();
    let servers = s.gateway.iter().flat_map(|g| g.servers.values().flatten());
    for token in servers.filter_map(|v| v.token_env.as_ref()) {
        if !has(token) && !names.contains(token) {
            names.push(token.clone());
        }
    }
    names
}

/// `bytes` as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(DIGITS[usize::from(b >> 4)]));
        s.push(char::from(DIGITS[usize::from(b & 0xf)]));
    }
    s
}

/// Whether two secrets are equal, in a time that says neither where they
/// differ nor how long either is: their hashes are compared, every byte.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    let (a, b) = (digest(&SHA256, a), digest(&SHA256, b));
    let diff = a
        .as_ref()
        .iter()
        .zip(b.as_ref())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// `N` random bytes from the system's secure source.
pub fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0u8; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "the system random source failed".to_owned())?;
    Ok(bytes)
}

/// 32 random bytes as hex: an id nobody can guess.
pub fn random_id() -> Result<String, String> {
    random::<32>().map(|b| hex(&b))
}
