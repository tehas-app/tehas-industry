//! A factory's GitHub App, as industry uses it itself: an installation token
//! to download the tehas release with, made from the app's private key the
//! way tehas's `lib/github-app.sh` makes one (tehas
//! `docs/specs/2026-10-24-github-app.md`, "How a token is made").
//!
//! The private key signs a JSON Web Token for the app; GitHub trades it for a
//! token of one installation that lasts an hour. Both travel to `gh` in its
//! environment, never on a command line (AGENTS.md rule 5).

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use settings::GithubApp;

use crate::create::Runner;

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

/// A token of the app's installation, made at `now`. `gh` sends the JSON Web
/// Token as it sends any token; GitHub reads the credential of an app's
/// endpoint as a JSON Web Token whatever the scheme.
pub fn mint<R: Runner>(r: &R, app: &GithubApp, pem: &str, now: u64) -> Result<String, String> {
    let what = format!("a token of the app's installation {}", app.installation);
    let env = vec![("GH_TOKEN".to_owned(), jwt(app.id, pem, now)?)];
    let args: Vec<String> = [
        "api",
        "-X",
        "POST",
        &format!("app/installations/{}/access_tokens", app.installation),
        "--jq",
        ".token",
    ]
    .map(str::to_owned)
    .to_vec();
    let out = r
        .ask_env("gh", &args, &env)
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    let token = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(format!("{what}: GitHub answered no token"));
    }
    Ok(token)
}

/// Seconds since the epoch, for [`mint`].
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}
