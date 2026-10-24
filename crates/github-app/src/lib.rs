//! A GitHub App as industry uses it: the JSON Web Token its private key
//! signs, the way tehas's `lib/github-app.sh` signs one (tehas
//! `docs/specs/2026-10-24-github-app.md`, "How a token is made"), and the
//! names industry's secrets keep an app under. GitHub trades the token for
//! one of an installation that lasts an hour; how that request is sent is the
//! caller's.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};

/// The app's ID, in industry's secrets: the app industry acts as itself.
pub const ID: &str = "INDUSTRY_GITHUB_APP_ID";
/// The installation industry's own tokens are of.
pub const INSTALLATION: &str = "INDUSTRY_GITHUB_APP_INSTALLATION";
/// The app's private key, as the base64 of its `.pem` file. In the shared
/// layer it is also the key of the app every factory shares; a factory's own
/// layer holds the key of its own app.
pub const KEY: &str = "INDUSTRY_GITHUB_APP_KEY";

/// An app and one of its installations, with the app's private key.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub id: u64,
    pub installation: u64,
    pub pem: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("id", &self.id)
            .field("installation", &self.installation)
            .finish_non_exhaustive()
    }
}

/// The app industry acts as itself, from secrets read through `get`: [`ID`],
/// [`INSTALLATION`] and [`KEY`]. None when neither ID is set, whatever the
/// key: a key alone is the factories'. One ID without the other, or IDs
/// without a good key, is refused.
pub fn credentials(get: impl Fn(&str) -> Option<String>) -> Result<Option<Credentials>, String> {
    let (id, installation) = match (get(ID), get(INSTALLATION)) {
        (None, None) => return Ok(None),
        (Some(i), Some(n)) => (i, n),
        _ => return Err(format!("{ID} and {INSTALLATION}: both or neither")),
    };
    let number = |name: &str, v: &str| {
        v.parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{name} {v:?} is not an ID"))
    };
    let id = number(ID, &id)?;
    let installation = number(INSTALLATION, &installation)?;
    let b64 = get(KEY).ok_or_else(|| format!("{ID} is set and {KEY} is not"))?;
    let pem = pem_of_base64(&b64)?;
    Ok(Some(Credentials {
        id,
        installation,
        pem,
    }))
}

/// The PEM file whose base64 is `b64`, checked to be an RSA key.
pub fn pem_of_base64(b64: &str) -> Result<String, String> {
    let pem = STANDARD
        .decode(b64.trim())
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| {
            format!("{KEY}: not the base64 of the app's .pem file (base64 -w0 key.pem)")
        })?;
    key_pair(&pem).map_err(|e| format!("{KEY}: {e}"))?;
    Ok(pem)
}

/// The app's JSON Web Token at `now` (seconds since the epoch), signed with
/// `pem`: a minute in the past for a clock behind GitHub's, nine minutes
/// ahead, under GitHub's limit of ten.
pub fn jwt(app_id: u64, pem: &str, now: u64) -> Result<String, String> {
    let key = key_pair(pem)?;
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(format!(
        r#"{{"iat":{},"exp":{},"iss":"{app_id}"}}"#,
        now.saturating_sub(60),
        now + 540
    ));
    let signed = format!("{header}.{payload}");
    let mut signature = vec![0; key.public().modulus_len()];
    key.sign(
        &RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        signed.as_bytes(),
        &mut signature,
    )
    .map_err(|_| "the app's key could not sign".to_owned())?;
    Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

/// The RSA key of a PEM file, as GitHub hands it out (`BEGIN RSA PRIVATE
/// KEY`, PKCS#1) or converted to PKCS#8 (`BEGIN PRIVATE KEY`).
pub fn key_pair(pem: &str) -> Result<RsaKeyPair, String> {
    let block = |label: &str| {
        let begin = format!("-----BEGIN {label}-----");
        let end = format!("-----END {label}-----");
        let start = pem.find(&begin)? + begin.len();
        let len = pem[start..].find(&end)?;
        Some(
            pem[start..start + len]
                .split_whitespace()
                .collect::<String>(),
        )
    };
    let bad = || "the app's key is not an RSA private key in PEM".to_owned();
    if let Some(b64) = block("RSA PRIVATE KEY") {
        let der = STANDARD.decode(b64).map_err(|_| bad())?;
        RsaKeyPair::from_der(&der).map_err(|_| bad())
    } else if let Some(b64) = block("PRIVATE KEY") {
        let der = STANDARD.decode(b64).map_err(|_| bad())?;
        RsaKeyPair::from_pkcs8(&der).map_err(|_| bad())
    } else {
        Err(bad())
    }
}

/// Seconds since the epoch, for [`jwt`].
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}
