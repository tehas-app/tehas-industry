//! A GitHub App's installation token, as industry gets one itself: to
//! download a release with. The JSON Web Token travels to `curl` on its
//! stdin, never on a command line (AGENTS.md rule 5).

use std::collections::HashMap;
use std::sync::Mutex;

use crate::create::Runner;

pub use github_app::{App, Scope, jwt, key_pair, now};

/// The installations found, by app and owner: one lookup per owner for the
/// life of the process.
static INSTALLATIONS: Mutex<Option<HashMap<(u64, String), u64>>> = Mutex::new(None);

/// One call to GitHub's API as the app: `curl` with the JSON Web Token on
/// its stdin, and the answer's body.
fn call<R: Runner>(
    r: &R,
    app: &App,
    now: u64,
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
    what: &str,
) -> Result<Vec<u8>, String> {
    let header = format!("Authorization: Bearer {}\n", jwt(app.id, &app.pem, now)?);
    let mut args: Vec<String> = ["-fsS", "--max-time", "30", "-X", method, "-H", "@-"]
        .map(str::to_owned)
        .to_vec();
    args.extend(["-H", "Accept: application/vnd.github+json"].map(str::to_owned));
    if let Some(b) = body {
        // The scope names no secret; it can ride on the command line.
        args.extend(["-H", "Content-Type: application/json", "-d"].map(str::to_owned));
        args.push(b.to_string());
    }
    args.push(format!("https://api.github.com{path}"));
    let out = r
        .input("curl", &args, header.as_bytes())
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(out.stdout)
}

/// The installation of the app on `repo`'s owner, looked up once per owner.
fn installation<R: Runner>(r: &R, app: &App, repo: &str, now: u64) -> Result<u64, String> {
    let path = github_app::installation_path(repo)?;
    let owner = repo.split_once('/').map(|(o, _)| o).unwrap_or_default();
    let key = (app.id, owner.to_owned());
    if let Some(n) = INSTALLATIONS
        .lock()
        .map_err(|_| "the installations lock is poisoned")?
        .as_ref()
        .and_then(|m| m.get(&key))
    {
        return Ok(*n);
    }
    let what = format!("the app's installation on {owner}");
    let body = call(r, app, now, "GET", &path, None, &what)?;
    let n = github_app::installation_answer(&body).map_err(|e| format!("{what}: {e}"))?;
    INSTALLATIONS
        .lock()
        .map_err(|_| "the installations lock is poisoned")?
        .get_or_insert_with(HashMap::new)
        .insert(key, n);
    Ok(n)
}

/// A token of the app's installation on `repo`'s owner (`owner/name`), made
/// at `now`, narrowed to `scope` when given. GitHub decodes an app's JSON Web
/// Token only under `Bearer`; `gh` sends every token as `token`, which GitHub
/// answers with 401, so this asks with `curl`.
pub fn mint<R: Runner>(
    r: &R,
    app: &App,
    repo: &str,
    scope: Option<&Scope>,
    now: u64,
) -> Result<String, String> {
    let installation = installation(r, app, repo, now)?;
    let (path, body) = github_app::token_request(installation, scope);
    let what = format!("a token of the app's installation {installation}");
    match call(r, app, now, "POST", &path, body.as_ref(), &what) {
        Ok(answer) => github_app::token_answer(&answer)
            .map(|(t, _)| t)
            .map_err(|e| format!("{what}: {e}")),
        // curl -f drops the body of a 422, so the status is read from its
        // message. GitHub refuses the token when the app is not installed on
        // a repository asked for.
        Err(e) if scope.is_some_and(|s| !s.repositories.is_empty()) && e.contains("422") => {
            let repos = scope.map(|s| s.repositories.join(", ")).unwrap_or_default();
            Err(format!(
                "{what}: GitHub refused the repositories {repos}; \
                 the app is probably not installed on all of them"
            ))
        }
        Err(e) => Err(e),
    }
}

/// The login the app acts under, `<slug>[bot]`, from `GET /app`.
pub fn login<R: Runner>(r: &R, app: &App, now: u64) -> Result<String, String> {
    let what = "the app's login";
    let body = call(r, app, now, "GET", "/app", None, what)?;
    github_app::login_answer(&body).map_err(|e| format!("{what}: {e}"))
}

/// A token of the installation `installation`, made at `now`; for callers
/// whose settings still name one. GitHub decodes an app's
/// JSON Web Token only under `Bearer`; `gh` sends every token as `token`,
/// which GitHub answers with 401, so this asks with `curl`.
pub fn mint_installation<R: Runner>(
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
