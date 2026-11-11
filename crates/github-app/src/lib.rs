//! A GitHub App as industry uses it: the JSON Web Token its private key
//! signs, the way tehas's `lib/github-app.sh` signs one (tehas
//! `docs/specs/2026-10-24-github-app.md`, "How a token is made"), and the
//! names industry's secrets keep an app under. GitHub trades the token for
//! one of an installation that lasts an hour: this names the request and
//! reads the answer, the one mint every caller shares; how the request is
//! sent is the caller's (`github-client` over HTTPS, or `curl`).

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};

/// The app's private key, as the base64 of its `.pem` file, in industry's
/// secrets. It is the only app's key.
pub const KEY: &str = "INDUSTRY_GITHUB_APP_KEY";

/// The app industry acts as: its ID (`[github] app_id`) and the private key
/// of [`KEY`]. Its installations are looked up per owner, not kept.
#[derive(Clone, PartialEq, Eq)]
pub struct App {
    pub id: u64,
    pub pem: String,
}

// The key is left out (AGENTS.md rule 5).
impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl App {
    /// The app of ID `id` whose key is the base64 of its `.pem` file.
    pub fn from(id: u64, key_b64: &str) -> Result<App, String> {
        if id == 0 {
            return Err("the app's ID is not an ID".to_owned());
        }
        Ok(App {
            id,
            pem: pem_of_base64(key_b64)?,
        })
    }
}

/// What a token may reach: repositories (none listed: every one of the
/// installation) and permissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub repositories: Vec<String>,
    pub permissions: BTreeMap<String, String>,
}

impl Scope {
    fn of(repositories: &[String], permissions: &[(&str, &str)]) -> Scope {
        Scope {
            repositories: repositories.to_vec(),
            permissions: permissions
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    /// What a host LLM agent gets: issues and pull requests written, code
    /// read, over `repos` (repository names, without the owner).
    pub fn agents(repos: &[String]) -> Scope {
        Scope::of(
            repos,
            &[
                ("issues", "write"),
                ("pull_requests", "write"),
                ("contents", "read"),
                ("metadata", "read"),
            ],
        )
    }

    /// What a settings clone is pulled with: code read, over `repos`
    /// (repository names, without the owner), and nothing else.
    pub fn read(repos: &[String]) -> Scope {
        Scope::of(repos, &[("contents", "read")])
    }

    /// The body of the request for a token of this scope.
    pub fn json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({"permissions": self.permissions});
        if !self.repositories.is_empty() {
            v["repositories"] = serde_json::json!(self.repositories);
        }
        v
    }
}

fn repo_part(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// The request for a token of `installation`, scoped or not: the path and
/// the body.
pub fn token_request(
    installation: u64,
    scope: Option<&Scope>,
) -> (String, Option<serde_json::Value>) {
    (access_tokens_path(installation), scope.map(Scope::json))
}

/// The token of GitHub's answer and when it expires (seconds since the
/// epoch).
pub fn token_answer(body: &[u8]) -> Result<(String, u64), String> {
    let v: serde_json::Value = serde_json::from_slice(body)
        .map_err(|_| "GitHub's answer with the token could not be read".to_owned())?;
    let token = v["token"]
        .as_str()
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or("GitHub answered no token")?;
    let expires = v["expires_at"]
        .as_str()
        .and_then(epoch_of)
        .ok_or("GitHub's answer does not say when the token expires")?;
    Ok((token.to_owned(), expires))
}

/// The path that answers with the installation of the app on `repo`
/// (`owner/name`).
pub fn installation_path(repo: &str) -> Result<String, String> {
    match repo.split_once('/') {
        Some((o, n)) if repo_part(o) && repo_part(n) => Ok(format!("/repos/{o}/{n}/installation")),
        _ => Err(format!("{repo:?} is not owner/name")),
    }
}

/// The installation's ID in GitHub's answer.
pub fn installation_answer(body: &[u8]) -> Result<u64, String> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["id"].as_u64())
        .filter(|n| *n > 0)
        .ok_or_else(|| "GitHub's answer has no installation".to_owned())
}

/// The login the app acts under, from GitHub's answer to `GET /app`:
/// `<slug>[bot]`.
pub fn login_answer(body: &[u8]) -> Result<String, String> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["slug"].as_str().map(str::to_owned))
        .filter(|s| repo_part(s))
        .map(|s| format!("{s}[bot]"))
        .ok_or_else(|| "GitHub's answer has no app slug".to_owned())
}

/// Seconds since the epoch of a GitHub time, `YYYY-MM-DDTHH:MM:SSZ`.
pub fn epoch_of(t: &str) -> Option<u64> {
    let b = t.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[19] != b'Z' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days from the civil date, by Howard Hinnant's algorithm.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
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

/// The path, under GitHub's API root, an app's JSON Web Token is posted to
/// for a token of `installation`.
pub fn access_tokens_path(installation: u64) -> String {
    format!("/app/installations/{installation}/access_tokens")
}

/// A token of an installation, as GitHub's answer gave it.
#[derive(Clone, PartialEq, Eq)]
pub struct InstallationToken {
    pub value: String,
    /// GitHub's `expires_at`, as it wrote it, when it wrote one.
    pub expires_at: Option<String>,
}

// The token is left out, so a log line of one does not hold it (rule 5).
impl std::fmt::Debug for InstallationToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstallationToken")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl InstallationToken {
    /// When the token expires, in seconds since the epoch.
    pub fn expires(&self) -> Result<u64, String> {
        self.expires_at
            .as_deref()
            .and_then(epoch_of)
            .ok_or_else(|| "GitHub's answer does not say when the token expires".to_owned())
    }
}

/// The token in GitHub's answer to a post to [`access_tokens_path`]. A token
/// that is empty or holds anything but visible ASCII is none: it goes into a
/// header. No error holds the answer, so none can carry a token.
pub fn installation_token(answer: &[u8]) -> Result<InstallationToken, String> {
    let v: serde_json::Value = serde_json::from_slice(answer)
        .map_err(|_| "GitHub's answer with the token could not be read".to_owned())?;
    let value = v["token"]
        .as_str()
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or("GitHub's answer has no token")?
        .to_owned();
    Ok(InstallationToken {
        value,
        expires_at: v["expires_at"].as_str().map(str::to_owned),
    })
}
