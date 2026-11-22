//! GitHub's API as industry asks it from the host: through `github-client`,
//! the one HTTPS client industry's programs reach GitHub with. The App's JSON
//! Web Token and the installation token travel only in a request's headers,
//! never on a command line (AGENTS.md rule 5).

use std::path::Path;

use std::time::Duration;

use github_client::releases::Releases;
use github_client::repo::Repo;
use github_client::{Bytes, Client, Failure, Full, Http, Method};

pub use github_client::app::{App, Scope};

use crate::create::Runner;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// The industry's one App, at the API root `r` names.
pub fn app<R: Runner>(r: &R, app: &App) -> Client {
    Client::new(AGENT, app.clone()).with_api(&r.github_api())
}

/// `work` run to its end from a program that is not async.
pub fn blocking<T: Send>(
    work: impl Future<Output = Result<T, String>> + Send,
) -> Result<T, String> {
    github_client::blocking(work).unwrap_or_else(|| Err("GitHub could not be asked".to_owned()))
}

/// The installation of the app on `repo`'s owner (`owner/name`). Asked every
/// time: a host command makes one token and exits, so nothing is kept to go
/// stale.
pub fn installation<R: Runner>(r: &R, a: &App, repo: &str) -> Result<u64, String> {
    let owner = repo.split_once('/').map(|(o, _)| o).unwrap_or_default();
    let client = app(r, a);
    blocking(client.installation_of(repo))
        .map_err(|e| format!("the app's installation on {owner}: {e}"))
}

/// A token of the app's installation on `repo`'s owner (`owner/name`),
/// narrowed to `scope` when given: to download a release with, to clone the
/// settings, or for a host agent. GitHub decodes an app's JSON Web Token only
/// under `Bearer`; `gh` sends every token as `token`, which GitHub answers
/// with 401, so this asks through `github-client`.
pub fn mint<R: Runner>(
    r: &R,
    a: &App,
    repo: &str,
    scope: Option<&Scope>,
) -> Result<String, String> {
    let client = app(r, a);
    blocking(client.token_for(repo, scope))
        .map_err(|e| format!("a token of the app's installation on {repo}: {e}"))
}

/// A token of the app's installation on `repo` (`owner/name`) that reads its
/// code and nothing else, over that repository alone. A release is read with
/// this, so whatever the installation allows, the token cannot write.
pub fn mint_read<R: Runner>(r: &R, a: &App, repo: &str) -> Result<String, String> {
    github_client::app::installation_path(repo)?;
    let name = repo.split_once('/').map(|(_, n)| n).unwrap_or_default();
    mint(r, a, repo, Some(&Scope::read(&[name.to_owned()])))
}

/// Whether a stranger can read `repo`: GitHub answers 200 to a request with
/// no credential. Any other answer, or none, counts as private, so a token
/// is asked for and the failure, if any, is that one's.
pub fn is_public<R: Runner>(r: &R, repo: &str) -> bool {
    github_client::app::installation_path(repo).is_ok()
        && matches!(get_anonymous(r, &format!("/repos/{repo}")), Ok((200, _)))
}

/// What a release of `repo` is read with: no token when the repository is
/// public (the app need not be installed there), else a read-only token.
pub fn release_token<R: Runner>(r: &R, a: &App, repo: &str) -> Result<Option<String>, String> {
    if is_public(r, repo) {
        return Ok(None);
    }
    mint_read(r, a, repo).map(Some)
}

/// The login the app acts under, `<slug>[bot]`, from `GET /app`.
pub fn login<R: Runner>(r: &R, a: &App) -> Result<String, String> {
    let client = app(r, a);
    blocking(client.login()).map_err(|e| format!("the app's login: {e}"))
}

/// A GET of `path` under the API root as the app itself, with its JSON Web
/// Token: the body of a 200.
pub fn get_as_app<R: Runner>(r: &R, a: &App, path: &str, what: &str) -> Result<Bytes, String> {
    let client = app(r, a);
    blocking(client.as_app(Method::GET, path, what))
}

/// An anonymous GET of `path` under the API root: its status and body. It
/// carries no credential, so it sees what a stranger sees.
pub fn get_anonymous<R: Runner>(r: &R, path: &str) -> Result<(u16, Bytes), String> {
    anonymous(r, Method::GET, path)
}

