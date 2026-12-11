//! The upstream a factory is given for the gateway's adapter listener
//! (#1773): the two lines of its instance.env, `TEHAS_ADAPTER_UPSTREAM`,
//! the listener's host name and port as an https address, and
//! `TEHAS_ADAPTER_UPSTREAM_SPKI`, the sha256 of the listener's server key,
//! the current and, before a rotation, the next. A factory pins the
//! gateway by that set and the name (the owner's ruling on #1773 of
//! 2026-11-25).
//!
//! The factory's rule for each value is copied here as it is in
//! tehas-app/tehas-factory#4665 (its `console/core/src/settings/rules.rs`),
//! and industry checks what it writes against the copy, so it never writes
//! a value the factory refuses. `upstream_tests.rs` holds the factory's
//! examples, row for row.

use std::path::Path;

use crate::Settings;

/// The key of the listener's address in a factory's instance.env.
const UPSTREAM: &str = "TEHAS_ADAPTER_UPSTREAM";
/// The key of the listener's pins in a factory's instance.env.
const UPSTREAM_SPKI: &str = "TEHAS_ADAPTER_UPSTREAM_SPKI";
/// The port an https address leaves out.
const HTTPS_PORT: u16 = 443;

/// The upstream a factory must be given for the gateway's adapter
/// listener, as the two exact lines of its instance.env:
/// `TEHAS_ADAPTER_UPSTREAM=https://<adapter_name>[:<port>]` and
/// `TEHAS_ADAPTER_UPSTREAM_SPKI=<current>[ <next>]`, the port that of
/// `adapter_listen` (left out when it is 443) and the pins those of
/// `adapter_cert` and `adapter_cert_next`. A refusal names what is
/// missing: no `[gateway]`, no listener, or a listener without a name.
pub fn adapter_upstream(s: &Settings) -> Result<[String; 2], String> {
    let no_listener = "there is no adapter listener to give a factory";
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| format!("industry.toml has no [gateway]: {no_listener}"))?;
    let listen = g
        .adapter_listen
        .ok_or_else(|| format!("industry.toml: gateway has no adapter_listen: {no_listener}"))?;
    let name = g.adapter_name.as_deref().ok_or_else(|| {
        "industry.toml: gateway adapter_listen is set without adapter_name: a factory reaches the adapter listener by a host name, never an address"
            .to_owned()
    })?;
    let upstream = upstream_value(name, listen.port())?;
    let pins = pins_value(&g.adapter_server_spki)?;
    Ok([
        format!("{UPSTREAM}={upstream}"),
        format!("{UPSTREAM_SPKI}={pins}"),
    ])
}

/// The sha256 of a certificate's subject public key, the whole DER of its
/// `SubjectPublicKeyInfo` (the pin a factory holds of the gateway, and the
/// gateway of a factory). None for a certificate, DER, that does not parse.
pub fn spki_sha256(cert: &[u8]) -> Option<[u8; 32]> {
    let der = rustls_pki_types::CertificateDer::from(cert);
    let parsed = webpki::EndEntityCert::try_from(&der).ok()?;
    let digest = ring::digest::digest(
        &ring::digest::SHA256,
        parsed.subject_public_key_info().as_ref(),
    );
    digest.as_ref().try_into().ok()
}

/// What the load reads of a server certificate: the sha256 of its key, and
/// whether it names `host`. The certificate is the first in the PEM file at
/// `path`, the one the listener shows first. `Err` says why it cannot be
/// read, without the key, which the file never holds.
pub(crate) fn server_cert(path: &Path, host: &str) -> Result<([u8; 32], Names), String> {
    use rustls_pki_types::CertificateDer;
    use rustls_pki_types::pem::PemObject;
    let pem = std::fs::read(path).map_err(|e| e.to_string())?;
    let first = CertificateDer::pem_slice_iter(&pem)
        .next()
        .ok_or("no certificate in it")?
        .map_err(|e| e.to_string())?;
    let parsed = webpki::EndEntityCert::try_from(&first)
        .map_err(|e| format!("its first certificate does not parse: {e}"))?;
    let pin = spki_sha256(&first).ok_or("its first certificate does not parse")?;
    let mut exact = false;
    let mut wildcard = false;
    for name in parsed.valid_dns_names() {
        match name.strip_prefix("*.") {
            Some(parent) => {
                wildcard |= host
                    .split_once('.')
                    .is_some_and(|(_, rest)| rest.eq_ignore_ascii_case(parent));
            }
            None => exact |= name.eq_ignore_ascii_case(host),
        }
    }
    let names = if wildcard {
        Names::Wildcard
    } else if exact {
        Names::Exact
    } else {
        Names::None
    };
    Ok((pin, names))
}

