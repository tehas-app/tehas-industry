//! A GitHub App's installation token, as industry gets one itself: to
//! download a release with. The JSON Web Token travels to `curl` on its
//! stdin, never on a command line (AGENTS.md rule 5).

use crate::create::Runner;

pub use github_app::{jwt, key_pair, now};

/// A token of the app's installation, made at `now`. GitHub decodes an app's
/// JSON Web Token only under `Bearer`; `gh` sends every token as `token`,
/// which GitHub answers with 401, so this asks with `curl`.
pub fn mint<R: Runner>(
    r: &R,
    id: u64,
    installation: u64,
    pem: &str,
    now: u64,
) -> Result<String, String> {
    let what = format!("a token of the app's installation {installation}");
    let header = format!("Authorization: Bearer {}\n", jwt(id, pem, now)?);
    let args: Vec<String> = [
        "-fsS",
        "--max-time",
        "30",
        "-X",
        "POST",
        "-H",
        "@-",
        "-H",
        "Accept: application/vnd.github+json",
        &format!("https://api.github.com/app/installations/{installation}/access_tokens"),
    ]
    .map(str::to_owned)
    .to_vec();
    let out = r
        .input("curl", &args, header.as_bytes())
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    let token = serde_json::from_slice::<serde_json::Value>(&out.stdout)
        .ok()
        .and_then(|v| v.get("token")?.as_str().map(str::to_owned))
        .unwrap_or_default();
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(format!("{what}: GitHub answered no token"));
    }
    Ok(token)
}