/// An anonymous POST of `path` under the API root, with no body: its status
/// and body. For the one call GitHub takes with no credential, the trade of
/// an app manifest's code for the app.
pub fn post_anonymous<R: Runner>(r: &R, path: &str) -> Result<(u16, Bytes), String> {
    anonymous(r, Method::POST, path)
}

fn anonymous<R: Runner>(r: &R, method: Method, path: &str) -> Result<(u16, Bytes), String> {
    let url = format!("{}{path}", r.github_api().trim_end_matches('/'));
    blocking(async {
        let http = Http::new(AGENT);
        let req = http
            .request(method, &url, "application/vnd.github+json")
            .body(Full::new(Bytes::new()))
            .map_err(|_| "the request could not be made".to_owned())?;
        match http.exchange(req).await {
            Ok(a) => Ok((a.status, a.body)),
            Err(Failure::Unreached) => Err("GitHub could not be reached".to_owned()),
            Err(Failure::BrokeOff) => Err("GitHub's answer could not be read".to_owned()),
            Err(Failure::Late) => Err("GitHub did not answer in time".to_owned()),
        }
    })
}

/// How long `gh auth token` may take to say this machine's token.
const AMBIENT_BOUND: Duration = Duration::from_secs(20);

/// The token `gh` is signed in with on this machine, for a program run as
/// the operator: it travels in a request's header like any other, never on
/// a command line. None when `gh` has no sign-in, so the reads go as a
/// stranger's, which a public repository answers.
pub fn ambient_token<R: Runner>(r: &R) -> Option<String> {
    let args = ["auth".to_owned(), "token".to_owned()];
    let out = r.ask_within("gh", &args, AMBIENT_BOUND).ok()?;
    if !out.ok() {
        return None;
    }
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!token.is_empty()).then_some(token)
}

/// The tag of `repo`'s latest release, read with `token`.
pub fn latest_release<R: Runner>(r: &R, repo: &str, token: Option<&str>) -> Result<String, String> {
    let api = r.github_api();
    blocking(async {
        let http = Http::new(AGENT);
        Releases {
            http: &http,
            api: &api,
            repo,
            token,
        }
        .latest()
        .await
    })
}

/// The files `names` of `repo`'s release at `tag`, downloaded into `dir`
/// with `token`. The token goes to GitHub's API alone, never to the storage
/// it redirects a file to.
pub fn download_release<R: Runner>(
    r: &R,
    repo: &str,
    tag: &str,
    names: &[String],
    dir: &Path,
    token: Option<&str>,
) -> Result<(), String> {
    let api = r.github_api();
    blocking(async {
        let http = Http::new(AGENT);
        Releases {
            http: &http,
            api: &api,
            repo,
            token,
        }
        .download(tag, names, dir)
        .await
    })
}

/// The names of the files `repo`'s release at `tag` carries, read with
/// `token`.
pub fn release_files<R: Runner>(
    r: &R,
    repo: &str,
    tag: &str,
    token: Option<&str>,
) -> Result<Vec<String>, String> {
    let api = r.github_api();
    blocking(async {
        let http = Http::new(AGENT);
        Releases {
            http: &http,
            api: &api,
            repo,
            token,
        }
        .files(tag)
        .await
    })
}

/// A GET of `path` under `repo` with `token`: its status and body.
pub fn repo_get<R: Runner>(
    r: &R,
    repo: &str,
    path: &str,
    token: Option<&str>,
) -> Result<(u16, Bytes), String> {
    let api = r.github_api();
    let what = format!("{repo}{path}");
    blocking(async {
        let http = Http::new(AGENT);
        Repo {
            http: &http,
            api: &api,
            repo,
            token,
        }
        .get(path, &what)
        .await
    })
}

/// `repo`'s tarball at `commit` into the file `to`, with `token`, which
/// goes to GitHub's API alone and never to the storage it redirects to.
pub fn tarball<R: Runner>(
    r: &R,
    repo: &str,
    commit: &str,
    to: &Path,
    token: Option<&str>,
) -> Result<u64, String> {
    let api = r.github_api();
    blocking(async {
        let http = Http::new(AGENT);
        Repo {
            http: &http,
            api: &api,
            repo,
            token,
        }
        .tarball(commit, to)
        .await
    })
}