/// How a server certificate's subject alternative names hold the host: a
/// dNSName equal to it, a wildcard over it, or neither. A common name is
/// never read, as no client of today reads one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Names {
    Exact,
    Wildcard,
    None,
}

/// The address a factory is given for `host` and `port`, written as the
/// factory's rule takes it: `https://<host>`, with `:<port>` unless it is
/// 443. A host or a port the rule refuses is refused here, before anything
/// is written.
pub(crate) fn upstream_value(host: &str, port: u16) -> Result<String, String> {
    if !is_host_name(host) {
        return Err(format!(
            "{host:?} is not a lower case host name, which a factory refuses as its upstream"
        ));
    }
    if port == 0 {
        return Err("port 0, which a factory refuses as its upstream's".to_owned());
    }
    let value = if port == HTTPS_PORT {
        format!("https://{host}")
    } else {
        format!("https://{host}:{port}")
    };
    if is_upstream(&value) {
        Ok(value)
    } else {
        Err(format!("{value:?} is a shape a factory refuses"))
    }
}

/// The pins a factory is given, the current first: each sha256 in 64 lower
/// case hex digits, split by one space. None, more than two, or two equal
/// are refused here, as the factory refuses them.
pub(crate) fn pins_value(pins: &[[u8; 32]]) -> Result<String, String> {
    match pins {
        [] => Err("no pin, which a factory refuses beside an upstream".to_owned()),
        [a, b] if a == b => Err("two equal pins, which a factory refuses".to_owned()),
        [_] | [_, _] => {
            let value = pins.iter().map(hex).collect::<Vec<_>>().join(" ");
            if is_pins(&value) {
                Ok(value)
            } else {
                Err(format!("{value:?} is a shape a factory refuses"))
            }
        }
        _ => Err(format!(
            "{} pins, which a factory refuses: at most two, the current and the next",
            pins.len()
        )),
    }
}

fn hex(pin: &[u8; 32]) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}

// The factory's rules, as tehas-app/tehas-factory#4665 wrote them.

/// `https://<host>` or `https://<host>:<port>`, the port 1 to 65535 with
/// no leading zero.
pub(crate) fn is_upstream(v: &str) -> bool {
    let Some(rest) = v.strip_prefix("https://") else {
        return false;
    };
    let (host, port) = match rest.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (rest, None),
    };
    is_host_name(host) && port.is_none_or(|p| leading(p, 5) && p.parse::<u16>().is_ok())
}

/// A DNS name in lower case: 1 to 253 bytes, labels of 1 to 63 of a-z, 0-9
/// and inner dashes. A last label of digits alone, or of `0x` and hex
/// digits alone (none included), is a number to the URL standard's host
/// parser and makes the host an IPv4 address, so neither is.
pub(crate) fn is_host_name(s: &str) -> bool {
    let number = |l: &str| {
        all_digits(l)
            || l.strip_prefix("0x")
                .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    (1..=253).contains(&s.len())
        && s.split('.').all(label)
        && s.rsplit('.').next().is_some_and(|last| !number(last))
}

/// One or two sha256 in 64 lower case hex digits, split by one space, the
/// two different.
pub(crate) fn is_pins(v: &str) -> bool {
    let sha256 =
        |p: &str| p.len() == 64 && p.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    match v.split(' ').collect::<Vec<_>>().as_slice() {
        [a] => sha256(a),
        [a, b] => sha256(a) && sha256(b) && a != b,
        _ => false,
    }
}

/// Digits alone, at least one.
fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// 1 to `max` digits, with no leading zero.
fn leading(s: &str, max: usize) -> bool {
    all_digits(s) && s.len() <= max && !s.starts_with('0')
}
