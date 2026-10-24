//! A GitHub App's installation token, as industry gets one itself: to
//! download a release with. The JSON Web Token and the token both travel to
//! `gh` in its environment, never on a command line (AGENTS.md rule 5).

use crate::create::Runner;

pub use github_app::{jwt, key_pair, now};

/// A token of the app's installation, made at `now`. `gh` sends the JSON Web
/// Token as it sends any token; GitHub reads the credential of an app's
/// endpoint as a JSON Web Token whatever the scheme.
pub fn mint<R: Runner>(
    r: &R,
    id: u64,
    installation: u64,
    pem: &str,
    now: u64,
) -> Result<String, String> {
    let what = format!("a token of the app's installation {installation}");
    let env = vec![("GH_TOKEN".to_owned(), jwt(id, pem, now)?)];
    let args: Vec<String> = [
        "api",
        "-X",
        "POST",
        &format!("app/installations/{installation}/access_tokens"),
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
