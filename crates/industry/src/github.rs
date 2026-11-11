//! GitHub's API as industry asks it from the host: through `github-client`,
//! the one HTTPS client industry's programs reach GitHub with. The App's JSON
//! Web Token and the installation token travel only in a request's headers,
//! never on a command line (AGENTS.md rule 5).

use std::path::Path;

use std::time::Duration;

use github_client::releases::Releases;
use github_client::repo::Repo;
use github_client::{Bytes, Client, Failure, Full, Http, Method};

use crate::create::Runner;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// The App `id` with its key `pem`, through `installation`, at the API root
/// `r` names.
pub fn app<R: Runner>(r: &R, id: u64, installation: u64, pem: &str) -> Client {
    Client::new(AGENT, id, installation, pem.to_owned()).with_api(&r.github_api())
}

/// `work` run to its end from a program that is not async.
pub fn blocking<T: Send>(
    work: impl Future<Output = Result<T, String>> + Send,
) -> Result<T, String> {
    github_client::blocking(work).unwrap_or_else(|| Err("GitHub could not be asked".to_owned()))
}

/// A token of the app's installation: to download a release with, or to
/// clone the settings.
pub fn mint<R: Runner>(r: &R, id: u64, installation: u64, pem: &str) -> Result<String, String> {
    let client = app(r, id, installation, pem);
    blocking(client.token())
        .map_err(|e| format!("a token of the app's installation {installation}: {e}"))
}

/// An anonymous GET of `path` under the API root: its status and body. It
/// carries no credential, so it sees what a stranger sees.
pub fn get_anonymous<R: Runner>(r: &R, path: &str) -> Result<(u16, Bytes), String> {
    let url = format!("{}{path}", r.github_api().trim_end_matches('/'));
    blocking(async {
        let http = Http::new(AGENT);
        let req = http
            .request(Method::GET, &url, "application/vnd.github+json")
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
